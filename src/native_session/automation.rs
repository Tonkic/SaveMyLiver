//! Explicit automation only. Neither a viewer nor the one-way inventory service
//! creates a grant. Each new listener also gets its own random protocol generation.
use crate::{
    backend::Operation,
    session_agent::{Consent, Failure, Request, Target, TargetInfo},
};
use anyhow::{Result, ensure};
use std::time::{Duration, Instant};

#[cfg(windows)]
mod endpoint;
mod grant;
#[cfg(windows)]
mod launch;
pub(crate) use grant::AutomationGrant;
#[cfg(windows)]
mod notice;
#[cfg(windows)]
mod targets;
#[cfg(windows)]
pub(crate) use endpoint::{agent_request, discover_runtime, offer_automation, offer_on_connection};
#[cfg(test)]
mod tests;

const LIFETIME: Duration = Duration::from_secs(30 * 60);

fn stopped(root: &std::path::Path) -> Result<bool> {
    // Even a dangling STOP link blocks dispatch. Only definite absence is safe.
    match std::fs::symlink_metadata(root.join("STOP")) {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(_) => anyhow::bail!("无法核对停止标记"),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Right {
    Scripts,
    Frames,
    Input,
    Messages,
}

fn choose(mut ask: impl FnMut(Right) -> Result<bool>) -> Result<Option<Consent>> {
    let scripts = ask(Right::Scripts)?;
    let frames = ask(Right::Frames)?;
    let input = frames && ask(Right::Input)?;
    let messages = frames && ask(Right::Messages)?;
    Ok((scripts || frames).then_some(Consent {
        scripts,
        frames,
        input,
        messages,
    }))
}

// Do not serialize the station or WTS timestamps. An active session ID alone
// cannot distinguish a reconnect between two checks of the same child.
#[derive(PartialEq, Eq)]
struct Identity {
    child: u32,
    console: u32,
    station: String,
    logon: i64,
    connected: i64,
    disconnected: i64,
}

impl Identity {
    fn validate(&self) -> Result<()> {
        ensure!(
            self.child != self.console
                && [self.child, self.console]
                    .iter()
                    .all(|id| (1..u32::MAX).contains(id))
                && super::inventory::station(&self.station)
                && self.logon > 0
                && self.connected > 0
                && (0..self.connected).contains(&self.disconnected),
            "无法确认原生分身的连接身份"
        );
        Ok(())
    }

    fn recheck(&self, current: &Self, now: Instant, expires: Instant, stopped: bool) -> Result<()> {
        ensure!(self == current, "原生分身已变化，请重新授权");
        ensure!(!stopped, "已暂停分身自动化");
        ensure!(now < expires, "分身授权已到期");
        Ok(())
    }
}

fn probe_list(ops: &mut Vec<Operation>, frames: bool, available: impl FnOnce() -> bool) {
    ops.retain(|op| *op != Operation::WindowList);
    if frames && available() {
        ops.push(Operation::WindowList);
    }
}

fn target_for<'a>(rows: &'a [TargetInfo], request: &Request) -> Result<&'a str, Failure> {
    let (target, control) = match request {
        Request::Frame { target } => (target, false),
        Request::ControlFrame { target } | Request::Input { target, .. } => (target, true),
        _ => return Err(Failure::Invalid),
    };
    if !matches_target(rows, target, control) {
        return Err(Failure::Stale);
    }
    rows.iter()
        .find(|row| row.target == *target)
        .map(|row| row.process_exe.as_str())
        .ok_or(Failure::Stale)
}

fn matches_target(rows: &[TargetInfo], target: &Target, input: bool) -> bool {
    let mut found = rows.iter().filter(|row| row.target.hwnd == target.hwnd);
    let Some(row) = found.next() else {
        return false;
    };
    found.next().is_none()
        && row.target == *target
        && (!input
            || (row.foreground
                && rows
                    .iter()
                    .filter(|other| other.process_exe.eq_ignore_ascii_case(&row.process_exe))
                    .count()
                    == 1))
}
