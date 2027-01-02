//! Authenticated automation only. Never extend the one-way inventory service.
use super::{AutomationGrant, probe_list, target_for};
use crate::{
    backend::{Id, Operation, SessionKey},
    native_session::{agent, inventory::MAX_WINDOWS, pipe},
    session_agent::{Call, Failure, Handler, Reply, Request, Target, TargetInfo},
};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, RECT},
    UI::WindowsAndMessaging::*,
};

// Collect only handles inside EnumWindows. Resolve names from these local
// handles, never a PID supplied by a client. Do not infer uniqueness from
// a truncated list or silently skip an inaccessible visible candidate.
unsafe extern "system" fn visit(hwnd: HWND, data: LPARAM) -> i32 {
    unsafe {
        if IsWindowVisible(hwnd) != 0 && IsIconic(hwnd) == 0 {
            let handles = &mut *(data as *mut Vec<HWND>);
            if handles.len() == handles.capacity() {
                return 0;
            }
            handles.push(hwnd);
        }
    }
    1
}

fn enumerate(pin: &SessionKey) -> Result<Vec<TargetInfo>, Failure> {
    let child = pipe::session(std::process::id()).map_err(|_| Failure::Unavailable)?;
    if pin.session_id != Id::Number(u64::from(child)) {
        return Err(Failure::Stale);
    }
    let mut handles: Vec<HWND> = Vec::with_capacity(1024);
    if unsafe { EnumWindows(Some(visit), std::ptr::from_mut(&mut handles) as LPARAM) } == 0 {
        return Err(Failure::Unavailable);
    }
    let mut rows = Vec::new();
    for hwnd in handles {
        let mut pid = 0;
        let mut area = RECT::default();
        let thread = unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
        if thread == 0 || pid == 0 || unsafe { GetClientRect(hwnd, &mut area) } == 0 {
            return Err(Failure::Unavailable);
        }
        if pid == std::process::id()
            || area.right <= 0
            || area.bottom <= 0
            || unsafe { hwnd == GetDesktopWindow() || hwnd == GetShellWindow() }
        {
            continue;
        }
        let row = agent::window(hwnd, child).ok_or(Failure::Unavailable)?;
        if rows.len() >= MAX_WINDOWS || !row.size.iter().all(|n| (1..=65535).contains(n)) {
            return Err(Failure::Unavailable);
        }
        if row.pid != pid
            || row.size != [area.right as u32, area.bottom as u32]
            || unsafe { GetWindowThreadProcessId(hwnd, &mut pid) } != thread
            || pid != row.pid
        {
            return Err(Failure::Stale);
        }
        rows.push(TargetInfo {
            process_exe: row.process_exe,
            target: Target {
                pid,
                hwnd: hwnd as usize as u64,
                size: row.size,
            },
            foreground: row.foreground,
        });
    }
    Ok(rows)
}

impl AutomationGrant {
    fn automation_targets(&self, call: &Call<'_>) -> Result<Vec<TargetInfo>, Failure> {
        call.recheck().map_err(|_| Failure::Stale)?;
        self.check(call.session, Operation::WindowList)
            .map_err(|_| Failure::Denied)?;
        let rows = enumerate(call.session)?;
        call.recheck().map_err(|_| Failure::Stale)?;
        Ok(rows)
    }

    /// Resolve a basename for this checked request only, not an approval to
    /// bind by name. The capture owner pins and rechecks the original process,
    /// thread, window class and WGC item, including across handle recycling.
    pub(crate) fn target_exe(&self, call: &Call<'_>, request: &Request) -> Result<String, Failure> {
        let op = match request {
            Request::Frame { .. } => Operation::D3d11,
            Request::ControlFrame { .. } | Request::Input { .. } => request.operation(),
            _ => return Err(Failure::Invalid),
        };
        self.check(call.session, op).map_err(|_| Failure::Denied)?;
        let rows = self.automation_targets(call)?;
        let exe = target_for(&rows, request)?;
        // The foreground can change while resolving the rest of the list.
        if let Request::ControlFrame { target } | Request::Input { target, .. } = request
            && unsafe { GetForegroundWindow() } as usize as u64 != target.hwnd
        {
            return Err(Failure::Stale);
        }
        Ok(exe.to_owned())
    }
}

pub(super) struct Checked<H> {
    inner: H,
    grant: AutomationGrant,
}

impl<H> Checked<H> {
    pub(super) fn new(inner: H, grant: AutomationGrant) -> Self {
        Self { inner, grant }
    }
}

impl<H: Handler> Handler for Checked<H> {
    fn probe(&mut self, session: &SessionKey) -> Vec<Operation> {
        if self.grant.bind(session).is_err() {
            return Vec::new();
        }
        let mut ops = self.inner.probe(session);
        // Never trust an inner handler's claim to own target enumeration.
        let frames = self.grant.check(session, Operation::WindowList).is_ok();
        probe_list(&mut ops, frames, || enumerate(session).is_ok());
        if self.grant.live().is_err() {
            return Vec::new();
        }
        ops
    }

    fn idle(&mut self, session: &SessionKey) -> anyhow::Result<()> {
        self.grant.live()?;
        self.inner.idle(session)
    }

    fn handle(&mut self, call: &Call<'_>, request: Request) -> Result<Reply, Failure> {
        match &request {
            Request::TargetList => return self.grant.automation_targets(call).map(Reply::Targets),
            Request::Frame { .. } | Request::ControlFrame { .. } | Request::Input { .. } => {
                self.grant.target_exe(call, &request)?;
            }
            _ => (),
        }
        // Do not turn a read into a control-frame request. A3 also checks the
        // reply variant and locks on an unexpected permit or uncertain effect.
        self.inner.handle(call, request)
    }

    fn shutdown(&mut self, session: &SessionKey) -> anyhow::Result<()> {
        self.grant.fence();
        self.inner.shutdown(session)
    }
}
