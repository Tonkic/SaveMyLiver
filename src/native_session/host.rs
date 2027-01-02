//! The interactive viewer is a separate instance of the installed application.
use super::{
    environment,
    policy::{Child, child_id},
    rdp, transition,
};
use anyhow::{Context, Result, ensure};
use serde_json::Value;
use std::{
    io,
    os::windows::{
        io::{FromRawHandle, OwnedHandle},
        process::CommandExt,
    },
    process::{Child as ViewerProcess, Command, Stdio},
};
use windows::{
    Win32::{
        Foundation::{ERROR_ALREADY_EXISTS, GetLastError},
        System::{
            RemoteDesktop::*,
            Threading::{CREATE_NO_WINDOW, CreateMutexW},
        },
        UI::WindowsAndMessaging::*,
    },
    core::{BOOL, HSTRING, PWSTR, w},
};

// The GUI may already have called FreeConsole. Never duplicate its stale
// console handles into the viewer, including when started via UAC.
fn viewer_command() -> Result<Command> {
    let exe = std::env::current_exe().context("无法定位护肝酱程序")?;
    let mut command = Command::new(&exe);
    command
        .current_dir(exe.parent().context("无法定位护肝酱目录")?)
        .creation_flags(CREATE_NO_WINDOW.0)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    Ok(command)
}

pub(crate) fn launch() -> Result<ViewerProcess> {
    viewer_command()?
        .arg("native-session")
        .spawn()
        .context("无法创建桌面分身进程")
}

#[cfg(test)]
#[test]
fn viewer_launch_from_detached_manager() -> Result<()> {
    // Only detach an isolated test process, never the runner's console. The
    // child is this test harness in list-only mode, not a real session.
    const PROBE: &str = "SML_TEST_DETACHED_VIEWER";
    if let Some(marker) = std::env::var_os(PROBE) {
        unsafe { windows::Win32::System::Console::FreeConsole() }?;
        ensure!(viewer_command()?.arg("--list").status()?.success());
        std::fs::write(marker, b"ok")?;
    } else {
        let dir = tempfile::tempdir()?;
        let marker = dir.path().join("probe");
        let status = Command::new(std::env::current_exe()?)
            .args([
                "--exact",
                "native_session::host::viewer_launch_from_detached_manager",
            ])
            .env(PROBE, &marker)
            .creation_flags(windows::Win32::System::Threading::CREATE_NEW_CONSOLE.0)
            .status()?;
        ensure!(status.success(), "detached viewer probe failed");
        ensure!(std::fs::read(marker)? == b"ok");
    }
    Ok(())
}

fn enabled() -> Result<bool> {
    let mut value = BOOL::default();
    unsafe { WTSIsChildSessionsEnabled(&mut value) }
        .ok()
        .context("无法查询 Windows 子会话开关")?;
    Ok(value.as_bool())
}

pub(super) fn child() -> Result<Child> {
    let mut id = u32::MAX;
    let query = if unsafe { WTSGetChildSessionId(&mut id) }.as_bool() {
        Ok(id)
    } else {
        Err(io::Error::last_os_error())
    };
    let Some(id) = child_id(query).context("无法确认 Windows 子会话编号")? else {
        return Ok(Child::Absent);
    };
    let mut buf = PWSTR::null();
    let mut len = 0;
    // WTS owns the returned buffer; WTSConnectState is an enum, not a string.
    unsafe {
        WTSQuerySessionInformationW(None, id, WTSConnectState, &mut buf, &mut len)
            .context("无法查询子会话连接状态")?;
        ensure!(!buf.is_null(), "Windows 未返回连接状态");
        let state = (len as usize == size_of::<WTS_CONNECTSTATE_CLASS>())
            .then(|| buf.0.cast::<WTS_CONNECTSTATE_CLASS>().read_unaligned());
        WTSFreeMemory(buf.0.cast());
        let state = state.context("Windows 返回的连接状态无效")?;
        Ok(if state == WTSActive {
            Child::Active(id)
        } else if state == WTSDisconnected {
            Child::Disconnected(id)
        } else {
            Child::Busy(id)
        })
    }
}

pub(crate) fn status() -> Result<Value> {
    let phase = transition::phase().context("无法确认桌面分身环境状态")?;
    let report = match child().and_then(|child| Ok(child.report(enabled()?))) {
        Ok(report) => report,
        Err(_) if phase == transition::Phase::Review => {
            // WTS may be unavailable during an interrupted service restart.
            let mut unknown = Child::Absent.report(false);
            unknown["state"] = Value::from("unknown");
            unknown["enabled"] = Value::Null;
            unknown
        }
        Err(e) => return Err(e),
    };
    let mut result = environment::configured().append_to(report);
    result["environment_phase"] = Value::from(phase.label());
    if phase.allow_open().is_err() {
        result["native_connect_blocker"] = Value::from(phase.label());
    }
    Ok(result)
}

pub(super) fn active() -> Result<Child> {
    console()?;
    ensure!(enabled()?, "Windows 子会话功能未启用");
    child()
}

fn confirm(text: &str) -> bool {
    unsafe {
        MessageBoxW(
            None,
            &HSTRING::from(text),
            w!("护肝酱 · Windows 原生分身（实验）"),
            MB_ICONWARNING | MB_YESNO | MB_DEFBUTTON2,
        ) == IDYES
    }
}

pub(super) fn console() -> Result<()> {
    let mut current = 0;
    unsafe { ProcessIdToSessionId(std::process::id(), &mut current) }?;
    ensure!(
        current != 0 && current != u32::MAX && current == unsafe { WTSGetActiveConsoleSessionId() },
        "请从本机主桌面打开分身，不能嵌套连接"
    );
    Ok(())
}

pub(super) fn reserve_viewer() -> Result<OwnedHandle> {
    // Use existence, not mutex ownership. Close our handle on every exit path.
    let mutex = unsafe { CreateMutexW(None, false, w!("Local\\SaveMyLiver.NativeSession")) }?;
    let existed = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
    let guard = unsafe { OwnedHandle::from_raw_handle(mutex.0) };
    ensure!(!existed, "分身窗口正在使用或正在切换环境");
    Ok(guard)
}

fn check_environment() -> Result<()> {
    transition::phase()?.allow_open()?;
    environment::configured().check()
}

fn open() -> Result<()> {
    console()?;
    let _guard = reserve_viewer()?;
    let target = child()?;
    let action = match target {
        Child::Absent => "创建 Windows 子会话".to_owned(),
        Child::Disconnected(id) => {
            format!("重新连接已断开的 Windows 子会话 {id}（可能由其他工具创建）")
        }
        _ => anyhow::bail!("已有活动或正在切换的子会话，请在原窗口处理"),
    };
    check_environment()?;
    if !enabled()? {
        ensure!(
            target == Child::Absent,
            "子会话已存在但系统开关已关闭，请先核对原会话"
        );
        if !confirm(
            "是否启用本机 Windows 子会话功能？\n\n这会更改系统设置，关闭窗口后仍然有效。启用后会另行确认连接。",
        ) {
            return Ok(());
        }
        console()?;
        check_environment()?;
        ensure!(
            child()? == target && !enabled()?,
            "系统状态已变化，未修改设置"
        );
        unsafe { WTSEnableChildSessions(true) }
            .ok()
            .context("启用失败，请检查管理员权限和 Windows 策略")?;
        ensure!(enabled()?, "无法确认 Windows 子会话功能已启用");
    }
    let prompt = HSTRING::from(format!(
        "是否{action}？\n\n分身与主桌面共享账户和文件，不是沙盒。关闭窗口会断开，不会注销。\n\n是：连接并通过 Windows 一次性任务打开分身授权窗口。权限仍由你在分身内确认。\n否：仅连接，不启动自动化。\n取消：不连接。"
    ));
    let automation = match unsafe {
        MessageBoxW(
            None,
            &prompt,
            w!("护肝酱 · 连接桌面分身"),
            MB_ICONQUESTION | MB_YESNOCANCEL | MB_DEFBUTTON3,
        )
    } {
        IDYES => true,
        IDNO => false,
        _ => return Ok(()),
    };
    rdp::show(
        || {
            console()?;
            check_environment()?;
            target.check_start(enabled()?, child()?)
        },
        || {
            console()?;
            target.verify(child()?)
        },
        automation,
    )
}

pub(crate) fn run() -> Result<()> {
    open().inspect_err(|e| unsafe {
        MessageBoxW(
            None,
            &HSTRING::from(format!("{e:#}")),
            w!("护肝酱 · 原生分身已停止"),
            MB_ICONERROR | MB_OK,
        );
    })
}
