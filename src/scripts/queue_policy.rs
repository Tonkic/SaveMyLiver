//! Business decisions over confirmed observations. No transport, I/O or clock reads.
#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum QueueState {
    Running,
    Idle,
    Abnormal,
    Unknown,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Phase {
    Starting,
    Waiting,
    SeenRunning,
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

    pub(super) fn can_start(self, control: bool) -> bool {
        control && self == Self::Idle
    }
}

impl Phase {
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
    fn only_observed_running_then_idle_completes() {
        let mut phase = Phase::Starting;
        assert_eq!(phase.observe_queue(QueueState::Idle, false), None);
        assert_eq!(
            phase.observe_queue(QueueState::Idle, true),
            Some("start_unconfirmed")
        );
        let mut phase = Phase::Waiting;
        assert_eq!(phase.observe_queue(QueueState::Idle, true), Some("idle"));
        assert_eq!(phase.observe_queue(QueueState::Running, true), None);
        assert_eq!(
            phase.observe_queue(QueueState::Idle, true),
            Some("completed")
        );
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
