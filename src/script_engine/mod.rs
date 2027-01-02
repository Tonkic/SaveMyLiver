//! Built-in, single-session task runner. Compile with cfg(any(windows, test)).
//! Local review is separate from installation, IPC identity and control leases.
//! Registration via GUI or full-access configuration never approves execution.
//! The execution protocol accepts no path, command, environment, PID or release claim.
use crate::backend::{BackendKind, Id, SessionKey};
use anyhow::{Result, ensure};
use serde::Serialize;
use std::{
    fs::{self, File},
    path::PathBuf,
};

pub(crate) mod calendar;
mod catalog;
mod files;
#[cfg(windows)]
pub(crate) use catalog::{ProgramReview, Task};
pub(crate) use catalog::{Store, inspect};
#[cfg(windows)]
mod engine;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub(crate) use engine::Engine;
#[cfg(test)]
mod tests;

fn validate_child(
    pin: &SessionKey,
    current: u32,
    console: u32,
    station: &str,
    active: bool,
) -> Result<()> {
    let native = station.split_once('#').is_some_and(|(id, n)| {
        id.len() >= 16
            && id.bytes().all(|c| c.is_ascii_hexdigit())
            && !n.is_empty()
            && n.bytes().all(|c| c.is_ascii_digit())
    });
    ensure!(
        pin.backend == BackendKind::Native
            && pin.session_id == Id::Number(u64::from(current))
            && matches!(&pin.session_generation,Id::Token(g) if g.len()==32 && g.bytes().all(|c|c.is_ascii_hexdigit()))
            && current != console
            && [console, current]
                .iter()
                .all(|id| (1..u32::MAX).contains(id))
            && native
            && active,
        "当前进程不在核准的活动原生分身内"
    );
    Ok(())
}

fn check_owner(bound: &SessionKey, pin: &SessionKey, expected: &str, run_id: &str) -> Result<()> {
    ensure!(
        bound == pin && !expected.is_empty() && expected == run_id,
        "分身代次或运行实例不匹配"
    );
    Ok(())
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum State {
    Running,
    Stopping,
    Exited,
    Stopped,
    Unknown,
}

/// Local evidence only; even exit code zero does not prove release or rewards.
#[derive(Clone, Debug, Serialize)]
pub(crate) struct Report {
    pub session: SessionKey,
    pub task_id: String,
    pub digest: String,
    pub run_id: String,
    pub state: State,
    pub exit_code: Option<u32>,
    /// Only engine events. No stdout, stderr, config, paths or child messages.
    pub events: Vec<&'static str>,
}

struct Reservation {
    initial: Report,
    path: PathBuf,
    marker: Option<File>,
}

impl Store {
    /// A previous agent generation may have left an unresolved owner. Do not
    /// allow a new control lease just because this process has no live Job.
    #[cfg(windows)]
    pub(crate) fn pending(pin: &SessionKey) -> Result<bool> {
        let Id::Number(slot) = pin.session_id else {
            anyhow::bail!("不是原生分身")
        };
        let store = Self::open()?;
        let path = store.root.join(format!("native-{slot}.pending"));
        Ok(!files::absent(&path)?)
    }

    fn reserve(&self, pin: &SessionKey, id: &str, digest: &str) -> Result<Reservation> {
        let Id::Number(slot) = pin.session_id else {
            anyhow::bail!("不是原生分身")
        };
        // Slot, not generation: losing the agent must not authorize a replay.
        let path = self.root.join(format!("native-{slot}.pending"));
        let initial = Report {
            session: pin.clone(),
            task_id: id.into(),
            digest: digest.into(),
            run_id: uuid::Uuid::new_v4().simple().to_string(),
            state: State::Unknown,
            exit_code: None,
            events: Vec::new(),
        };
        let bytes = serde_json::to_vec(&initial)?;
        files::write_new(&path, &bytes)?;
        let (marker, found) = files::read(&path, 4096)?;
        ensure!(found == bytes, "启动标记未确认");
        Ok(Reservation {
            initial,
            path,
            marker: Some(marker),
        })
    }
}

impl Reservation {
    fn clear(&mut self) -> Result<()> {
        ensure!(
            self.marker.is_some()
                && files::read(&self.path, 4096)?.1 == serde_json::to_vec(&self.initial)?,
            "未决标记已变化"
        );
        drop(self.marker.take());
        fs::remove_file(&self.path)?;
        Ok(())
    }
}

trait Process {
    /// Exactly one resume and at most one termination request per instance.
    fn resume(&mut self) -> bool;
    fn stop(&mut self) -> bool;
    /// Some only after the entire job is empty, not just the primary process.
    fn exit(&self) -> Result<Option<u32>>;
}

struct Run<P> {
    process: P,
    reservation: Reservation,
    report: Report,
    stop_sent: bool,
}

impl<P: Process> Run<P> {
    fn begin(mut process: P, reservation: Reservation) -> Self {
        let mut report = reservation.initial.clone();
        if process.resume() {
            report.state = State::Running;
            report.events.push("resumed");
        } else {
            report.events.push("resume_unknown");
        }
        let mut run = Self {
            process,
            reservation,
            report,
            stop_sent: false,
        };
        if run.report.state == State::Unknown {
            run.request_stop();
        }
        run
    }

    fn request_stop(&mut self) {
        if self.stop_sent {
            return;
        }
        self.stop_sent = true;
        if self.process.stop() {
            if self.report.state != State::Unknown {
                self.report.state = State::Stopping;
            }
            self.report.events.push("stop_requested");
        } else {
            self.report.state = State::Unknown;
            self.report.events.push("stop_unknown");
        }
    }

    fn observe(&mut self, stop: bool) {
        if self.report.exit_code.is_some() {
            return;
        }
        match self.process.exit() {
            Ok(Some(code)) => {
                self.report.exit_code = Some(code);
                // Job emptiness is cleanup evidence, not a replacement for a
                // missing resume, query or stop receipt.
                if self.report.state != State::Unknown {
                    self.report.state = if self.stop_sent {
                        State::Stopped
                    } else {
                        State::Exited
                    };
                }
                self.report.events.push("job_empty");
            }
            Ok(None) if stop => self.request_stop(),
            Ok(None) => (),
            Err(_) => {
                if self.report.state != State::Unknown {
                    self.report.events.push("query_unknown");
                }
                self.report.state = State::Unknown;
                self.request_stop();
            }
        }
    }

    fn settle(&mut self, verify_release: impl FnOnce() -> Result<()>) -> Result<()> {
        ensure!(self.report.exit_code.is_some(), "尚未确认进程树退出");
        ensure!(self.report.state != State::Unknown, "运行回执未知");
        verify_release()?;
        self.reservation.clear()
    }
}
