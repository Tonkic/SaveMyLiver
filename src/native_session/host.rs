//! The interactive viewer is a separate instance of the installed application.
use super::{
    policy::{Child, child_id},
    rdp,
};
use anyhow::{Context, Result, ensure};
use serde_json::Value;
use std::{
    io,
    os::windows::{
        io::{FromRawHandle, OwnedHandle},
        process::CommandExt,
    },
    process::Command,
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

pub(crate) fn launch() -> Result<()> {
    Command::new(std::env::current_exe()?)
        .arg("native-session")
        .creation_flags(CREATE_NO_WINDOW.0)
        .spawn()?;
    Ok(())
}

fn enabled() -> Result<bool> {
    let mut value = BOOL::default();
    unsafe { WTSIsChildSessionsEnabled(&mut value) }
        .ok()
        .context("无法查询 Windows 子会话开关")?;
    Ok(value.as_bool())
}

fn child() -> Result<Child> {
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
    Ok(child()?.report(enabled()?))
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

fn console() -> Result<()> {
    let mut current = 0;
    unsafe { ProcessIdToSessionId(std::process::id(), &mut current) }?;
    ensure!(
        current != 0 && current != u32::MAX && current == unsafe { WTSGetActiveConsoleSessionId() },
        "请从本机主桌面打开分身，不能嵌套连接"
    );
    Ok(())
}

fn open() -> Result<()> {
    console()?;
    // Use existence, not mutex ownership. Close our handle on every exit path.
    let mutex = unsafe { CreateMutexW(None, false, w!("Local\\SaveMyLiver.NativeSession")) }?;
    let existed = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
    let _guard = unsafe { OwnedHandle::from_raw_handle(mutex.0) };
    ensure!(!existed, "原生分身窗口已打开或正在连接");
    let target = child()?;
    let action = match target {
        Child::Absent => "创建 Windows 子会话".to_owned(),
        Child::Disconnected(id) => {
            format!("重新连接已断开的 Windows 子会话 {id}（可能由其他工具创建）")
        }
        _ => anyhow::bail!("已有活动或正在切换的子会话，请在原窗口处理"),
    };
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
        ensure!(
            child()? == target && !enabled()?,
            "系统状态已变化，未修改设置"
        );
        unsafe { WTSEnableChildSessions(true) }
            .ok()
            .context("启用失败，请检查管理员权限和 Windows 策略")?;
        ensure!(enabled()?, "无法确认 Windows 子会话功能已启用");
    }
    if !confirm(&format!(
        "是否{action}？\n\n分身与主桌面共享账户和文件，不是沙盒。请勿同时用其他工具连接。仅供手动使用，关闭窗口将断开连接，不会主动注销。"
    )) {
        return Ok(());
    }
    rdp::show(
        || {
            console()?;
            target.check_start(enabled()?, child()?)
        },
        || {
            console()?;
            target.verify(child()?)
        },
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
