//! Release handoff: only confirmed idle or confirmed absence permits a switch.
use anyhow::{Result, bail};

pub(crate) enum Queue<T> {
    Idle,
    Absent,
    Busy(T),
    Unknown,
}

pub(crate) trait UpdateCheck {
    type Running;
    fn local_idle(&self, manual: bool) -> Result<()>;
    fn queue(&self) -> Result<Queue<Self::Running>>;
    fn busy_error(&self, running: Self::Running) -> anyhow::Error;
}

/// The bool tells the worker whether the controller was present, not whether it can skip rechecking.
pub(crate) fn check(source: &impl UpdateCheck, manual: bool) -> Result<bool> {
    if !manual {
        source.local_idle(false)?;
    }
    let present = match source.queue()? {
        Queue::Idle => true,
        Queue::Absent => false,
        Queue::Busy(running) if manual => return Err(source.busy_error(running)),
        Queue::Busy(_) | Queue::Unknown => bail!("队列正在运行或状态不明"),
    };
    if manual {
        source.local_idle(true)?;
    }
    Ok(present)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    struct Probe {
        state: Cell<Option<Queue<()>>>,
        blocked: bool,
    }
    impl UpdateCheck for Probe {
        type Running = ();
        fn local_idle(&self, _: bool) -> Result<()> {
            anyhow::ensure!(!self.blocked, "local busy");
            Ok(())
        }
        fn queue(&self) -> Result<Queue<()>> {
            Ok(self.state.take().expect("queried twice"))
        }
        fn busy_error(&self, _: ()) -> anyhow::Error {
            anyhow::anyhow!("offer stop")
        }
    }
    #[test]
    fn manual_update_never_skips_idle_or_turns_unknown_into_absence() -> Result<()> {
        let probe = |state, blocked| Probe {
            state: Cell::new(Some(state)),
            blocked,
        };
        for manual in [false, true] {
            assert!(check(&probe(Queue::Unknown, false), manual).is_err());
            assert!(check(&probe(Queue::Idle, false), manual)?);
            assert!(!check(&probe(Queue::Absent, false), manual)?);
            let blocked = probe(Queue::Idle, true);
            assert!(check(&blocked, manual).is_err());
            assert_eq!(blocked.state.take().is_none(), manual);
            let error = check(&probe(Queue::Busy(()), false), manual).unwrap_err();
            assert_eq!(error.to_string() == "offer stop", manual);
        }
        Ok(())
    }
}
