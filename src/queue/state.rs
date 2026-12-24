//! Decisions over queue evidence, independent of the controller's wire format.
#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum QueueState {
    Running,
    Idle,
    Abnormal,
    Unknown,
}

impl QueueState {
    pub(super) fn classify(running: Option<bool>, abnormal: Option<bool>) -> Self {
        match (running, abnormal) {
            (_, Some(true)) => Self::Abnormal,
            (Some(true), Some(false)) => Self::Running,
            (Some(false), Some(false)) => Self::Idle,
            _ => Self::Unknown,
        }
    }

    pub(crate) fn can_start(self, control: bool) -> bool {
        control && self == Self::Idle
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Access {
    Observe,
    WatchIdle,
    // Patrol checks its own task-list evidence before and after this preflight.
    PatrolPreflight,
    Input { allow_parallel: bool },
}

impl Access {
    pub(crate) fn permits(
        self,
        control: bool,
        global: QueueState,
        local: Option<QueueState>,
        other_owner: bool,
    ) -> bool {
        use QueueState::{Idle, Running};
        if self == Self::Observe {
            return true;
        }
        if matches!(self, Self::Input { .. } | Self::PatrolPreflight) && !control {
            return false;
        }
        match global {
            Idle => local == Some(Idle) || (local.is_none() && !other_owner),
            Running if self == Self::PatrolPreflight => {
                other_owner && local.is_none_or(|s| s == Idle)
            }
            Running => {
                matches!(
                    self,
                    Self::Input {
                        allow_parallel: true
                    }
                ) && other_owner
                    && local == Some(Idle)
            }
            _ => false,
        }
    }
}

#[cfg(test)]
#[test]
fn patrol_preflight_is_not_window_input_authority() {
    use QueueState::*;
    assert!(Access::PatrolPreflight.permits(true, Running, None, true));
    assert!(!Access::PatrolPreflight.permits(true, Running, None, false));
    assert!(!Access::PatrolPreflight.permits(true, Running, Some(Running), true));
    assert!(!Access::PatrolPreflight.permits(false, Idle, None, false));
    assert!(
        !Access::Input {
            allow_parallel: true
        }
        .permits(true, Running, None, true)
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use QueueState::*;

    #[test]
    fn parallel_input_requires_foreign_owner_and_local_idle() {
        let parallel = Access::Input {
            allow_parallel: true,
        };
        let strict = Access::Input {
            allow_parallel: false,
        };
        for access in [strict, parallel] {
            assert!(access.permits(true, Idle, None, false));
            assert!(!access.permits(false, Idle, Some(Idle), false));
            assert!(!access.permits(true, Running, Some(Idle), false));
            assert!(!access.permits(true, Idle, None, true));
            assert!(!access.permits(true, Running, None, true));
            for state in [Running, Unknown, Abnormal] {
                assert!(!access.permits(true, Idle, Some(state), false));
                assert!(!access.permits(true, Running, Some(state), true));
            }
            for state in [Unknown, Abnormal] {
                assert!(!access.permits(true, state, Some(Idle), true));
            }
        }
        assert!(parallel.permits(true, Running, Some(Idle), true));
        assert!(!strict.permits(true, Running, Some(Idle), true));
        assert!(Access::Observe.permits(false, Unknown, None, false));
        assert!(!Access::WatchIdle.permits(false, Unknown, None, false));
        assert!(Access::WatchIdle.permits(false, Idle, None, false));
    }
}
