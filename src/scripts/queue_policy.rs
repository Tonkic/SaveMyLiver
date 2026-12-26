//! Business decisions over confirmed observations. No transport, I/O or clock reads.
use super::QueueState;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Phase {
    Starting,
    Waiting,
    SeenRunning,
}

impl Phase {
    // An idle snapshot can precede a delayed start, even when STOP was requested.
    pub(super) fn confirms_idle(self, state: QueueState) -> bool {
        state == QueueState::Idle && self != Self::Starting
    }

    /// Only an observed running -> idle transition can trigger a completion check.
    pub(super) fn observe_queue(
        &mut self,
        state: QueueState,
        grace_expired: bool,
    ) -> Option<&'static str> {
        match state {
            QueueState::Unknown => Some("queue_unknown"),
            QueueState::Abnormal => Some("queue_abnormal"),
            QueueState::Running => {
                *self = Self::SeenRunning;
                None
            }
            QueueState::Idle => match self {
                Self::SeenRunning => Some("completed"),
                Self::Waiting => Some("idle"),
                Self::Starting if grace_expired => Some("start_unconfirmed"),
                Self::Starting => None,
            },
        }
    }
}

/// A wait follows one identified task. A start may advance through its own
/// ordered dispatch, but never adopt an unrelated or already passed task.
#[derive(Default)]
pub(super) struct TaskScope {
    remaining: Vec<String>,
    current: Option<String>,
}

impl TaskScope {
    pub(super) fn pinned(task: String) -> Self {
        Self {
            remaining: Vec::new(),
            current: Some(task),
        }
    }

    pub(super) fn dispatched(remaining: Vec<String>) -> Self {
        Self {
            remaining,
            current: None,
        }
    }

    pub(super) fn observe(&mut self, state: QueueState, id: Option<&str>) -> QueueState {
        if !matches!(state, QueueState::Running | QueueState::Idle) {
            return state;
        }
        let Some(id) = id else {
            // Older controllers may never report IDs. Once bound, losing the
            // ID during execution is not evidence that the same task is running.
            return if state == QueueState::Running && self.current.is_some() {
                QueueState::Unknown
            } else {
                state
            };
        };
        if self.current.as_deref() == Some(id) {
            return state;
        }
        if self.remaining.is_empty() {
            if self.current.is_some() {
                return QueueState::Unknown;
            }
        } else if let Some(index) = self.remaining.iter().position(|task| task == id) {
            self.remaining.drain(..index);
        } else {
            return QueueState::Unknown;
        }
        if state == QueueState::Running {
            self.current = Some(id.to_owned());
        }
        state
    }
}

pub(super) struct Lane {
    pub queue: QueueState,
    pub control: bool,
    pub idle_confirmed: bool,
    // Availability of a diagnostic flag is not proof that input was released.
    pub input_known: bool,
    pub other_owner: bool,
}

impl Lane {
    pub(super) fn can_dispatch(&self) -> bool {
        self.control
            && self.idle_confirmed
            && self.input_known
            && ((self.queue == QueueState::Idle && !self.other_owner)
                || (self.queue == QueueState::Running && self.other_owner))
    }

    pub(super) fn can_recover(&self, released: bool) -> bool {
        released && self.queue == QueueState::Idle && self.can_dispatch()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pinned_helper_never_adopts_an_unidentified_or_replacement_task() {
        let mut scope = TaskScope::pinned("helper".into());
        assert_eq!(
            scope.observe(QueueState::Running, None),
            QueueState::Unknown
        );
        assert_eq!(
            scope.observe(QueueState::Running, Some("other")),
            QueueState::Unknown
        );
        assert_eq!(
            scope.observe(QueueState::Running, Some("helper")),
            QueueState::Running
        );
        assert_eq!(scope.observe(QueueState::Idle, None), QueueState::Idle);
    }

    #[test]
    fn only_observed_running_then_idle_completes() {
        let mut phase = Phase::Starting;
        assert!(!phase.confirms_idle(QueueState::Idle));
        assert_eq!(phase.observe_queue(QueueState::Idle, false), None);
        assert_eq!(
            phase.observe_queue(QueueState::Idle, true),
            Some("start_unconfirmed")
        );
        let mut phase = Phase::Waiting;
        assert!(phase.confirms_idle(QueueState::Idle));
        assert_eq!(phase.observe_queue(QueueState::Idle, true), Some("idle"));
        assert_eq!(phase.observe_queue(QueueState::Running, true), None);
        assert!(!phase.confirms_idle(QueueState::Running));
        assert!(phase.confirms_idle(QueueState::Idle));
        assert_eq!(
            phase.observe_queue(QueueState::Idle, true),
            Some("completed")
        );
    }

    #[test]
    fn dispatch_allows_only_forward_progress_in_its_own_tasks() {
        use QueueState::{Idle, Running, Unknown};
        let mut tasks = TaskScope::dispatched(vec!["a".into(), "b".into()]);
        assert_eq!(tasks.observe(Running, Some("other")), Unknown);
        assert_eq!(tasks.observe(Running, Some("a")), Running);
        assert_eq!(tasks.observe(Running, None), Unknown);
        assert_eq!(tasks.observe(Running, Some("b")), Running);
        assert_eq!(tasks.observe(Running, Some("a")), Unknown);
        assert_eq!(tasks.observe(Idle, None), Idle);
    }

    #[test]
    fn parallel_dispatch_never_proves_release() {
        let mut lane = Lane {
            queue: QueueState::Running,
            control: true,
            idle_confirmed: true,
            input_known: true,
            other_owner: true,
        };
        assert!(lane.can_dispatch());
        assert!(!lane.can_recover(true));
        lane.other_owner = false;
        assert!(!lane.can_dispatch());
        for queue in [QueueState::Unknown, QueueState::Abnormal] {
            lane.queue = queue;
            assert!(!lane.can_dispatch());
            assert!(!lane.can_recover(true));
        }
        lane.queue = QueueState::Idle;
        assert!(!lane.can_recover(false));
        assert!(lane.can_recover(true));
        lane.other_owner = true;
        assert!(!lane.can_dispatch());
        assert!(!lane.can_recover(true));
        lane.other_owner = false;
        lane.control = false;
        assert!(!lane.can_dispatch());
    }
}
