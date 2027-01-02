use super::{Identity, LIFETIME, choose, notice, stopped, targets::Checked};
use crate::{
    backend::{Runtime, SessionKey},
    native_session::{AutomationGrant, agent, environment, host, pipe, policy::Child, transition},
    session_agent::{self, Consent, Failure, Handler, Reply, Request},
};
use anyhow::{Context, Result, ensure};
use std::{
    os::windows::io::{FromRawHandle, OwnedHandle},
    path::Path,
    ptr::null_mut,
    time::Instant,
};
use windows::{
    Win32::{
        Foundation::{ERROR_ALREADY_EXISTS, GetLastError},
        System::Threading::CreateMutexW,
    },
    core::w,
};
use windows_sys::Win32::System::RemoteDesktop::*;

fn snapshot(child: u32, console: u32) -> Result<Identity> {
    transition::phase()?.allow_open()?;
    ensure!(
        environment::configured() == environment::Provider::Termsrv,
        "无法确认 Windows 原生分身环境"
    );
    let station = agent::session_info(child, WTSWinStationName)?;
    let station = String::from_utf16(station.strip_suffix(&[0]).unwrap_or(&station))?;
    let mut raw = null_mut();
    let mut bytes = 0;
    ensure!(
        unsafe {
            WTSQuerySessionInformationW(null_mut(), child, WTSSessionInfo, &mut raw, &mut bytes)
        } != 0
            && !raw.is_null(),
        "无法核对分身登录状态"
    );
    // WTS owns this allocation. Do not retain or report account names.
    let info = unsafe {
        let info = (bytes as usize == size_of::<WTSINFOW>())
            .then(|| raw.cast::<WTSINFOW>().read_unaligned());
        WTSFreeMemory(raw.cast());
        info.context("分身信息不完整")?
    };
    ensure!(
        info.SessionId == child
            && info.State == WTSActive
            && unsafe { WTSGetActiveConsoleSessionId() } == console,
        "原生分身或主桌面已变化"
    );
    let identity = Identity {
        child,
        console,
        station,
        logon: info.LogonTime,
        connected: info.ConnectTime,
        disconnected: info.DisconnectTime,
    };
    identity.validate()?;
    Ok(identity)
}

fn controller(root: &Path) -> Result<Identity> {
    ensure!(!stopped(root)?, "已暂停分身自动化");
    let Child::Active(child) = host::active()? else {
        anyhow::bail!("请先打开 Windows 原生分身");
    };
    // Only the parent can establish which child belongs to this console.
    snapshot(child, pipe::session(std::process::id())?)
}

fn recheck_controller(expected: &Identity, root: &Path) -> Result<()> {
    ensure!(*expected == controller(root)?, "子会话已变化");
    Ok(())
}

pub(crate) fn offer_on_connection(id: u32) -> Result<()> {
    let root = crate::update_gate::install_dir()?;
    let expected = controller(&root)?;
    ensure!(expected.child == id, "连接目标已变化");
    let exe = root.join("savemyliver.exe");
    let check = || recheck_controller(&expected, &root);
    super::launch::request(id, &exe, check)
}

/// Explicit discovery only. Never probe the listener from a status refresh.
pub(crate) fn discover_runtime() -> Result<Runtime> {
    let root = crate::local_paths::home()?;
    let expected = controller(&root)?;
    let live = || recheck_controller(&expected, &root);
    let runtime = session_agent::discover(expected.child, expected.console, live)?;
    live()?;
    Ok(runtime)
}

/// Preserve Unknown after a possible dispatch. Never look up a new generation
/// to repair a failed request, even when tracking or stopping an old run.
pub(crate) fn agent_request(pin: &SessionKey, request: Request) -> Result<Reply, Failure> {
    let root = crate::local_paths::home().map_err(|_| Failure::Unavailable)?;
    let expected = controller(&root).map_err(|_| Failure::Stale)?;
    session_agent::request(expected.child, expected.console, pin, request, || {
        recheck_controller(&expected, &root)
    })
}

fn local_child() -> Result<Identity> {
    let child = pipe::session(std::process::id())?;
    let console = unsafe { WTSGetActiveConsoleSessionId() };
    ensure!(
        child != console && (1..u32::MAX).contains(&child),
        "请在原生分身内启动自动化代理"
    );
    snapshot(child, console)
}

fn single_instance() -> Result<OwnedHandle> {
    let handle = unsafe { CreateMutexW(None, false, w!("Local\\SaveMyLiver.NativeAutomation")) }?;
    let exists = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
    let guard = unsafe { OwnedHandle::from_raw_handle(handle.0) };
    ensure!(!exists, "分身自动化代理已打开");
    Ok(guard)
}

/// For the dedicated, argument-free child command only. The factory is not
/// called until all questions are answered and the revoke window is visible.
pub(crate) fn offer_automation<H: Handler>(
    input_available: bool,
    build: impl FnOnce(Consent, AutomationGrant) -> Result<H>,
) -> Result<()> {
    let expected = local_child()?;
    ensure!(
        !unsafe { windows::Win32::UI::Shell::IsUserAnAdmin() }.as_bool(),
        "请在分身中以普通用户打开护肝酱"
    );
    let _instance = single_instance()?;
    let root = crate::local_paths::home()?;
    ensure!(!stopped(&root)?, "已暂停分身自动化");
    let expires = Instant::now() + LIFETIME;
    let Some(consent) = choose(|right| {
        if right == super::Right::Input && !input_available {
            return Ok(false);
        }
        notice::confirm(right)
    })?
    else {
        return Ok(());
    };
    let (child, console) = (expected.child, expected.console);
    let grant = AutomationGrant::new(child, consent, move || {
        let current = local_child()?;
        let stop = stopped(&root)?;
        expected.recheck(&current, Instant::now(), expires, stop)
    });
    grant.live()?;
    notice::while_visible(consent, &grant, || {
        grant.live()?;
        let mut handler = Checked::new(build(consent, grant.clone())?, grant.clone());
        session_agent::serve(child, console, consent, || grant.live(), &mut handler)
    })
}
