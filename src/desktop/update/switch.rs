//! Prepare in the background; only a clean manager exit commits the handoff.
use super::*;
use std::process::{ChildStdin, Stdio};
use std::thread;

mod apply;
mod priority;
pub(crate) use apply::worker;

const QUIET: Duration = Duration::from_secs(60);
const RETRY: Duration = Duration::from_secs(60);
const EXE: &str = "savemyliver.exe";
const DLL: &str = "DirectML.dll";
const FAILED: &str = "updates/failed.sha256";
const TRIAL: &str = "--update-trial";

pub(crate) fn is_trial() -> bool {
    env::args().nth(2).as_deref() == Some(TRIAL)
}

pub(super) fn failed(root: &Path, digest: &str) -> Result<bool> {
    Ok(failed_digest(root)?.as_deref() == Some(digest))
}

pub(super) fn failed_digest(root: &Path) -> Result<Option<String>> {
    let dir = root.join("updates");
    if !dir.try_exists()? {
        return Ok(None);
    }
    ensure!(packs::plain(&dir)?.is_dir(), "更新目录无效");
    let path = root.join(FAILED);
    if !path.try_exists()? {
        return Ok(None);
    }
    let meta = packs::plain(&path)?;
    ensure!(meta.is_file() && meta.len() == 64, "更新状态无效");
    let mut digest = String::new();
    fs::File::open(path)?.take(65).read_to_string(&mut digest)?;
    ensure!(
        digest.len() == 64
            && digest
                .bytes()
                .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')),
        "更新状态无效"
    );
    Ok(Some(digest))
}

fn verified(path: &Path, digest: &str) -> Result<fs::File> {
    ensure!(packs::plain(path)?.is_file(), "更新文件无效");
    let mut file = fs::OpenOptions::new().read(true).share_mode(1).open(path)?;
    ensure!(
        file.metadata()?.len() <= MAX && sha(&mut file)? == digest,
        "文件校验失败"
    );
    Ok(file)
}

fn snapshot(root: &Path, previous: &Path, name: &str) -> Result<fs::File> {
    let source = root.join(name);
    let meta = packs::plain(&source)?;
    ensure!(
        meta.is_file() && (1..=MAX).contains(&meta.len()),
        "旧版文件无效"
    );
    let dest = previous.join(name);
    let bytes = fs::read(source)?;
    plugins::atomic(&dest, &bytes)?;
    verified(&dest, &plugins::hash(&bytes))
}

fn command(path: &Path) -> Command {
    let mut cmd = Command::new(path);
    cmd.creation_flags(0x08000000)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    cmd
}

// Bounded line on a private process handle, never a persisted command or path.
fn receive(stream: impl Read + Send + 'static, timeout: Duration) -> Result<String> {
    use std::io::BufRead;
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let mut line = String::new();
        let result = io::BufReader::new(stream.take(1025)).read_line(&mut line);
        let _ = tx.send(result.map(|_| line));
    });
    let line = rx.recv_timeout(timeout).context("等待更新进程超时")??;
    ensure!(
        line.len() <= 1024 && line.ends_with('\n'),
        "更新进程未正常响应"
    );
    Ok(line.trim_end().to_owned())
}

struct Handoff {
    pipe: ChildStdin,
    received: Instant,
}

fn prepare(ready: &Ready, channel: Channel, manual: bool) -> Result<Handoff> {
    let root = install_dir()?;
    ensure!(
        ready.checked.elapsed() < INTERVAL && load()? == channel,
        "版本选择已变化"
    );
    let single = gate::open(&root, "prepare.lock")?;
    single.try_lock().context("其他管理器正在准备更新")?;
    apply::idle(&root, manual)?;
    let previous = root.join("updates/previous");
    fs::create_dir_all(&previous)?;
    ensure!(packs::plain(&previous)?.is_dir(), "备份目录无效");
    // Run the current trusted program outside the installation's replaceable files.
    let _dll = snapshot(&root, &previous, DLL)?;
    let _exe = snapshot(&root, &previous, EXE)?;
    let mut child = command(&previous.join(EXE))
        .arg("update-worker")
        .current_dir(&previous)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let mut input = child.stdin.take().context("更新进程不可用")?;
    let file = ready
        .package
        .file_name()
        .and_then(|n| n.to_str())
        .context("更新暂存名无效")?;
    let info = json!({"channel":channel,"digest":ready.digest,"file":file,"manual":manual});
    writeln!(input, "{info}")?;
    let reply = receive(
        child.stdout.take().context("缺少更新回执")?,
        Duration::from_secs(100),
    )?;
    ensure!(reply == "READY", "{reply}");
    // Dropping this pipe (cancel, channel change, abnormal exit) never authorizes installation.
    drop(child);
    Ok(Handoff {
        pipe: input,
        received: Instant::now(),
    })
}

// Moving away from the update button or changing focus is not another command.
// Keep unknown events conservative, and include drags even on frames without events.
fn interacting(input: &egui::InputState) -> bool {
    input.pointer.any_down()
        || input.events.iter().any(|event| {
            !matches!(
                event,
                egui::Event::PointerMoved(_)
                    | egui::Event::MouseMoved(_)
                    | egui::Event::PointerGone
                    | egui::Event::WindowFocused(_)
                    | egui::Event::Screenshot { .. }
            )
        })
}

pub(super) struct Restart {
    quiet_since: Instant,
    retry_at: Instant,
    immediate: bool,
    offer: Option<priority::Busy>,
    stopping: Option<Receiver<Result<()>>>,
    activity: Option<(String, String, Instant)>,
    preparing: Option<Receiver<Result<Handoff>>>,
    commit: Option<ChildStdin>,
    trial: bool,
    rendered: bool,
}

impl Restart {
    pub(super) fn new() -> Self {
        let now = Instant::now();
        Self {
            quiet_since: now,
            retry_at: now,
            immediate: false,
            offer: None,
            stopping: None,
            activity: None,
            preparing: None,
            commit: None,
            trial: is_trial(),
            rendered: false,
        }
    }
    pub(super) fn preparing(&self) -> bool {
        self.preparing.is_some() || self.stopping.is_some() || self.activity.is_some()
    }
    pub(super) fn request(&mut self) {
        self.offer = None;
        self.immediate = true;
        self.retry_at = Instant::now();
    }
    pub(super) fn cancel(&mut self) {
        self.offer = None;
        self.stopping = None;
        self.activity = None;
        self.preparing = None;
        self.commit = None;
        self.immediate = false;
        self.quiet_since = Instant::now();
        self.retry_at = self.quiet_since;
    }
    pub(super) fn wait_activity(&mut self, target: &str, id: &str) {
        self.cancel();
        self.activity = Some((target.into(), id.into(), Instant::now()));
    }
    pub(super) fn confirmation(&mut self, ui: &mut Ui, status: &mut String) -> bool {
        let Some(busy) = self.offer.clone() else {
            return false;
        };
        ui.label(format!(
            "{busy}。停止将中断该分身本轮队列，未完成项不会自动重跑。"
        ));
        ui.horizontal_wrapped(|ui| {
            if ui
                .add(super::super::primary(ui, "停止任务并更新"))
                .clicked()
            {
                self.offer = None;
                let (tx, rx) = mpsc::channel();
                self.stopping = Some(rx);
                *status = "正在核对任务并等待释放…".into();
                thread::spawn(move || {
                    let _ = tx.send(busy.stop());
                });
                ui.ctx().request_repaint();
            } else if ui.button("等待任务完成").clicked() {
                self.cancel();
                *status = "已保留任务，空闲后按原设置更新。".into();
            }
        });
        true
    }
    fn eligible(&self, blocked: bool, paused: bool) -> bool {
        !blocked && (self.immediate || (!paused && self.quiet_since.elapsed() >= QUIET))
    }
    pub(super) fn tick(
        &mut self,
        ctx: &egui::Context,
        channel: Channel,
        ready: Option<&Arc<Ready>>,
        blocked: bool,
        status: &mut String,
    ) -> bool {
        if self.commit.is_some() {
            return true;
        }
        let Some(ready) = ready else { return false };
        if let Some((target, id, started)) = &self.activity {
            if started.elapsed() > Duration::from_secs(30) {
                self.cancel();
                *status = "等待活动结束超时，请在监控中核对。".into();
                return false;
            }
            let current = crate::journal::live::read(target).ok();
            let Some(record) =
                current.filter(|r| r["id"].as_str() == Some(id.as_str()) && r["state"] != "stale")
            else {
                self.cancel();
                *status = "活动已变化或状态不明，未更新。".into();
                return false;
            };
            if blocked || record["state"] == "running" {
                ctx.request_repaint_after(Duration::from_millis(300));
                return false;
            }
            self.activity = None;
            if !matches!(
                record["state"].as_str(),
                Some("confirmed" | "handoff" | "stopped")
            ) {
                *status = "活动未确认结束，未更新。".into();
                return false;
            }
            self.request();
        }
        if self.offer.is_some() {
            if blocked || ready.checked.elapsed() >= INTERVAL {
                self.cancel();
                *status = "任务或更新包已变化，请重新核对。".into();
            }
            return false;
        }
        if let Some(rx) = &self.stopping {
            let result = match rx.try_recv() {
                Ok(r) => r,
                Err(TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(250));
                    return false;
                }
                Err(TryRecvError::Disconnected) => Err(anyhow::anyhow!("停止结果不明，请查看监控")),
            };
            self.stopping = None;
            if let Err(e) = result {
                *status = format!("更新已推迟：{e}");
                self.cancel();
                return false;
            }
            self.request();
        }
        let (input, closing) = ctx.input(|i| (interacting(i), i.viewport().close_requested()));
        if input || blocked {
            self.quiet_since = Instant::now();
        }
        if closing || ((blocked || input) && self.preparing()) {
            if self.preparing() {
                *status = if closing {
                    "管理器正在关闭，已取消更新。"
                } else if blocked {
                    "有任务或待确认操作，已推迟更新。"
                } else {
                    "检测到界面交互，已推迟更新。"
                }
                .into();
            }
            ctx.request_repaint_after(QUIET);
            self.cancel();
            return false;
        }
        let eligible = self.eligible(blocked, ready.paused) && ready.checked.elapsed() < INTERVAL;
        if let Some(rx) = &self.preparing {
            let result = match rx.try_recv() {
                Ok(result) => result,
                Err(TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(250));
                    return false;
                }
                Err(TryRecvError::Disconnected) => Err(anyhow::anyhow!("更新准备中断")),
            };
            self.preparing = None;
            let manual = self.immediate;
            self.immediate = false;
            match result {
                Ok(ticket) if eligible && ticket.received.elapsed() < Duration::from_secs(10) => {
                    self.commit = Some(ticket.pipe);
                    return true;
                }
                Ok(_) => *status = "更新校验已过期，请重新检查更新。".into(),
                Err(e) => {
                    if manual && let Some(busy) = e.downcast_ref::<priority::Busy>() {
                        self.offer = Some(busy.clone());
                        status.clear();
                        return false;
                    }
                    *status = format!("更新已推迟：{e}");
                    self.retry_at = Instant::now() + RETRY;
                }
            }
        } else if eligible && Instant::now() >= self.retry_at {
            let ready = Arc::clone(ready);
            let (tx, rx) = mpsc::channel();
            self.preparing = Some(rx);
            let manual = self.immediate;
            *status = "正在复核更新和任务状态…".into();
            thread::spawn(move || {
                let _ = tx.send(prepare(&ready, channel, manual));
            });
        } else if blocked && self.immediate {
            *status = "有任务或待确认操作，已推迟更新。".into();
            self.immediate = false;
        }
        if !ready.paused || self.preparing() {
            ctx.request_repaint_after(Duration::from_secs(1));
        }
        false
    }
    pub(super) fn commit_exit(&mut self) {
        if let Some(mut pipe) = self.commit.take() {
            let _ = writeln!(pipe, "COMMIT");
        }
    }

    // The trial process must not accept UI work before the supervisor authenticates it.
    pub(super) fn startup(&mut self, ctx: &egui::Context) -> bool {
        if !self.trial {
            return false;
        }
        if !self.rendered {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.spinner();
                ui.label("正在启动护肝酱…");
            });
            self.rendered = true;
            ctx.request_repaint();
            return true;
        }
        let identity = json!({"kind":KIND,"version":VERSION,"build":BUILD});
        let sent = writeln!(io::stdout(), "{identity}").and_then(|_| io::stdout().flush());
        if sent.is_ok() && receive(io::stdin(), Duration::from_secs(5)).is_ok_and(|s| s == "ACCEPT")
        {
            self.trial = false;
            return false;
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn immediate_never_overrides_a_busy_manager() {
        let mut restart = Restart::new();
        assert!(!restart.eligible(false, false));
        restart.quiet_since -= QUIET;
        assert!(restart.eligible(false, false));
        assert!(!restart.eligible(true, false));
        assert!(!restart.eligible(false, true));
        restart.request();
        assert!(restart.eligible(false, true));
        assert!(!restart.eligible(true, true));
        let (tx, rx) = mpsc::channel();
        restart.preparing = Some(rx);
        restart.cancel();
        assert!(tx.send(Err(anyhow::anyhow!("stale"))).is_err());
        assert!(!restart.eligible(false, false));
    }

    fn ready_package() -> Result<Arc<Ready>> {
        Ok(Arc::new(Ready {
            package: tempfile::NamedTempFile::new()?.into_temp_path(),
            digest: "b".repeat(64),
            label: String::new(),
            checked: Instant::now(),
            paused: false,
        }))
    }

    fn button(pressed: bool) -> egui::Event {
        egui::Event::PointerButton {
            pos: egui::Pos2::ZERO,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        }
    }

    #[test]
    fn passive_events_preserve_quiet_time_and_in_flight_checks() -> Result<()> {
        let ready = ready_package()?;
        for immediate in [false, true] {
            let ctx = egui::Context::default();
            let mut restart = Restart::new();
            restart.quiet_since -= QUIET;
            let quiet = restart.quiet_since;
            if immediate {
                restart.request();
            }
            let (tx, rx) = mpsc::channel();
            restart.preparing = Some(rx);
            let mut status = String::from("checking");
            for event in [
                egui::Event::PointerMoved(egui::pos2(5., 3.)),
                egui::Event::MouseMoved(egui::vec2(2., 3.)),
                egui::Event::PointerGone,
                egui::Event::WindowFocused(false),
                egui::Event::WindowFocused(true),
            ] {
                let raw = egui::RawInput {
                    events: vec![event],
                    ..Default::default()
                };
                let _ = ctx.run(raw, |ctx| {
                    assert!(!restart.tick(ctx, Channel::Beta, Some(&ready), false, &mut status));
                });
                assert_eq!(restart.quiet_since, quiet);
                assert_eq!(restart.immediate, immediate);
                assert!(restart.preparing());
                assert_eq!(status, "checking");
            }
            assert!(tx.send(Err(anyhow::anyhow!("test"))).is_ok());
        }
        Ok(())
    }

    #[test]
    fn busy_or_held_pointer_still_cancels_manual_update() -> Result<()> {
        let ready = ready_package()?;
        for busy in [true, false] {
            let ctx = egui::Context::default();
            if !busy {
                let raw = egui::RawInput {
                    events: vec![button(true)],
                    ..Default::default()
                };
                let _ = ctx.run(raw, |_| {});
            }
            let mut restart = Restart::new();
            restart.request();
            let (tx, rx) = mpsc::channel();
            restart.preparing = Some(rx);
            let mut status = String::new();
            let _ = ctx.run(egui::RawInput::default(), |ctx| {
                assert!(!restart.tick(ctx, Channel::Beta, Some(&ready), busy, &mut status));
            });
            assert!(!restart.preparing() && restart.commit.is_none());
            assert!(status.contains(if busy { "任务" } else { "交互" }));
            assert!(tx.send(Err(anyhow::anyhow!("late"))).is_err());
        }
        Ok(())
    }

    #[test]
    fn interaction_or_close_discards_in_flight_handoff() -> Result<()> {
        let ready = ready_package()?;
        for closing in [false, true] {
            let ctx = egui::Context::default();
            let mut raw = egui::RawInput::default();
            if closing {
                raw.viewports
                    .entry(egui::ViewportId::ROOT)
                    .or_default()
                    .events
                    .push(egui::ViewportEvent::Close);
            } else {
                raw.events.push(button(true));
            }
            let mut restart = Restart::new();
            restart.request();
            let (tx, rx) = mpsc::channel();
            restart.preparing = Some(rx);
            let _ = ctx.run(raw, |ctx| {
                assert!(!restart.tick(ctx, Channel::Beta, Some(&ready), false, &mut String::new()));
            });
            assert!(!restart.preparing() && !restart.immediate && restart.commit.is_none());
            assert!(tx.send(Err(anyhow::anyhow!("late"))).is_err());
        }
        Ok(())
    }

    #[test]
    fn eof_and_oversized_messages_cannot_commit() {
        let timeout = Duration::from_secs(2);
        assert!(receive(io::Cursor::new(b"COMMIT"), timeout).is_err());
        assert!(receive(io::Cursor::new(vec![b'x'; 1025]), timeout).is_err());
        assert_eq!(
            receive(io::Cursor::new(b"READY\n"), timeout).unwrap(),
            "READY"
        );
    }
}
