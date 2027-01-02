//! One submitted list belongs to one agent generation. Acknowledged process exit,
//! independent release and permission for the next task are separate decisions.
use crate::{
    backend::SessionKey,
    script_engine::{Report, State},
    session_agent::{BatchState, BatchStatus, Task},
};
use anyhow::{Result, ensure};

pub(super) struct Batch {
    pin: SessionKey,
    items: Vec<Task>,
    cancelled: bool,
    pub status: BatchStatus,
}

impl Batch {
    pub fn begin(pin: &SessionKey, items: Vec<Task>, first: &Report) -> Result<Self> {
        ensure!(!items.is_empty() && items.len() <= 16);
        let batch = Self {
            pin: pin.clone(),
            cancelled: false,
            status: BatchStatus {
                batch_id: uuid::Uuid::new_v4().simple().to_string(),
                run_id: first.run_id.clone(),
                task_id: items[0].task_id.clone(),
                digest: items[0].digest.clone(),
                position: 1,
                total: items.len(),
                state: BatchState::Running,
                released: false,
            },
            items,
        };
        batch.verify(first)?;
        ensure!(first.state == State::Running);
        Ok(batch)
    }

    fn verify(&self, report: &Report) -> Result<()> {
        ensure!(
            !self.status.released
                && self.pin == report.session
                && self.status.run_id == report.run_id
                && self.status.task_id == report.task_id
                && self.status.digest == report.digest,
            "队列实例已变化"
        );
        Ok(())
    }

    pub fn cancel(&mut self) -> bool {
        if self.cancelled || self.status.released {
            return false;
        }
        self.cancelled = true;
        if self.status.state == BatchState::AwaitingRelease {
            self.status.state = BatchState::Stopping;
            return false;
        }
        self.status.state = BatchState::Stopping;
        true
    }

    /// Only the child calls this. No request can supply release or the next task.
    pub fn observe(
        &mut self,
        report: &Report,
        release: impl FnOnce() -> Result<bool>,
    ) -> Result<Option<&Task>> {
        self.verify(report)?;
        match report.state {
            State::Unknown => anyhow::bail!("任务回执不明"),
            State::Running => return Ok(None),
            State::Stopping => {
                self.cancel();
                return Ok(None);
            }
            State::Stopped => self.cancelled = true,
            State::Exited => (),
        }
        ensure!(report.exit_code.is_some(), "进程树退出未确认");
        self.status.state = if self.cancelled {
            BatchState::Stopping
        } else {
            BatchState::AwaitingRelease
        };
        if !release()? {
            return Ok(None);
        }
        self.status.released = true;
        self.status.state = if self.cancelled {
            BatchState::Stopped
        } else if report.exit_code != Some(0) {
            BatchState::Failed
        } else if self.status.position == self.status.total {
            BatchState::Ended
        } else {
            // Remain terminal if the next preflight refuses. Never retry a start.
            self.status.state = BatchState::Blocked;
            return Ok(self.items.get(self.status.position));
        };
        Ok(None)
    }

    pub fn started(&mut self, report: &Report) -> Result<()> {
        ensure!(
            self.status.state == BatchState::Blocked
                && report.state == State::Running
                && self.pin == report.session
                && report.run_id != self.status.run_id
                && self
                    .items
                    .get(self.status.position)
                    .is_some_and(
                        |item| item.task_id == report.task_id && item.digest == report.digest
                    )
        );
        self.status.position += 1;
        self.status.state = BatchState::Running;
        self.status.released = false;
        self.status.task_id.clone_from(&report.task_id);
        self.status.digest.clone_from(&report.digest);
        self.status.run_id.clone_from(&report.run_id);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::{BackendKind, Id};
    fn fixture() -> (Batch, Report) {
        let session = SessionKey {
            backend: BackendKind::Native,
            session_id: Id::Number(3),
            session_generation: Id::Token("a".repeat(32)),
        };
        let items: Vec<_> = ["one", "two"]
            .into_iter()
            .map(|id| Task {
                task_id: id.into(),
                digest: "b".repeat(64),
            })
            .collect();
        let mut report = Report {
            session: session.clone(),
            task_id: "one".into(),
            digest: items[0].digest.clone(),
            run_id: "c".repeat(32),
            state: State::Running,
            exit_code: None,
            events: vec![],
        };
        let b = Batch::begin(&session, items, &report).unwrap();
        report.state = State::Exited;
        report.exit_code = Some(0);
        (b, report)
    }
    #[test]
    fn release_once_before_next_and_no_restart_after_last() -> Result<()> {
        let (mut b, mut r) = fixture();
        assert!(b.observe(&r, || Ok(false))?.is_none());
        assert_eq!(b.status.state, BatchState::AwaitingRelease);
        assert_eq!(b.observe(&r, || Ok(true))?.unwrap().task_id, "two");
        assert_eq!(b.status.state, BatchState::Blocked);
        assert!(b.observe(&r, || panic!()).is_err());
        assert!(b.started(&r).is_err());
        r.task_id = "two".into();
        r.run_id = "d".repeat(32);
        r.state = State::Running;
        r.exit_code = None;
        b.started(&r)?;
        assert_eq!(b.status.position, 2);
        assert!(b.observe(&r, || panic!())?.is_none());
        r.state = State::Exited;
        r.exit_code = Some(0);
        assert!(b.observe(&r, || Ok(true))?.is_none());
        assert_eq!(b.status.state, BatchState::Ended);
        assert!(!b.cancel());
        Ok(())
    }
    #[test]
    fn stop_failure_and_lost_release_never_continue() -> Result<()> {
        for (state, code, cancel) in [
            (State::Stopped, 0, false),
            (State::Exited, 1, false),
            (State::Exited, 0, true),
        ] {
            let (mut b, mut r) = fixture();
            if cancel {
                assert!(b.cancel());
                assert!(!b.cancel());
            }
            r.state = state;
            r.exit_code = Some(code);
            assert!(b.observe(&r, || Ok(true))?.is_none());
            assert_eq!(
                b.status.state,
                if code == 1 {
                    BatchState::Failed
                } else {
                    BatchState::Stopped
                }
            );
        }
        let (mut b, r) = fixture();
        assert!(b.observe(&r, || anyhow::bail!("lost")).is_err());
        assert!(!b.status.released);
        assert!(!b.cancel());
        assert!(b.observe(&r, || Ok(true))?.is_none());
        assert_eq!(b.status.state, BatchState::Stopped);
        Ok(())
    }
    #[test]
    fn wrong_generation_run_or_task_cannot_consume_release() {
        for i in 0..5 {
            let (mut b, mut r) = fixture();
            match i {
                0 => r.run_id.clear(),
                1 => r.session.session_generation = Id::Number(2),
                2 => r.digest.clear(),
                3 => r.task_id.clear(),
                _ => r.state = State::Unknown,
            }
            assert!(b.observe(&r, || panic!()).is_err());
            assert!(!b.status.released);
        }
    }
}
