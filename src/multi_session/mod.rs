//! Windows multi-session discovery and conservative connection planning.
//!
//! This module never logs on, disconnects, switches desktops, reads account
//! names, accepts credentials, or starts a process in another session. WTS is
//! used only to enumerate and re-check sessions. A plan is not a connection:
//! an active session may be reused after explicit user confirmation, while a
//! disconnected session still requires the user to use a visible Windows
//! client. The returned runtime is deliberately status-only until an
//! independently authenticated agent proves the exact session generation.

#[cfg(any(windows, test))]
use crate::backend::Id;
use crate::backend::{BackendKind, Operation, Runtime, SessionKey, route};
use anyhow::{Context, Result, ensure};
use serde::Serialize;
use serde_json::{Value, json};
#[cfg(any(windows, test))]
use std::collections::BTreeSet;
#[cfg(windows)]
use std::{
    mem::size_of,
    path::PathBuf,
    process::{Command, Stdio},
};
#[cfg(windows)]
use windows::{
    Win32::System::{
        RemoteDesktop::{ProcessIdToSessionId, WTSGetActiveConsoleSessionId},
        SystemInformation::{GetSystemDirectoryW, GetVersionExW, OSVERSIONINFOEXW},
    },
    core::w,
};
#[cfg(windows)]
use windows_sys::Win32::System::Services::{
    CloseServiceHandle, OpenSCManagerW, OpenServiceW, QueryServiceStatusEx, SC_HANDLE,
    SC_MANAGER_CONNECT, SC_STATUS_PROCESS_INFO, SERVICE_QUERY_STATUS, SERVICE_RUNNING,
    SERVICE_STATUS_PROCESS,
};

#[cfg(any(windows, test))]
const MAX_SESSIONS: usize = 128;
#[cfg(any(windows, test))]
const SESSION_PREFIX: &str = "multi-";

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum State {
    Active,
    Disconnected,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub(crate) struct Session {
    pub(crate) key: SessionKey,
    pub(crate) state: State,
    #[serde(skip)]
    windows_id: u32,
}

impl Session {
    #[cfg(any(windows, test))]
    fn new(row: RawSession) -> Result<Self> {
        ensure!(
            row.id != 0 && row.id != u32::MAX,
            "Windows returned a reserved multi-session ID"
        );
        let state = match row.state {
            RawState::Active => State::Active,
            RawState::Disconnected => State::Disconnected,
            RawState::Listen | RawState::Transition | RawState::System => {
                anyhow::bail!("unsupported Windows session state")
            }
        };
        ensure!(row.logon > 0, "missing Windows session logon generation");
        match state {
            State::Active => ensure!(
                row.connect > 0 && (row.disconnect == 0 || row.disconnect <= row.connect),
                "invalid active Windows session times"
            ),
            State::Disconnected => ensure!(
                row.connect > 0 && row.disconnect >= row.connect,
                "invalid disconnected Windows session times"
            ),
        }
        Ok(Self {
            key: SessionKey {
                backend: BackendKind::Multi,
                // This is a slot identifier, not an account or display name.
                session_id: Id::Token(format!("{SESSION_PREFIX}{}", row.id)),
                session_generation: Id::Token(generation(row)),
            },
            state,
            windows_id: row.id,
        })
    }

    #[cfg(windows)]
    pub(crate) fn label(&self) -> String {
        format!("会话 {}", self.windows_id)
    }

    pub(crate) fn key(&self) -> &SessionKey {
        &self.key
    }

    fn same_generation(&self, other: &Self) -> bool {
        self.windows_id == other.windows_id && self.key == other.key
    }
}

#[cfg(any(windows, test))]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum RawState {
    Active,
    Disconnected,
    Listen,
    Transition,
    System,
}

#[cfg(any(windows, test))]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct RawSession {
    id: u32,
    state: RawState,
    logon: i64,
    connect: i64,
    disconnect: i64,
}

#[cfg(any(windows, test))]
fn generation(row: RawSession) -> String {
    use sha2::{Digest, Sha256};

    let mut digest = Sha256::new();
    digest.update(b"savemyliver.multi-session.v1");
    digest.update(row.id.to_le_bytes());
    digest.update(row.logon.to_le_bytes());
    let bytes = digest.finalize();
    let mut output = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        output.push(char::from(b"0123456789abcdef"[(byte >> 4) as usize]));
        output.push(char::from(b"0123456789abcdef"[(byte & 0x0f) as usize]));
    }
    output
}

#[cfg(any(windows, test))]
fn inventory(console: u32, rows: impl IntoIterator<Item = RawSession>) -> Result<Vec<Session>> {
    ensure!(
        console != 0 && console != u32::MAX,
        "无法确认 Windows 主桌面会话"
    );
    let mut ids = BTreeSet::new();
    let mut sessions = Vec::new();
    for (seen, row) in rows.into_iter().enumerate() {
        ensure!(seen < MAX_SESSIONS, "Windows session inventory too large");
        ensure!(row.id != console, "主桌面会话不能作为独立副会话");
        ensure!(ids.insert(row.id), "duplicate Windows session ID");
        // Only Active and Disconnected are admitted. This rejects system,
        // listener and all transition states before they can become a target.
        if matches!(row.state, RawState::Active | RawState::Disconnected) {
            sessions.push(Session::new(row)?);
        } else {
            ensure!(
                matches!(
                    row.state,
                    RawState::Listen | RawState::Transition | RawState::System
                ),
                "unknown Windows session state"
            );
        }
    }
    sessions.sort_by_key(|session| session.windows_id);
    Ok(sessions)
}

#[cfg(any(windows, test))]
fn listed_candidate(id: u32, state: RawState, console: u32, child: Option<u32>) -> bool {
    id != 0
        && id != u32::MAX
        && id != console
        && child != Some(id)
        && matches!(state, RawState::Active | RawState::Disconnected)
}

fn selected<'a>(key: &SessionKey, live: &'a [Session]) -> Result<&'a Session> {
    ensure!(key.backend == BackendKind::Multi, "不是多会话后端");
    let mut matches = live.iter().filter(|session| session.key() == key);
    let session = matches.next().context("multi-session unavailable")?;
    ensure!(
        matches.next().is_none(),
        "ambiguous multi-session inventory"
    );
    Ok(session)
}

fn same_slot(a: &Session, b: &Session) -> bool {
    a.windows_id == b.windows_id
        && a.key.backend == b.key.backend
        && a.key.session_id == b.key.session_id
}

/// Revalidate the exact session slot and login generation against a fresh inventory.
pub(crate) fn recheck(expected: &Session, live: &[Session]) -> Result<Session> {
    let mut matches = live.iter().filter(|session| same_slot(expected, session));
    let current = matches
        .next()
        .context("multi-session disappeared before refresh")?;
    ensure!(
        matches.next().is_none(),
        "ambiguous multi-session slot during refresh"
    );
    ensure!(
        expected.same_generation(current),
        "multi-session login generation changed"
    );
    Ok(current.clone())
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ConnectDisposition {
    /// The session is already active. Reuse still requires the caller's
    /// explicit confirmation and a fresh inventory check.
    ReuseActive,
    /// The session is disconnected. A visible Windows client must connect it;
    /// this module will not call WTSConnectSession or emulate a login.
    ManualClientRequired,
}

#[derive(Debug)]
pub(crate) struct ConnectionPlan {
    pub(crate) runtime: Runtime,
    pub(crate) disposition: ConnectDisposition,
}

/// Build a conservative plan after the user has confirmed this exact row.
/// This does not connect, log on, or grant input. `Runtime` is status-only.
pub(crate) fn connect(
    key: &SessionKey,
    live: &[Session],
    user_confirmed: bool,
) -> Result<ConnectionPlan> {
    ensure!(user_confirmed, "需要用户明确确认目标多会话");
    let session = selected(key, live)?;
    let disposition = match session.state {
        State::Active => ConnectDisposition::ReuseActive,
        State::Disconnected => ConnectDisposition::ManualClientRequired,
    };
    Ok(ConnectionPlan {
        runtime: Runtime::new(session.key.clone(), false, [])?,
        disposition,
    })
}

#[cfg(windows)]
fn query(id: u32) -> Result<RawSession> {
    use std::{mem::size_of, ptr::null_mut};
    use windows_sys::Win32::System::RemoteDesktop::*;

    let mut raw = null_mut();
    let mut bytes = 0;
    ensure!(
        unsafe {
            WTSQuerySessionInformationW(null_mut(), id, WTSSessionInfo, &mut raw, &mut bytes)
        } != 0
            && !raw.is_null(),
        "无法查询 Windows 会话信息"
    );
    let result: Result<RawSession> = (|| unsafe {
        let info = (bytes as usize == size_of::<WTSINFOW>())
            .then(|| raw.cast::<WTSINFOW>().read_unaligned())
            .context("Windows session information is incomplete")?;
        let state = if info.State == WTSActive {
            RawState::Active
        } else if info.State == WTSDisconnected {
            RawState::Disconnected
        } else if info.State == WTSListen {
            RawState::Listen
        } else {
            // System, reset, initialization and unknown transitional states
            // are all refused by the pure inventory policy below.
            RawState::Transition
        };
        ensure!(info.SessionId == id);
        Ok(RawSession {
            id,
            state,
            logon: info.LogonTime,
            connect: info.ConnectTime,
            disconnect: info.DisconnectTime,
        })
    })();
    unsafe { WTSFreeMemory(raw.cast()) };
    result
}

#[cfg(windows)]
fn child_session() -> Result<Option<u32>> {
    use std::io;
    use windows_sys::Win32::System::RemoteDesktop::WTSGetChildSessionId;

    let mut id = u32::MAX;
    let result = if unsafe { WTSGetChildSessionId(&mut id) } != 0 {
        Ok(id)
    } else {
        Err(io::Error::last_os_error())
    };
    crate::native_session::child_id(result)
}

/// Enumerate real Windows sessions without exposing account or station names.
#[cfg(windows)]
pub(crate) fn list() -> Result<Vec<Session>> {
    use std::ptr::null_mut;
    use windows_sys::Win32::System::RemoteDesktop::*;

    let console = unsafe { WTSGetActiveConsoleSessionId() };
    ensure!(
        console != 0 && console != u32::MAX,
        "无法确认 Windows 主桌面会话"
    );
    let child = child_session()?;
    let mut raw = null_mut();
    let mut count = 0;
    ensure!(
        unsafe { WTSEnumerateSessionsW(null_mut(), 0, 1, &mut raw, &mut count) } != 0
            && !raw.is_null(),
        "无法枚举 Windows 多会话"
    );
    if count > MAX_SESSIONS as u32 {
        unsafe { WTSFreeMemory(raw.cast()) };
        anyhow::bail!("Windows session inventory too large");
    }
    let result: Result<Vec<RawSession>> = (|| unsafe {
        let rows = std::slice::from_raw_parts(raw, count as usize);
        let mut queried = Vec::new();
        for row in rows {
            let listed = if row.SessionId == 0 {
                RawState::System
            } else if row.State == WTSActive {
                RawState::Active
            } else if row.State == WTSDisconnected {
                RawState::Disconnected
            } else if row.State == WTSListen {
                RawState::Listen
            } else {
                RawState::Transition
            };
            if !listed_candidate(row.SessionId, listed, console, child) {
                continue;
            }
            let details = query(row.SessionId)?;
            ensure!(details.state == listed, "Windows 会话状态已变化");
            queried.push(details);
        }
        Ok(queried)
    })();
    unsafe { WTSFreeMemory(raw.cast()) };
    let queried = result?;
    ensure!(
        unsafe { WTSGetActiveConsoleSessionId() } == console,
        "Windows 主桌面会话已变化"
    );
    ensure!(child_session()? == child, "Windows 原生 child 会话已变化");
    inventory(console, queried)
}

#[cfg(not(windows))]
pub(crate) fn list() -> Result<Vec<Session>> {
    anyhow::bail!("multi-session discovery requires Windows")
}

#[cfg(windows)]
struct ServiceHandle(SC_HANDLE);

#[cfg(windows)]
impl Drop for ServiceHandle {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseServiceHandle(self.0);
        }
    }
}

#[cfg(windows)]
fn active_console() -> Result<()> {
    let mut current = 0;
    unsafe { ProcessIdToSessionId(std::process::id(), &mut current) }?;
    let console = unsafe { WTSGetActiveConsoleSessionId() };
    ensure!(
        current != 0 && current != u32::MAX && current == console,
        "请从本机活动控制台打开 Windows 客户端，不能从服务或其他会话启动"
    );
    Ok(())
}

#[cfg(windows)]
fn term_service_running() -> Result<()> {
    use std::ptr::null;
    let manager = unsafe { OpenSCManagerW(null(), null(), SC_MANAGER_CONNECT) };
    ensure!(!manager.is_null(), "无法打开 Windows 服务管理器");
    let manager = ServiceHandle(manager);
    let service = unsafe { OpenServiceW(manager.0, w!("TermService").0, SERVICE_QUERY_STATUS) };
    ensure!(!service.is_null(), "无法查询远程桌面服务");
    let service = ServiceHandle(service);
    let mut status = SERVICE_STATUS_PROCESS::default();
    let mut needed = 0;
    ensure!(
        unsafe {
            QueryServiceStatusEx(
                service.0,
                SC_STATUS_PROCESS_INFO,
                (&mut status as *mut SERVICE_STATUS_PROCESS).cast(),
                size_of::<SERVICE_STATUS_PROCESS>() as u32,
                &mut needed,
            )
        } != 0,
        "无法核对远程桌面服务状态"
    );
    ensure!(
        status.dwCurrentState == SERVICE_RUNNING && status.dwProcessId != 0,
        "Windows 远程桌面服务未运行，已安全停止"
    );
    Ok(())
}

#[cfg(windows)]
fn system_mstsc() -> Result<PathBuf> {
    let mut buffer = [0u16; 32768];
    let len = unsafe { GetSystemDirectoryW(Some(&mut buffer)) } as usize;
    ensure!(len > 0 && len < buffer.len(), "无法确认 Windows 系统目录");
    let directory = String::from_utf16(&buffer[..len]).context("Windows 系统目录无效")?;
    let path = PathBuf::from(directory).join("mstsc.exe");
    ensure!(
        path.is_absolute() && path.is_file(),
        "系统目录中没有可用的 mstsc.exe"
    );
    Ok(path)
}

#[cfg(any(windows, test))]
fn mstsc_arguments() -> [&'static str; 3] {
    ["/v:127.0.0.1", "/prompt", "/public"]
}

// OSVERSIONINFOEXW: require an application server, not a workstation, DC,
// single-user terminal service or just the unrelated child-session flag.
#[cfg(any(windows, test))]
fn concurrent_host(product: u8, suites: u16, child: Option<u32>) -> bool {
    const VER_NT_SERVER: u8 = 3;
    const VER_SUITE_TERMINAL: u16 = 0x10;
    const VER_SUITE_SINGLEUSERTS: u16 = 0x100;
    product == VER_NT_SERVER
        && suites & (VER_SUITE_TERMINAL | VER_SUITE_SINGLEUSERTS) == VER_SUITE_TERMINAL
        && child.is_none()
}

#[cfg(windows)]
fn client_path() -> Result<PathBuf> {
    active_console()?;
    let mut os = OSVERSIONINFOEXW {
        dwOSVersionInfoSize: size_of::<OSVERSIONINFOEXW>() as u32,
        ..Default::default()
    };
    // The API reads the leading size to select the extended structure.
    unsafe { GetVersionExW((&mut os as *mut OSVERSIONINFOEXW).cast()) }
        .context("无法核对系统类型")?;
    ensure!(
        concurrent_host(os.wProductType, os.wSuiteMask, child_session()?),
        "未确认本机支持多用户远程桌面，或桌面分身仍在使用"
    );
    term_service_running()?;
    system_mstsc()
}

#[cfg(windows)]
pub(crate) fn client_ready() -> Result<()> {
    client_path().map(drop)
}

/// UI confirmation is for a visible local client, never a specific login.
#[cfg(windows)]
pub(crate) fn open_client() -> Result<std::process::Child> {
    let path = client_path()?;
    active_console()?;
    let directory = path.parent().context("mstsc.exe 缺少系统目录")?;
    Command::new(&path)
        .current_dir(directory)
        .args(mstsc_arguments())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .with_context(|| format!("无法启动系统 Windows 客户端: {}", path.display()))
}

/// Explicit inspection, not a login. Re-read the inventory before reporting
/// whether this exact generation still needs a visible Windows client.
pub(crate) fn connection_plan(key: &SessionKey, confirmed: bool) -> Result<Value> {
    ensure!(
        confirmed && key.backend == BackendKind::Multi,
        "请确认多会话目标"
    );
    let first = list()?;
    let expected = selected(key, &first)?;
    let current = list()?;
    let verified = recheck(expected, &current)?;
    ensure!(verified.state == expected.state, "会话状态已变化，请刷新");
    let plan = connect(key, &current, confirmed)?;
    route(std::slice::from_ref(&plan.runtime), key, Operation::Status)?;
    Ok(
        json!({"runtime": plan.runtime, "disposition": plan.disposition,
              "connected": false, "input_authorized": false}),
    )
}

pub(crate) fn status() -> Result<Value> {
    let sessions = list()?;
    Ok(json!({
        "backend": "multi",
        "state": if sessions.is_empty() { "none" } else { "discovered" },
        "connected": false,
        "input_authorized": false,
        "capabilities": {
            "status": true,
            "window_list": false,
            "d3d11": false,
            "window_input": false,
            "move_relative": false,
            "scripts": false
        },
        "supported_states": [State::Active, State::Disconnected],
        "sessions": sessions
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(id: u32, state: RawState, logon: i64, connect: i64) -> RawSession {
        RawSession {
            id,
            state,
            logon,
            connect,
            disconnect: 0,
        }
    }

    #[test]
    fn discovery_rejects_console_reserved_and_transition_states() -> Result<()> {
        assert!(inventory(1, [row(1, RawState::Active, 10, 11)]).is_err());
        assert!(inventory(1, [row(0, RawState::Active, 10, 11)]).is_err());
        assert!(inventory(1, [row(u32::MAX, RawState::Active, 10, 11)]).is_err());
        for state in [RawState::Listen, RawState::Transition, RawState::System] {
            assert!(inventory(1, [row(2, state, 10, 11)])?.is_empty());
            assert!(inventory(1, [row(2, state, 0, 11)])?.is_empty());
        }
        Ok(())
    }

    #[test]
    fn mixed_list_keeps_valid_sessions_and_filters_non_targets_before_query() -> Result<()> {
        let rows = [
            row(0, RawState::System, 0, 0),
            row(1, RawState::Active, 10, 11),
            row(2, RawState::Active, 10, 11),
            RawSession {
                disconnect: 12,
                ..row(4, RawState::Disconnected, 10, 11)
            },
            row(5, RawState::Listen, 0, 0),
            row(6, RawState::Transition, 0, 0),
        ];
        let filtered = rows
            .into_iter()
            .filter(|row| listed_candidate(row.id, row.state, 1, Some(2)))
            .collect::<Vec<_>>();
        let sessions = inventory(1, filtered)?;
        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions[0].windows_id, 4);
        Ok(())
    }

    #[test]
    fn missing_or_inconsistent_generation_evidence_is_rejected() {
        assert!(inventory(1, [row(2, RawState::Active, 0, 0)]).is_err());
        assert!(inventory(1, [row(2, RawState::Active, 10, 0)]).is_err());
        assert!(
            inventory(
                1,
                [RawSession {
                    disconnect: 11,
                    ..row(2, RawState::Active, 10, 10)
                }]
            )
            .is_err()
        );
        assert!(
            inventory(
                1,
                [RawSession {
                    disconnect: 10,
                    ..row(2, RawState::Disconnected, 10, 11)
                }]
            )
            .is_err()
        );
    }

    #[test]
    fn same_slot_with_new_logon_generation_is_not_reused() -> Result<()> {
        let old = inventory(
            1,
            [RawSession {
                disconnect: 12,
                ..row(2, RawState::Disconnected, 10, 11)
            }],
        )?;
        let reconnected = inventory(
            1,
            [RawSession {
                disconnect: 12,
                ..row(2, RawState::Active, 10, 21)
            }],
        )?;
        assert_eq!(old[0].key, reconnected[0].key);
        assert_eq!(recheck(&old[0], &reconnected)?.state, State::Active);

        let new_logon = inventory(1, [row(2, RawState::Active, 20, 21)])?;
        assert_ne!(old[0].key, new_logon[0].key);
        assert!(recheck(&old[0], &new_logon).is_err());
        Ok(())
    }

    #[test]
    fn refresh_distinguishes_state_change_disappearance_and_new_generation() -> Result<()> {
        let old = inventory(
            1,
            [RawSession {
                disconnect: 12,
                ..row(2, RawState::Disconnected, 10, 11)
            }],
        )?;
        let active = inventory(1, [row(2, RawState::Active, 10, 21)])?;
        assert_eq!(recheck(&old[0], &active)?.state, State::Active);

        let disappeared = inventory(1, [])?;
        let error = recheck(&old[0], &disappeared).expect_err("missing session must stop");
        assert!(error.to_string().contains("disappeared"));

        let replacement = inventory(1, [row(2, RawState::Active, 20, 21)])?;
        let error = recheck(&old[0], &replacement).expect_err("new logon must not be reused");
        assert!(error.to_string().contains("generation"));
        Ok(())
    }

    #[test]
    fn only_multi_user_terminal_servers_without_an_existing_child_can_prompt() {
        assert!(concurrent_host(3, 0x10, None));
        for (product, suites, child) in [
            (1, 0x10, None),
            (2, 0x10, None),
            (3, 0, None),
            (3, 0x110, None),
            (3, 0x10, Some(2)),
            (0, 0xffff, None),
        ] {
            assert!(!concurrent_host(product, suites, child));
        }
    }

    #[test]
    fn client_arguments_are_fixed_to_loopback_prompt_and_public_mode() {
        assert_eq!(mstsc_arguments(), ["/v:127.0.0.1", "/prompt", "/public"]);
    }

    #[test]
    fn duplicate_ids_and_same_names_are_not_ambiguous_by_display_data() -> Result<()> {
        assert!(
            inventory(
                1,
                [
                    row(2, RawState::Active, 10, 11),
                    row(2, RawState::Active, 10, 11)
                ]
            )
            .is_err()
        );
        let sessions = inventory(
            1,
            [
                row(2, RawState::Active, 10, 11),
                row(3, RawState::Active, 10, 11),
            ],
        )?;
        assert_ne!(sessions[0].key, sessions[1].key);
        Ok(())
    }

    #[test]
    fn connect_requires_confirmation_and_never_claims_input() -> Result<()> {
        let active = inventory(1, [row(2, RawState::Active, 10, 11)])?;
        assert!(connect(&active[0].key, &active, false).is_err());
        let plan = connect(&active[0].key, &active, true)?;
        assert_eq!(plan.disposition, ConnectDisposition::ReuseActive);
        let runtime = serde_json::to_value(&plan.runtime)?;
        assert_eq!(runtime["session"], serde_json::to_value(&active[0].key)?);
        assert_eq!(runtime["available"], serde_json::json!(["status"]));

        let disconnected = inventory(
            1,
            [RawSession {
                disconnect: 12,
                ..row(2, RawState::Disconnected, 10, 11)
            }],
        )?;
        let plan = connect(&disconnected[0].key, &disconnected, true)?;
        assert_eq!(plan.disposition, ConnectDisposition::ManualClientRequired);
        let runtime = serde_json::to_value(&plan.runtime)?;
        assert_eq!(runtime["available"], serde_json::json!(["status"]));
        Ok(())
    }

    #[test]
    fn generation_is_opaque_and_does_not_contain_user_data() -> Result<()> {
        let sessions = inventory(1, [row(2, RawState::Active, 10, 11)])?;
        let key = &sessions[0].key;
        let Id::Token(id) = &key.session_id else {
            panic!()
        };
        let Id::Token(generation) = &key.session_generation else {
            panic!()
        };
        assert_eq!(id, "multi-2");
        assert_eq!(generation.len(), 64);
        assert!(generation.bytes().all(|byte| byte.is_ascii_hexdigit()));
        Ok(())
    }
}
