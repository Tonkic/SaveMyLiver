//! The detached worker only runs a package it independently verifies with GitHub.
use super::*;

fn yomori_absent() -> Result<bool> {
    use windows::Win32::{
        Foundation::{CloseHandle, ERROR_NO_MORE_FILES},
        System::Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
            TH32CS_SNAPPROCESS,
        },
    };
    // SAFETY: this process owns the snapshot. Each call receives a sized, live entry.
    unsafe {
        let handle = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0)?;
        let mut row = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut next = Process32FirstW(handle, &mut row);
        let absent = loop {
            if let Err(error) = next {
                break error.code() == ERROR_NO_MORE_FILES.to_hresult();
            }
            let end = row
                .szExeFile
                .iter()
                .position(|x| *x == 0)
                .unwrap_or(row.szExeFile.len());
            if String::from_utf16_lossy(&row.szExeFile[..end]).eq_ignore_ascii_case("Yomori.exe") {
                break false;
            }
            next = Process32NextW(handle, &mut row);
        };
        CloseHandle(handle)?;
        Ok(absent)
    }
}

fn check_records(root: &Path, manual: bool) -> Result<()> {
    // An outstanding configuration change can still be running in the controller.
    ensure!(
        !root.join(crate::dispatch::UPDATE_PENDING).try_exists()?,
        "每日配置正在更新或等待核对"
    );
    ensure!(
        manual || !root.join("STOP").try_exists()?,
        "已暂停自动更新，可选择立即更新并重启"
    );
    gate::require_dispatch_idle(root)
}

struct UpdateSource<'a>(&'a Path);

impl crate::service::upgrade::UpdateCheck for UpdateSource<'_> {
    type Running = Value;
    fn local_idle(&self, manual: bool) -> Result<()> {
        check_records(self.0, manual)
    }
    fn queue(&self) -> Result<crate::service::upgrade::Queue<Value>> {
        use crate::service::upgrade::Queue;
        // A native-only install never needs a loopback client. If a legacy
        // process is present, keep the same safety check regardless of UI mode.
        if yomori_absent()? {
            return Ok(Queue::Absent);
        }
        Ok(
            match Local::new()
                .and_then(|api| api.raw_call("yomori_status", json!({"log_lines":0}), Some(3)))
            {
                Ok(reply) if queue_idle(&reply) => Queue::Idle,
                Ok(reply) if reply["structured"]["queue"]["isRunning"] == true => {
                    Queue::Busy(reply)
                }
                _ => Queue::Unknown,
            },
        )
    }
    fn busy_error(&self, reply: Value) -> anyhow::Error {
        match priority::offer(&reply).context("请在监控中确认并停止任务后再更新") {
            Ok(busy) => busy.into(),
            Err(error) => error,
        }
    }
}

pub(super) fn idle(root: &Path, manual: bool) -> Result<bool> {
    crate::service::upgrade::check(&UpdateSource(root), manual)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    channel: Channel,
    digest: String,
    file: String,
    #[serde(default)]
    manual: bool,
}

fn package_path(dir: &Path, name: &str) -> Result<PathBuf> {
    ensure!(
        name.len() <= 100
            && name.ends_with(".pkg")
            && name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b)),
        "暂存名无效"
    );
    Ok(dir.join(name))
}

fn matches_target(identity: &Value, item: &Asset) -> bool {
    if item.zipped {
        identity["kind"] == "beta" && identity["build"].as_str() == Some(item.target.as_str())
    } else {
        identity["kind"] == "stable" && identity["version"].as_str() == Some(item.target.as_str())
    }
}

fn trial(root: &Path, item: &Asset) -> Result<()> {
    let path = root.join(EXE);
    ensure!(packs::plain(&path)?.is_file(), "新版程序缺失");
    let mut child = command(&path)
        .current_dir(root)
        .args(["gui", TRIAL])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let check = (|| -> Result<()> {
        let output = child.stdout.take().context("缺少启动回执")?;
        let line = receive(output, Duration::from_secs(30))?;
        let identity: Value = serde_json::from_str(&line)?;
        ensure!(
            matches_target(&identity, item) && child.try_wait()?.is_none(),
            "新版启动校验失败"
        );
        writeln!(child.stdin.take().context("无法确认启动")?, "ACCEPT")?;
        Ok(())
    })();
    if check.is_err() {
        // Only our own unconfirmed trial, before the UI can take any work.
        let _ = child.kill();
        child.wait()?;
    }
    check
}

fn wait_released(exe: &Path) -> Result<()> {
    let start = Instant::now();
    loop {
        if fs::OpenOptions::new()
            .read(true)
            .write(true)
            .share_mode(0)
            .open(exe)
            .is_ok()
        {
            return Ok(());
        }
        ensure!(start.elapsed() < Duration::from_secs(15), "程序仍在使用中");
        thread::sleep(Duration::from_millis(150));
    }
}

fn restore(root: &Path, previous: &Path, hashes: &[(String, String)]) -> Result<()> {
    for (name, digest) in hashes {
        let target = root.join(name);
        if verified(&target, digest).is_ok() {
            continue;
        }
        let backup = previous.join(name);
        let _locked = verified(&backup, digest)?;
        plugins::atomic(&target, &fs::read(backup)?)?;
        verified(&target, digest)?;
    }
    Ok(())
}

fn run() -> Result<()> {
    let root = packs::home()?;
    let local = PathBuf::from(env::var_os("LOCALAPPDATA").context("本机目录不可用")?);
    let dir = root.join("updates");
    let previous = dir.join("previous");
    ensure!(
        root == local.join("SaveMyLiver")
            && packs::plain(&root)?.is_dir()
            && packs::plain(&dir)?.is_dir()
            && packs::plain(&previous)?.is_dir()
            && packs::plain(&root.join("unins000.exe"))?.is_file()
            && env::current_exe()?.canonicalize()? == previous.join(EXE).canonicalize()?,
        "更新目录无效"
    );
    let request: Request = serde_json::from_str(&receive(io::stdin(), Duration::from_secs(10))?)?;
    ensure!(load()? == request.channel, "通道已变更");
    let item = latest(&client()?, request.channel)?.context("版本已变更，请重新检查")?;
    ensure!(item.hash == request.digest, "版本已变更，请重新检查");
    let path = package_path(&dir, &request.file)?;
    let meta = packs::plain(&path)?;
    ensure!(meta.is_file() && meta.len() == item.size, "更新包不完整");
    let mut bytes = Vec::new();
    fs::File::open(path)?
        .take(item.size + 1)
        .read_to_end(&mut bytes)?;
    let (setup, digest) = unpack(&bytes, &item, &dir)?;
    drop(bytes);
    let _installer = verified(&setup, &digest)?;
    let mut hashes = Vec::new();
    let mut backups = Vec::new();
    for name in [DLL, EXE] {
        let source = root.join(name);
        ensure!(packs::plain(&source)?.is_file(), "程序文件无效");
        let hash = sha(&mut fs::File::open(source)?)?;
        backups.push(verified(&previous.join(name), &hash)?);
        hashes.push((name.to_owned(), hash));
    }
    idle(&root, request.manual)?;
    let activity = gate::open(&root, "activity.lock")?;
    let waiting = Instant::now();
    loop {
        match activity.try_lock() {
            Ok(()) => break,
            Err(fs::TryLockError::WouldBlock)
                if request.manual && waiting.elapsed() < Duration::from_secs(10) =>
            {
                thread::sleep(Duration::from_millis(150))
            }
            Err(e) => return Err(e).context("MCP 或其他任务正在执行"),
        }
    }
    let drain = gate::open(&root, "drain.lock")?;
    ensure!(load()? == request.channel, "通道已变更");
    writeln!(io::stdout(), "READY")?;
    io::stdout().flush()?;
    ensure!(
        receive(io::stdin(), Duration::from_secs(20))? == "COMMIT",
        "交接已取消"
    );
    let exe = root.join(EXE);
    let marker = root.join(FAILED);
    let mut attempted = false;
    let result = (|| -> Result<()> {
        drain.lock()?;
        wait_released(&exe)?;
        ensure!(load()? == request.channel, "通道已变更");
        let queue_confirmed = idle(&root, request.manual)?;
        // Record before starting setup. A rejected build cannot cause a restart loop.
        plugins::atomic(&marker, item.hash.as_bytes())?;
        attempted = true;
        let status = command(&setup)
            .current_dir(&root)
            .args([
                "/VERYSILENT",
                "/NORESTART",
                "/SUPPRESSMSGBOXES",
                "/SP-",
                "/NOCLOSEAPPLICATIONS",
                "/SMLUPDATE=1",
            ])
            .arg(format!("/DIR={}", root.display()))
            .arg(if request.manual {
                "/SMLMANUAL=1"
            } else {
                "/SMLMANUAL=0"
            })
            .env("SML_QUEUE_IDLE", if queue_confirmed { "1" } else { "0" })
            .status()?;
        ensure!(status.success(), "安装未完成");
        trial(&root, &item)
    })();
    if result.is_ok() {
        let _ = fs::remove_file(marker);
    } else {
        if attempted {
            restore(&root, &previous, &hashes)?;
        }
        let _original = verified(&exe, &hashes[1].1)?;
        drop(drain);
        drop(activity);
        let manager = command(&exe).current_dir(&root).arg("gui").spawn()?;
        drop(manager);
    }
    result
}

pub(crate) fn worker() -> Result<()> {
    if let Err(e) = run() {
        // Do not include URLs, local paths or raw service replies in the UI.
        let _ = writeln!(io::stdout(), "更新源、文件或空闲状态未通过复核");
        return Err(e);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> Asset {
        Asset {
            target: "a".repeat(40),
            label: String::new(),
            url: String::new(),
            hash: plugins::hash(b"setup"),
            size: 5,
            zipped: true,
        }
    }

    #[test]
    fn both_install_modes_preserve_history_and_refuse_live_workers() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        let pending = crate::dispatch::input_pending_path(root, Some("lane"));
        fs::create_dir_all(pending.parent().unwrap())?;
        for path in [
            pending,
            root.join("STOP"),
            root.join("runs/rust-daily/pending.json"),
        ] {
            fs::write(&path, b"retain")?;
            assert_eq!(
                check_records(root, false).is_err(),
                path == root.join("STOP")
            );
            check_records(root, true)?;
            assert_eq!(fs::read(&path)?, b"retain");
            fs::remove_file(path)?;
        }
        let patrol = crate::dispatch::patrol_path(root, "lane");
        fs::create_dir_all(patrol.parent().unwrap())?;
        let record = json!({"channel_id":"lane","task":"t","run_id":"run","started":1,"last_progress":1,"checked":1,"attempts":0,"seen_running":true,"reason":"ended_unverified","offset":null,"milestones":[],"recovery":null});
        fs::write(&patrol, record.to_string())?;
        check_records(root, false)?;
        let worker = fs::File::create_new(patrol.with_extension("worker"))?;
        worker.try_lock()?;
        assert!(check_records(root, true).is_err());
        assert!(check_records(root, false).is_err());
        drop(worker);
        check_records(root, true)?;
        check_records(root, false)?;
        let active = crate::dispatch::dispatch_lock_for(root, Some("lane"))?;
        assert!(check_records(root, true).is_err() && check_records(root, false).is_err());
        drop(active);
        assert_eq!(fs::read_to_string(&patrol)?, record.to_string());
        fs::write(root.join(crate::dispatch::UPDATE_PENDING), b"{}")?;
        assert!(check_records(root, true).is_err());
        assert!(check_records(root, false).is_err());
        let legacy: Request =
            serde_json::from_value(json!({"channel":"beta","file":"file.pkg","digest":"old"}))?;
        assert!(!legacy.manual);
        Ok(())
    }

    #[test]
    fn trial_requires_matching_channel_and_full_identity() {
        let mut item = fixture();
        let identity = json!({"kind":"beta","build":item.target,"version":"0.1.3"});
        assert!(matches_target(&identity, &item));
        assert!(!matches_target(
            &json!({"kind":"beta","build":"aaaaaaaa"}),
            &item
        ));
        item.zipped = false;
        item.target = "0.1.3".into();
        assert!(!matches_target(&identity, &item));
        assert!(matches_target(
            &json!({"kind":"stable","version":"0.1.3"}),
            &item
        ));
        assert!(!matches_target(
            &json!({"kind":"stable","version":"0.1.2"}),
            &item
        ));
    }

    #[test]
    fn no_external_setup_or_modified_package() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let dir = temp.path();
        for name in [
            "../other.pkg",
            "a/b.pkg",
            "a\\b.pkg",
            "a:payload.pkg",
            "run.exe",
        ] {
            assert!(package_path(dir, name).is_err());
        }
        let mut item = fixture();
        assert!(unpack(b"setup", &item, dir).is_err());
        item.zipped = false;
        assert!(unpack(b"other", &item, dir).is_err());
        let (file, hash) = unpack(b"setup", &item, dir)?;
        fs::write(&file, b"other")?;
        assert!(verified(&file, &hash).is_err());
        Ok(())
    }

    #[test]
    fn rollback_restores_only_verified_program_files_and_pauses_bad_build() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        let previous = root.join("updates/previous");
        fs::create_dir_all(&previous)?;
        let marker = root.join(FAILED);
        let digest = "a".repeat(64);
        fs::write(&marker, &digest)?;
        assert!(failed(root, &digest)?);
        assert!(!failed(root, &"b".repeat(64))?);
        let settings = root.join("settings.json");
        fs::write(&settings, b"keep")?;
        let mut hashes = Vec::new();
        for name in [DLL, EXE] {
            fs::write(root.join(name), b"original")?;
            snapshot(root, &previous, name)?;
            hashes.push((name.to_owned(), plugins::hash(b"original")));
            fs::write(root.join(name), b"rejected")?;
        }
        restore(root, &previous, &hashes)?;
        assert_eq!(fs::read(root.join(EXE))?, b"original");
        assert_eq!(fs::read(root.join(DLL))?, b"original");
        assert_eq!(fs::read(settings)?, b"keep");
        fs::write(previous.join(EXE), b"tampered")?;
        fs::write(root.join(EXE), b"current")?;
        assert!(restore(root, &previous, &hashes).is_err());
        assert_eq!(fs::read(root.join(EXE))?, b"current");
        Ok(())
    }
}
