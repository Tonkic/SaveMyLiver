//! Decisions for one lane. No controller, clock, filesystem or input access.
use serde::{Deserialize, Serialize};

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Progress {
    pub started: u64,
    pub last_progress: u64,
    pub checked: u64,
    pub seen_running: bool,
    milestones: Vec<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Activity {
    Running,
    Idle,
    // The global queue describes another lane; idle needs independent evidence.
    Other { idle_confirmed: bool },
    Unknown,
}

pub(super) struct Observation {
    pub activity: Activity,
    pub failure: Option<&'static str>,
    pub markers: Vec<String>,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Decision {
    Observe,
    VerifyEnd,
    Block(&'static str),
}

impl Progress {
    pub fn new(time: u64) -> Self {
        Self {
            started: time,
            last_progress: time,
            checked: time,
            seen_running: false,
            milestones: vec![],
        }
    }

    pub fn stale(&self, time: u64) -> bool {
        time.saturating_sub(self.checked) > 45
    }

    pub fn observe(&mut self, time: u64, sample: Observation) -> Decision {
        if let Some(reason) = sample.failure {
            return Decision::Block(reason);
        }
        if sample.activity == Activity::Unknown {
            return Decision::Block("observation_gap");
        }
        if time < self.checked {
            return Decision::Block("clock_changed");
        }
        self.checked = time;
        for marker in sample.markers {
            if self.milestones.len() < 256 && !self.milestones.contains(&marker) {
                self.milestones.push(marker);
                self.last_progress = time;
            }
        }
        match sample.activity {
            Activity::Running => self.seen_running = true,
            Activity::Idle
            | Activity::Other {
                idle_confirmed: true,
            } if self.seen_running => {
                return Decision::VerifyEnd;
            }
            Activity::Idle if time.saturating_sub(self.started) >= 30 => {
                return Decision::Block("start_unconfirmed");
            }
            _ => {}
        }
        if time.saturating_sub(self.last_progress) >= 600 {
            Decision::Block("no_progress")
        } else {
            Decision::Observe
        }
    }
}

pub(super) fn next_attempt(attempts: u8, blocked: bool) -> Option<u8> {
    (blocked && attempts < 2).then(|| attempts + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(activity: Activity) -> Observation {
        Observation {
            activity,
            failure: None,
            markers: vec![],
        }
    }

    #[test]
    fn only_confirmed_activity_and_exit_change_lane_state() {
        let mut p = Progress::new(0);
        let other = Activity::Other {
            idle_confirmed: false,
        };
        assert_eq!(p.observe(31, sample(other)), Decision::Observe);
        assert!(!p.seen_running);
        assert_eq!(p.observe(32, sample(Activity::Running)), Decision::Observe);
        assert_eq!(p.observe(33, sample(other)), Decision::Observe);
        assert_eq!(
            p.observe(
                34,
                sample(Activity::Other {
                    idle_confirmed: true
                })
            ),
            Decision::VerifyEnd
        );
        assert_eq!(
            p.observe(35, sample(Activity::Unknown)),
            Decision::Block("observation_gap")
        );
        assert_eq!(
            p.observe(15, sample(Activity::Idle)),
            Decision::Block("clock_changed")
        );
    }

    #[test]
    fn deadlines_and_retry_bounds() {
        let mut p = Progress::new(0);
        assert_eq!(
            p.observe(30, sample(Activity::Idle)),
            Decision::Block("start_unconfirmed")
        );
        assert_eq!(
            p.observe(600, sample(Activity::Running)),
            Decision::Block("no_progress")
        );
        assert!(!p.stale(645));
        assert!(p.stale(646));
        assert_eq!(next_attempt(1, true), Some(2));
        assert_eq!(next_attempt(2, true), None);
        assert_eq!(next_attempt(u8::MAX, true), None);
        assert_eq!(next_attempt(0, false), None);
    }
}
