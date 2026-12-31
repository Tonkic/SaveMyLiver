//! Manager-only verification. Does not start/stop services or log anyone off.
use super::{Direction, registry};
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
    ptr::{null, null_mut},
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

fn snapshot(flags: u32, pid: u32) -> Result<OwnedHandle> {
    let raw = unsafe { CreateToolhelp32Snapshot(flags, pid) };
    if raw == INVALID_HANDLE_VALUE || raw.is_null() {
        return Err(io::Error::last_os_error()).context("无法核对进程状态");
    }
    Ok(unsafe { OwnedHandle::from_raw_handle(raw) })
}

fn no_controller() -> Result<()> {
    let processes = snapshot(TH32CS_SNAPPROCESS, 0)?;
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

fn no_other_sessions() -> Result<()> {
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
    let safe = list
        .iter()
        .any(|s| s.SessionId == console && s.State == WTSActive)
        && list
            .iter()
            .all(|s| s.SessionId == 0 || s.SessionId == console || s.State == WTSListen);
    unsafe {
        WTSFreeMemory(rows.cast());
    }
    ensure!(
        safe,
        "仍有其他登录、断开或正在切换的会话。请先保存工作并由本人注销，再重试。"
    );
    Ok(())
}

struct Service(SC_HANDLE);
impl Drop for Service {
    fn drop(&mut self) {
        unsafe {
            CloseServiceHandle(self.0);
        }
    }
}
fn service_pid() -> Result<u32> {
    unsafe {
        let scm = OpenSCManagerW(null(), null(), SC_MANAGER_CONNECT);
        ensure!(!scm.is_null(), "无法连接本机服务管理器");
        let scm = Service(scm);
        let service = OpenServiceW(scm.0, w!("TermService").0, SERVICE_QUERY_STATUS);
        ensure!(!service.is_null(), "无法查询远程桌面服务");
        let service = Service(service);
        let mut state = SERVICE_STATUS_PROCESS::default();
        let mut bytes = 0;
        ensure!(
            QueryServiceStatusEx(
                service.0,
                SC_STATUS_PROCESS_INFO,
                (&mut state as *mut SERVICE_STATUS_PROCESS).cast(),
                size_of::<SERVICE_STATUS_PROCESS>() as u32,
                &mut bytes
            ) != 0
                && state.dwCurrentState == SERVICE_RUNNING
                && state.dwProcessId != 0,
            "远程桌面服务未运行或正在切换，请先核对"
        );
        Ok(state.dwProcessId)
    }
}

fn verify_runtime(action: Direction, original: &Path, system: &Path) -> Result<()> {
    let pid = service_pid()?;
    let modules = snapshot(TH32CS_SNAPMODULE, pid)?;
    let raw = modules.as_raw_handle();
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
            && service_pid()? == pid
            && native
            && wrapper == (action == Direction::Native),
        "运行中的服务与配置不一致，请核对是否已重启 Windows"
    );
    Ok(())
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
    verify_runtime(action, &dll, &inbox)?;
    Ok(CheckedFiles {
        _files: files,
        digest: hash.finalize().into(),
    })
}

fn idle(root: &Path) -> Result<()> {
    ensure!(!root.join("STOP").try_exists()?, "停止标记已开启，未切换");
    crate::dispatch::require_update_settled(root)?;
    crate::dispatch::require_daily_settled(root)?;
    ensure!(
        !crate::dispatch::input_pending_path(root, None).try_exists()?
            && !crate::dispatch::has_any_input_pending(root)?,
        "有未核实的输入回执。请先在原通道核对效果和释放，不能通过切换环境解除阻塞。"
    );
    no_controller()?;
    no_other_sessions()
}

pub(crate) fn request(action: Direction) -> Result<Value> {
    ensure!(
        unsafe { IsUserAnAdmin() }.as_bool(),
        "请从管理员权限的护肝酱管理器操作"
    );
    let root = crate::update_gate::install_dir().context("环境切换仅限默认目录的安装版")?;
    let _viewer = host::reserve_viewer()?;
    idle(&root)?;
    let before = registry::read()?;
    let digest = checked_files(action)?.digest;
    before.next(action, &digest)?;
    let effect = match action {
        Direction::Native => {
            "备份当前多开配置并改用 Windows 原生远程桌面服务？\n\n重启后依赖 RDP Wrapper 的多开将不可用。请保留原组件及其配置文件，以便恢复。"
        }
        Direction::Restore => {
            "恢复本机备份的原多开配置？\n\n重启后会恢复使用原有第三方组件，Windows 原生桌面分身将暂停使用。"
        }
    };
    let message = HSTRING::from(format!(
        "{effect}\n\n这是整台电脑的系统更改，影响所有用户。请保存工作并确认没有其他人使用远程桌面。不会立即结束程序或重启。完成后须自行重启 Windows。"
    ));
    let answer = unsafe {
        MessageBoxW(
            None,
            &message,
            w!("护肝酱 · 确认更改系统环境"),
            MB_ICONWARNING | MB_YESNO | MB_DEFBUTTON2,
        )
    };
    if answer != IDYES {
        return Ok(json!({"changed":false}));
    }
    // Acquire the exclusive application lock only after the user decides.
    let activity = crate::update_gate::open(&root, "activity.lock")?;
    activity
        .try_lock()
        .context("有请求、任务或更新进行中，请稍后再试")?;
    idle(&root)?;
    let files = checked_files(action)?;
    ensure!(files.digest == digest, "确认期间组件发生变化，未切换");
    registry::commit(&before, action, &files.digest, || idle(&root))?;
    Ok(json!({"changed":true}))
}

#[cfg(test)]
#[test]
fn input_markers_stop_before_any_system_checks_and_are_not_removed() -> Result<()> {
    for channel in [None, Some("example")] {
        let root = tempfile::tempdir()?;
        let path = crate::dispatch::input_pending_path(root.path(), channel);
        std::fs::create_dir_all(path.parent().unwrap())?;
        std::fs::write(&path, b"unchanged")?;
        assert!(
            idle(root.path())
                .unwrap_err()
                .to_string()
                .contains("未核实的输入")
        );
        assert_eq!(std::fs::read(path)?, b"unchanged");
    }
    Ok(())
}
