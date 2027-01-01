//! Manager-only, locally confirmed changes. Never log users off or reboot Windows.
mod modules;
mod services;
use super::{Activation, Direction, registry};
use crate::native_session::{host, policy::Child};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{self, Read},
    os::windows::{
        fs::OpenOptionsExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::{Path, PathBuf},
    ptr::null_mut,
};
use windows::{
    Win32::{
        System::{Com::CoTaskMemFree, SystemInformation::GetSystemDirectoryW},
        UI::{
            Shell::{FOLDERID_ProgramFiles, IsUserAnAdmin, KF_FLAG_DEFAULT, SHGetKnownFolderPath},
            WindowsAndMessaging::{IDYES, MB_DEFBUTTON2, MB_ICONWARNING, MB_YESNO, MessageBoxW},
        },
    },
    core::{HSTRING, w},
};
use windows_sys::Win32::{
    Foundation::{ERROR_NO_MORE_FILES, GetLastError, INVALID_HANDLE_VALUE},
    Storage::FileSystem::FILE_SHARE_READ,
    System::{Diagnostics::ToolHelp::*, RemoteDesktop::*, Services::*},
};

fn terminated(buf: &[u16]) -> Result<String> {
    let end = buf
        .iter()
        .position(|v| *v == 0)
        .context("无法确认程序名称")?;
    Ok(String::from_utf16(&buf[..end])?)
}

fn system_dir() -> Result<PathBuf> {
    let mut buf = [0u16; 512];
    let length = unsafe { GetSystemDirectoryW(Some(&mut buf)) } as usize;
    ensure!(length > 0 && length < buf.len(), "无法定位系统目录");
    Ok(String::from_utf16(&buf[..length])?.into())
}

fn original_dir() -> Result<PathBuf> {
    // Resolve the fixed system known folder, never the caller's environment.
    let raw = unsafe { SHGetKnownFolderPath(&FOLDERID_ProgramFiles, KF_FLAG_DEFAULT, None) }?;
    let dir = unsafe { raw.to_string() };
    unsafe {
        CoTaskMemFree(Some(raw.0.cast()));
    }
    Ok(PathBuf::from(dir?).join("RDP Wrapper"))
}

fn snapshot(flags: u32, pid: u32) -> io::Result<OwnedHandle> {
    let raw = unsafe { CreateToolhelp32Snapshot(flags, pid) };
    if raw == INVALID_HANDLE_VALUE || raw.is_null() {
        return Err(io::Error::last_os_error());
    }
    Ok(unsafe { OwnedHandle::from_raw_handle(raw) })
}

fn no_controller() -> Result<()> {
    let processes =
        snapshot(TH32CS_SNAPPROCESS, 0).context("无法列出本机进程以检查 Yomori 是否已退出")?;
    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    let raw = processes.as_raw_handle();
    let mut more = unsafe { Process32FirstW(raw, &mut entry) };
    while more != 0 {
        let name = terminated(&entry.szExeFile)?;
        ensure!(
            !name.eq_ignore_ascii_case("Yomori.exe"),
            "请先结束日常任务并退出 Yomori 主控"
        );
        drop(name);
        more = unsafe { Process32NextW(raw, &mut entry) };
    }
    ensure!(
        unsafe { GetLastError() } == ERROR_NO_MORE_FILES,
        "进程检查未完成"
    );
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Disconnected {
    id: u32,
    logon: i64,
    disconnected: i64,
}

fn disconnected(id: u32) -> Result<Disconnected> {
    let mut raw = null_mut();
    let mut bytes = 0;
    ensure!(
        unsafe {
            WTSQuerySessionInformationW(null_mut(), id, WTSSessionInfo, &mut raw, &mut bytes)
        } != 0
            && !raw.is_null(),
        "无法核实断开会话的身份"
    );
    // Only keep the session number and timestamps, never account names.
    let info = unsafe {
        let info = (bytes as usize == size_of::<WTSINFOW>())
            .then(|| raw.cast::<WTSINFOW>().read_unaligned());
        WTSFreeMemory(raw.cast());
        info.context("会话信息不完整")?
    };
    ensure!(
        info.SessionId == id
            && info.State == WTSDisconnected
            && info.LogonTime > 0
            && info.DisconnectTime >= info.LogonTime,
        "无法确认断开会话的登录或断开时间"
    );
    Ok(Disconnected {
        id,
        logon: info.LogonTime,
        disconnected: info.DisconnectTime,
    })
}

fn collect_sessions(
    console: u32,
    rows: &[WTS_SESSION_INFOW],
    query: impl Fn(u32) -> Result<Disconnected>,
) -> Result<Vec<Disconnected>> {
    let mut other = Vec::new();
    let mut present = false;
    for row in rows {
        let id = row.SessionId;
        if id == console {
            ensure!(!present && row.State == WTSActive, "主桌面不在活动状态");
            present = true;
        } else if id != 0 && row.State != WTSListen {
            ensure!(
                id != u32::MAX && row.State == WTSDisconnected,
                "有其他活动、切换中或未知的会话，请先保存工作并核对"
            );
            other.push(query(id)?);
        }
    }
    other.sort_unstable();
    ensure!(
        present && other.windows(2).all(|pair| pair[0].id != pair[1].id),
        "无法核实登录会话"
    );
    Ok(other)
}

fn checked_sessions(root: &Path) -> Result<Vec<Disconnected>> {
    idle(root)?;
    host::console()?;
    ensure!(
        host::child()? == Child::Absent,
        "请先保存分身中的工作并注销分身。仅关闭查看窗口不会注销。"
    );
    let mut rows = null_mut();
    let mut count = 0;
    let console = unsafe { WTSGetActiveConsoleSessionId() };
    ensure!(
        unsafe { WTSEnumerateSessionsW(null_mut(), 0, 1, &mut rows, &mut count) } != 0
            && !rows.is_null(),
        "无法核对其他登录会话"
    );
    // WTS owns the array. Never inspect account names or station strings.
    let list = unsafe { std::slice::from_raw_parts(rows, count as usize) };
    let result = collect_sessions(console, list, disconnected);
    unsafe {
        WTSFreeMemory(rows.cast());
    }
    result
}

struct Service(SC_HANDLE);
impl Drop for Service {
    fn drop(&mut self) {
        unsafe {
            CloseServiceHandle(self.0);
        }
    }
}

fn runtime(original: &Path, system: &Path) -> Result<(bool, bool)> {
    let snapshot = modules::capture()?;
    let raw = snapshot.modules.as_raw_handle();
    let mut entry = MODULEENTRY32W {
        dwSize: size_of::<MODULEENTRY32W>() as u32,
        ..Default::default()
    };
    let mut more = unsafe { Module32FirstW(raw, &mut entry) };
    let mut wrapper = false;
    let mut native = false;
    while more != 0 {
        let name = terminated(&entry.szModule)?;
        if name.eq_ignore_ascii_case("rdpwrap.dll") || name.eq_ignore_ascii_case("termsrv.dll") {
            let path = terminated(&entry.szExePath)?;
            let is_wrapper = name.eq_ignore_ascii_case("rdpwrap.dll");
            let expected = if is_wrapper { original } else { system };
            ensure!(
                path.eq_ignore_ascii_case(expected.to_str().context("系统目录无效")?),
                "运行中的服务组件位置异常"
            );
            if is_wrapper {
                wrapper = true;
            } else {
                native = true;
            }
        }
        drop(name);
        more = unsafe { Module32NextW(raw, &mut entry) };
    }
    ensure!(
        unsafe { GetLastError() } == ERROR_NO_MORE_FILES
            && services::pid()? == snapshot.pid
            && native,
        "远程桌面服务实际加载的组件与预期不一致，请由管理员核对"
    );
    Ok((wrapper, snapshot.retried))
}

fn verify_runtime(expect_wrapper: bool, original: &Path, system: &Path) -> Result<bool> {
    let (wrapper, retried) = runtime(original, system)?;
    ensure!(
        wrapper == expect_wrapper,
        "远程桌面服务实际加载的组件与预期不一致，请由管理员核对"
    );
    Ok(retried)
}

/// Read-only CLI probe. No service control, user-provided targets or writes.
pub(crate) fn check_runtime() -> Result<Value> {
    host::console()?;
    let before = registry::read()?;
    let wrapper = before.setting.context("无法识别 TermService 的标准配置")? == Direction::Restore;
    let retried = verify_runtime(
        wrapper,
        &original_dir()?.join("rdpwrap.dll"),
        &system_dir()?.join("termsrv.dll"),
    )?;
    ensure!(registry::read()? == before, "核验期间远程桌面配置已变化");
    Ok(
        json!({"runtime_verified":true,"rdp_provider":if wrapper {"rdp_wrapper"} else {"termsrv"},"admin_retry":retried,"changed":false}),
    )
}

struct CheckedFiles {
    _files: Vec<File>,
    digest: [u8; 32],
}
fn checked_files(action: Direction) -> Result<CheckedFiles> {
    let original = original_dir()?;
    let system = system_dir()?;
    for dir in [original.as_path(), system.as_path()] {
        ensure!(dir.is_absolute(), "系统目录不是绝对路径");
        for part in dir.ancestors() {
            ensure!(crate::local_paths::plain(part)?.is_dir(), "组件目录无效");
        }
    }
    ensure!(
        !system.join(r"Tasks\RDP Wrapper Autoupdate").try_exists()?,
        "检测到 RDP Wrapper 自动更新任务，请先由管理员核对。护肝酱不会修改任务。"
    );
    let dll = original.join("rdpwrap.dll");
    let inbox = system.join("termsrv.dll");
    let mut files = Vec::new();
    let mut hash = Sha256::new();
    for path in [&dll, &original.join("rdpwrap.ini"), &inbox] {
        ensure!(
            crate::local_paths::plain(path)?.is_file(),
            "原组件缺失或不是普通文件"
        );
        let mut file = File::options()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .open(path)
            .context("无法锁定原组件，请核对安装及占用情况")?;
        let len = file.metadata()?.len();
        ensure!((1..=32 * 1024 * 1024).contains(&len), "组件文件大小异常");
        // Windows servicing may update the inbox DLL across reboots. Only pin
        // the two pre-existing wrapper files that would be used by restore.
        if path.as_path() != inbox.as_path() {
            let mut bytes = Vec::new();
            file.read_to_end(&mut bytes)?;
            ensure!(bytes.len() as u64 == len, "组件读取不完整");
            hash.update(len.to_le_bytes());
            hash.update(bytes);
        }
        files.push(file);
    }
    verify_runtime(action == Direction::Native, &dll, &inbox)?;
    Ok(CheckedFiles {
        _files: files,
        digest: hash.finalize().into(),
    })
}

fn maintenance_ready(root: &Path) -> Result<()> {
    ensure!(
        !root.join("STOP").try_exists()?,
        "停止标记已开启，请核对当前状态"
    );
    crate::dispatch::require_update_settled(root)?;
    // This changes no input permission. Historical outcomes remain untouched,
    // including ones that still prevent dispatch on their original channel.
    crate::update_gate::require_dispatch_idle(root)
}

fn idle(root: &Path) -> Result<()> {
    maintenance_ready(root)?;
    no_controller()
}

fn confirm(message: &str) -> bool {
    unsafe {
        MessageBoxW(
            None,
            &HSTRING::from(message),
            w!("护肝酱 · 确认更改系统环境"),
            MB_ICONWARNING | MB_YESNO | MB_DEFBUTTON2,
        ) == IDYES
    }
}

fn approve(
    action: Direction,
    mode: Activation,
    sessions: &[Disconnected],
    ask: impl Fn(&str) -> bool,
) -> bool {
    if !sessions.is_empty() {
        let ids = sessions
            .iter()
            .map(|s| s.id.to_string())
            .collect::<Vec<_>>()
            .join("、");
        if !ask(&format!(
            "还有已断开的 Windows 会话（编号 {ids}）。断开不等于注销。重启服务或电脑可能中断这些会话中的程序，丢失未保存的工作。\n\n已与所有用户确认、保存工作，并接受中断风险？"
        )) {
            return false;
        }
    }
    let effect = match action {
        Direction::Native => {
            "备份并切换到原生环境？依赖 RDP Wrapper 的多开将不可用。请保留原组件及配置文件，以便恢复。"
        }
        Direction::Restore => {
            "恢复原多开配置？将重新使用原有第三方组件，暂停 Windows 原生桌面分身连接。"
        }
    };
    let method = match mode {
        Activation::Service => {
            "立即重启远程桌面服务 TermService 及原本运行的 UmRdpService，远程桌面将暂时中断。失败时可能再次重启服务以恢复原配置。不会重启电脑。"
        }
        Activation::Reboot => {
            "仅保存配置，不主动停启服务。请稍后手动重启 Windows。若服务提前重启，新配置可能提前生效。"
        }
    };
    ask(&format!(
        "{effect}\n\n{method}\n\n这会影响整台电脑的所有用户。已保存所有工作，确认继续？"
    ))
}

pub(crate) fn request(action: Direction, mode: Activation) -> Result<Value> {
    ensure!(
        unsafe { IsUserAnAdmin() }.as_bool(),
        "请从管理员权限的护肝酱管理器操作"
    );
    let root = crate::update_gate::install_dir().context("环境切换仅限默认目录的安装版")?;
    let _viewer = host::reserve_viewer()?;
    host::console()?;
    let before = registry::read()?;
    let mut retry = if before.pending && mode == Activation::Service {
        let receipt = registry::resume(action)?;
        // Completing an already effective switch does not touch either service
        // or the saved provider. Don't require an unused rollback component.
        let activity = crate::update_gate::open(&root, "activity.lock")?;
        activity.try_lock().context("有任务正在运行，请稍后再试")?;
        let (wrapper, _) = runtime(
            &original_dir()?.join("rdpwrap.dll"),
            &system_dir()?.join("termsrv.dll"),
        )?;
        if wrapper == (action == Direction::Restore) {
            receipt.finish()?;
            return Ok(json!({"changed":false,"activation":"service_verified"}));
        }
        Some(receipt)
    } else {
        before.phase().allow_open()?;
        None
    };
    let sessions = checked_sessions(&root)?;
    let files = checked_files(action)?;
    if let Some(receipt) = &mut retry {
        receipt.prepare_retry(&files.digest)?;
    } else {
        before.next(action, &files.digest)?;
    }
    let controls = (mode == Activation::Service)
        .then(services::Controls::open)
        .transpose()
        .context("无法安全重启服务，请核对详情；也可另选手动重启 Windows")?;
    if !approve(action, mode, &sessions, confirm) {
        return Ok(json!({"changed":false}));
    }
    // Acquire the exclusive application lock only after the user decides.
    let activity = crate::update_gate::open(&root, "activity.lock")?;
    activity
        .try_lock()
        .context("有请求、任务或更新进行中，请稍后再试")?;
    let check = || -> Result<()> {
        ensure!(
            checked_sessions(&root)? == sessions,
            "确认后登录会话已变化，未切换"
        );
        if let Some(c) = &controls {
            c.check_original()?;
        }
        Ok(())
    };
    check()?;
    let locked = checked_files(action)?;
    ensure!(
        locked.digest == files.digest,
        "确认期间组件发生变化，未切换"
    );
    let receipt = if let Some(receipt) = retry {
        receipt.verify()?;
        Some(receipt)
    } else {
        registry::commit(&before, action, &locked.digest, controls.is_some(), check)?
    };
    match (controls, receipt) {
        (Some(c), Some(r)) => {
            c.apply(r, action, &root, &sessions)?;
            Ok(json!({"changed":true,"activation":"service_verified"}))
        }
        (None, None) => Ok(json!({"changed":true,"activation":"restart_required"})),
        _ => anyhow::bail!("配置回执与生效方式不符，请由管理员核对，不要重复提交"),
    }
}

#[cfg(test)]
#[test]
fn maintenance_preserves_history_and_refuses_live_dispatch() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    for channel in [None, Some("example")] {
        let path = crate::dispatch::input_pending_path(root, channel);
        std::fs::create_dir_all(path.parent().unwrap())?;
        std::fs::write(&path, b"unchanged")?;
        let live = crate::dispatch::dispatch_lock_for(root, channel)?;
        assert!(maintenance_ready(root).is_err());
        drop(live);
        maintenance_ready(root)?;
        assert_eq!(std::fs::read(path)?, b"unchanged");
        assert!(crate::dispatch::dispatch_guard_for(root, channel).is_err());
    }
    for file in ["STOP", crate::dispatch::UPDATE_PENDING] {
        let path = root.join(file);
        std::fs::write(&path, [])?;
        assert!(maintenance_ready(root).is_err());
        std::fs::remove_file(path)?;
    }
    let worker = crate::dispatch::patrol_path(root, "example").with_extension("worker");
    std::fs::create_dir_all(worker.parent().unwrap())?;
    let live = File::create_new(&worker)?;
    live.try_lock()?;
    assert!(maintenance_ready(root).is_err());
    drop(live);
    maintenance_ready(root)?;
    Ok(())
}

#[cfg(test)]
#[test]
fn only_identified_disconnected_sessions_can_be_confirmed() -> Result<()> {
    let row = |id, state| WTS_SESSION_INFOW {
        SessionId: id,
        State: state,
        ..Default::default()
    };
    let snapshot = |id| {
        Ok(Disconnected {
            id,
            logon: 10,
            disconnected: 20,
        })
    };
    let active = row(1, WTSActive);
    let other = row(3, WTSDisconnected);
    let sessions = collect_sessions(
        1,
        &[active, other, row(0, WTSDisconnected), row(22, WTSListen)],
        snapshot,
    )?;
    assert_eq!(sessions, [snapshot(3)?]);
    assert_eq!(collect_sessions(1, &[other, active], snapshot)?, sessions);
    for (logon, disconnected) in [(11, 20), (10, 21)] {
        assert_ne!(
            collect_sessions(1, &[active, other], |id| Ok(Disconnected {
                id,
                logon,
                disconnected
            }))?,
            sessions
        );
    }
    for state in [
        WTSActive,
        WTSConnected,
        WTSConnectQuery,
        WTSIdle,
        WTSReset,
        WTSDown,
    ] {
        assert!(collect_sessions(1, &[active, row(3, state)], snapshot).is_err());
    }
    assert!(collect_sessions(1, &[other], snapshot).is_err());
    assert!(collect_sessions(1, &[active, other, other], snapshot).is_err());
    assert!(collect_sessions(1, &[active, other], |_| anyhow::bail!("unknown")).is_err());
    Ok(())
}

#[cfg(test)]
#[test]
fn risk_consent_does_not_replace_the_system_confirmation() {
    let sessions = [Disconnected {
        id: 3,
        logon: 1,
        disconnected: 2,
    }];
    for (mode, method) in [
        (Activation::Service, "立即重启远程桌面服务"),
        (Activation::Reboot, "仅保存配置"),
    ] {
        for answers in [[false, true], [true, false], [true, true]] {
            let calls = std::cell::Cell::new(0);
            let approved = approve(Direction::Native, mode, &sessions, |message| {
                let index = calls.get();
                assert!(message.contains(if index == 0 {
                    "断开不等于注销"
                } else {
                    method
                }));
                calls.set(index + 1);
                answers[index]
            });
            assert_eq!(approved, answers[0] && answers[1]);
            assert_eq!(calls.get(), if answers[0] { 2 } else { 1 });
        }
        assert!(approve(Direction::Restore, mode, &[], |message| message
            .contains(method)
            && message.contains("恢复原多开配置")));
    }
}
