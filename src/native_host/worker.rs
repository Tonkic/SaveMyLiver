use super::{Review, check_owner, step::Step};
use crate::{
    backend::{Operation, SessionKey},
    frames::native::AgentFrames,
    native_session,
    script_engine::{Store, Task},
    scripts::providers::AgentScripts,
    session_agent::{Action, Call, Failure, Handler, Release, Reply, Request, RunState, Target},
    window::native::Controls,
};
use anyhow::{Result, ensure};
use windows::core::{HSTRING, w};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

fn approve() -> Result<Vec<Task>> {
    let mut approved = Vec::new();
    let store = Store::open()?;
    for card in store.list()? {
        let details = store.approval_details(&card)?;
        let text = HSTRING::from(format!(
            "仅在本次分身授权期间允许运行此任务吗？\n\n任务：{}（版本 {}）\n完整摘要：{}\n{details}\n\n只批准已核对来源、程序和配置的任务。任务可操作游戏，并非沙箱。选择“否”跳过，“取消”放弃本次授权。",
            card.task_id, card.version, card.digest
        ));
        match unsafe {
            MessageBoxW(
                std::ptr::null_mut(),
                text.as_ptr(),
                w!("护肝酱 · 核准本地任务").0,
                MB_ICONWARNING | MB_YESNOCANCEL | MB_DEFBUTTON2,
            )
        } {
            IDYES => approved.push(card),
            IDNO => (),
            _ => anyhow::bail!("已取消任务核准"),
        }
    }
    Ok(approved)
}

fn ask_step(pin: &SessionKey, target: Target, action: Action) -> Result<Step, Failure> {
    let description = match action {
        Action::Click { x, y } => format!("左键点击客户区 ({x}, {y})"),
        Action::Key { vk, hold_ms } => {
            let key = match vk {
                8 => "Backspace".into(),
                9 => "Tab".into(),
                13 => "Enter".into(),
                27 => "Esc".into(),
                32 => "Space".into(),
                37 => "←".into(),
                38 => "↑".into(),
                39 => "→".into(),
                40 => "↓".into(),
                _ => char::from(vk).to_string(),
            };
            format!("按 {key} 键 {hold_ms} 毫秒")
        }
        _ => return Err(Failure::Invalid),
    };
    let text = format!(
        "本次只允许以下一步吗？\n\n原前台窗口：进程 {}，窗口 {}，{} × {}\n操作：{}\n\n可能消耗游戏资源。确认后将重新核对画面。请在 45 秒内回答；不确定请选择“否”。",
        target.pid, target.hwnd, target.size[0], target.size[1], description
    );
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("native-step-review".into())
        .spawn(move || {
            let answer = unsafe {
                MessageBoxW(
                    std::ptr::null_mut(),
                    HSTRING::from(text).as_ptr(),
                    w!("护肝酱 · 确认单步操作").0,
                    MB_ICONWARNING | MB_YESNO | MB_DEFBUTTON2,
                )
            };
            let _ = tx.send(answer == IDYES);
        })
        .map_err(|_| Failure::Unavailable)?;
    Ok(Step::new(pin, target, action, rx))
}

fn ask_release(pin: &SessionKey, run: &str) -> Result<Review> {
    // This independent dialog never blocks the pipe or the revoke window.
    // It is created only after the owned Job is empty. Losing the dialog does
    // not acknowledge anything. A later Track checks the live ticket again.
    let (tx, rx) = std::sync::mpsc::channel();
    let text = format!(
        "运行 {run} 的进程树已退出。\n\n请检查本分身：任务已停止操作、按键和鼠标均已释放，且没有其他输入方。全部确认后才能选择“是”。本机队列可能继续启动已核准的下一项；单任务需要再次查询。\n\n如有疑问，选“否”保留未决。此操作不代表游戏任务成功。"
    );
    std::thread::Builder::new()
        .name("native-release-review".into())
        .spawn(move || {
            let answer = unsafe {
                MessageBoxW(
                    std::ptr::null_mut(),
                    HSTRING::from(text).as_ptr(),
                    w!("护肝酱 · 分身输入释放核对").0,
                    MB_ICONWARNING | MB_YESNO | MB_DEFBUTTON2,
                )
            };
            let _ = tx.send(answer == IDYES);
        })?;
    Ok(Review::new(pin, run, rx))
}

pub(crate) fn offer() -> Result<()> {
    let mut controls = Controls::with_buttons();
    let input_available = controls.probe().contains(&Operation::InvokeButton);
    native_session::offer_automation(input_available, move |consent, grant| {
        if consent.messages {
            controls.enable_messages(crate::window_delivery::prepare);
        }
        let approved = if consent.scripts {
            approve()?
        } else {
            Vec::new()
        };
        ensure!(
            consent.frames || !approved.is_empty(),
            "没有核准可运行的任务"
        );
        Ok(Worker {
            frames: AgentFrames::new(consent, grant.clone()),
            controls,
            scripts: AgentScripts::new(consent, grant, approved),
            review: None,
            batch: None,
            step: None,
            fenced: false,
        })
    })
}

struct Worker {
    frames: AgentFrames,
    controls: Controls,
    scripts: AgentScripts,
    review: Option<Review>,
    batch: Option<super::batch::Batch>,
    step: Option<Step>,
    fenced: bool,
}

impl Worker {
    fn review_exit(
        &mut self,
        pin: &SessionKey,
        run: &str,
        check: impl Fn() -> Result<()>,
    ) -> Result<bool> {
        ensure!(!self.fenced && !self.controls.busy() && self.scripts.busy());
        check()?;
        let Some(review) = &mut self.review else {
            self.review = Some(ask_release(pin, run)?);
            return Ok(false);
        };
        if !review.ready(pin, run)? {
            return Ok(false);
        }
        let controls = &mut self.controls;
        self.scripts.settle(pin, run, || {
            ensure!(!controls.busy(), "输入仍被占用");
            check()
        })?;
        self.review = None;
        Ok(true)
    }
}

impl Handler for Worker {
    fn idle(&mut self, pin: &SessionKey) -> Result<()> {
        if self.fenced || self.batch.as_ref().is_none_or(|b| b.status.released) {
            return Ok(());
        }
        // An error retires the listener; never put uncertain work back on the queue.
        let mut batch = self.batch.take().expect("active batch");
        let report = self.scripts.progress(pin, &batch.status.run_id)?;
        let next = batch.observe(&report, || self.review_exit(pin, &report.run_id, || Ok(())))?;
        if let Some(task) = next {
            let crate::backend::Id::Number(slot) = pin.session_id else {
                anyhow::bail!("分身已变化")
            };
            let root = crate::local_paths::home()?;
            let lane = format!("native-{slot}");
            // A refusal before resume ends the list. An uncertain resume must fence it.
            let started = crate::dispatch::direct_guard(&root, &lane, false, || {
                ensure!(!self.controls.busy() && !Store::pending(pin)?);
                Ok(())
            })
            .and_then(|(_lock, _)| {
                self.scripts
                    .start_task(pin, &task.task_id, &task.digest, || {
                        crate::dispatch::require_daily_settled(&root)?;
                        crate::dispatch::require_update_settled(&root)
                    })
            });
            if let Ok(started) = started {
                batch.started(&started)?;
            } else {
                ensure!(!Store::pending(pin)?, "下一项启动标记未核销");
            }
        }
        self.batch = Some(batch);
        Ok(())
    }

    fn probe(&mut self, pin: &SessionKey) -> Vec<Operation> {
        let mut ops = self.scripts.probe(pin);
        if !self.fenced && self.frames.probe(pin) {
            ops.push(Operation::D3d11);
            ops.extend(self.controls.probe());
        }
        if ops
            .iter()
            .any(|op| matches!(op, Operation::Run(_) | Operation::WindowInput))
            && (self.fenced || self.scripts.busy() || Store::pending(pin).unwrap_or(true))
        {
            ops.retain(|op| {
                !matches!(
                    op,
                    Operation::InvokeButton
                        | Operation::WindowMessages
                        | Operation::Run(_)
                        | Operation::WindowInput
                        | Operation::MoveRelative
                )
            });
        }
        ops
    }

    fn handle(&mut self, call: &Call<'_>, request: Request) -> Result<Reply, Failure> {
        let scripts_busy = self.scripts.busy();
        if self.step.as_ref().is_some_and(Step::expired) {
            self.step = None;
        }
        check_owner(
            &request,
            scripts_busy,
            self.controls.busy() || self.step.is_some(),
        )?;
        let request = match request {
            Request::ReviewStep { target, action } => {
                if self.step.is_some() || self.controls.busy() {
                    return Err(Failure::Busy);
                }
                crate::local_paths::access::require_full_access().map_err(|_| Failure::Denied)?;
                self.frames.verify(
                    call,
                    &Request::ControlFrame {
                        target: target.clone(),
                    },
                )?;
                let step = ask_step(call.session, target, action)?;
                let id = step.id.clone();
                self.step = Some(step);
                return Ok(Reply::StepReview { id, ready: false });
            }
            Request::StepStatus { id } => {
                let mut step = self.step.take().ok_or(Failure::Stale)?;
                let ready = step.ready(call.session, &id)?;
                self.step = Some(step);
                return Ok(Reply::StepReview { id, ready });
            }
            Request::ApplyStep {
                id,
                target,
                control_token,
                action,
            } => {
                self.step.take().ok_or(Failure::Stale)?.consume(
                    call.session,
                    &id,
                    &target,
                    &action,
                )?;
                Request::Input {
                    target,
                    control_token,
                    action,
                }
            }
            Request::ControlFrame { ref target }
                if self
                    .step
                    .as_ref()
                    .is_some_and(|s| !s.permits_frame(call.session, target)) =>
            {
                return Err(Failure::Denied);
            }
            Request::Input { .. } if self.step.is_some() => return Err(Failure::Busy),
            other => other,
        };
        call.recheck().map_err(|_| Failure::Stale)?;
        match request {
            Request::Discover
            | Request::TargetList
            | Request::ReviewStep { .. }
            | Request::StepStatus { .. }
            | Request::ApplyStep { .. } => Err(Failure::Invalid),
            Request::Frame { .. } => self.frames.handle(call, &request),
            Request::ControlFrame { .. } | Request::Input { .. } => {
                if Store::pending(call.session).unwrap_or(true) {
                    return Err(Failure::Locked);
                }
                self.controls.handle(call, &request, &mut self.frames, || {
                    let root = crate::local_paths::home().map_err(|_| Failure::Unavailable)?;
                    if !crate::local_paths::access::is_full_access_in(&root).unwrap_or(false) {
                        return Err(Failure::Denied);
                    }
                    if Store::pending(call.session).unwrap_or(true) {
                        return Err(Failure::Busy);
                    }
                    crate::dispatch::require_daily_settled(&root).map_err(|_| Failure::Busy)?;
                    crate::dispatch::require_update_settled(&root).map_err(|_| Failure::Busy)?;
                    call.recheck().map_err(|_| Failure::Stale)
                })
            }
            Request::Queue { tasks } => {
                let pin = call.session;
                let first = tasks.first().ok_or(Failure::Invalid)?;
                self.scripts
                    .check_list(pin, &tasks)
                    .map_err(|_| Failure::Denied)?;
                let report = self
                    .scripts
                    .start_task(pin, &first.task_id, &first.digest, || call.recheck())
                    .map_err(|_| Failure::Unavailable)?;
                let batch = super::batch::Batch::begin(pin, tasks, &report)
                    .map_err(|_| Failure::Unknown)?;
                let status = batch.status.clone();
                self.batch = Some(batch);
                Ok(Reply::Batch(status))
            }
            Request::QueueStatus { ref batch_id } | Request::QueueStop { ref batch_id } => {
                let batch = self
                    .batch
                    .as_mut()
                    .filter(|b| &b.status.batch_id == batch_id && !self.fenced)
                    .ok_or(Failure::Stale)?;
                if matches!(request, Request::QueueStop { .. }) && !batch.status.released {
                    crate::local_paths::access::require_full_access()
                        .map_err(|_| Failure::Denied)?;
                    if batch.cancel() {
                        let stop = Request::Stop {
                            run_id: batch.status.run_id.clone(),
                        };
                        match self.scripts.handle(call, stop) {
                            Ok(Reply::Run {
                                state: RunState::Stopping | RunState::Ended | RunState::Failed,
                                ..
                            }) => (),
                            _ => return Err(Failure::Unknown),
                        }
                    }
                }
                Ok(Reply::Batch(batch.status.clone()))
            }
            Request::Track { .. } | Request::Stop { .. }
                if self.batch.as_ref().is_some_and(|b| !b.status.released) =>
            {
                Err(Failure::Busy)
            }
            Request::Track { .. } => {
                let mut reply = self.scripts.handle(call, request)?;
                if let Reply::Run {
                    run_id,
                    state: RunState::Ended | RunState::Failed,
                    release,
                } = &mut reply
                    && matches!(release, Release::Held)
                    && !self.fenced
                    && self
                        .review_exit(call.session, run_id, || call.recheck())
                        .map_err(|_| Failure::Unknown)?
                {
                    *release = Release::Verified;
                }
                Ok(reply)
            }
            Request::TaskList | Request::Run { .. } | Request::Stop { .. } => {
                self.scripts.handle(call, request)
            }
        }
    }

    fn shutdown(&mut self, pin: &SessionKey) -> Result<()> {
        self.fenced = true;
        self.review = None;
        self.step = None;
        // Attempt all three cleanups even if an earlier one fails.
        let scripts = self.scripts.shutdown(pin);
        let controls = self.controls.shutdown();
        let frames = self.frames.shutdown();
        scripts.and(controls).and(frames)
    }
}
