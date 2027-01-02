use crate::backend::{Operation, ScriptProvider::Builtin};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Failure {
    Invalid,
    Denied,
    Stale,
    Unsupported,
    Busy,
    Locked,
    Unavailable,
    /// No confirmed outcome. Do not repeat an effect or assume release.
    Unknown,
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "原生分身代理：{self:?}")
    }
}

impl std::error::Error for Failure {}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Target {
    pub pid: u32,
    pub hwnd: u64,
    pub size: [u32; 2],
}

impl Target {
    fn valid(&self) -> bool {
        self.pid != 0 && self.hwnd != 0 && self.size.iter().all(|n| (1..=65535).contains(n))
    }
}

/// Candidate only. No title, path or control rights accompany enumeration.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct TargetInfo {
    pub process_exe: String,
    pub target: Target,
    pub foreground: bool,
}

fn targets_valid(rows: &[TargetInfo]) -> bool {
    let mut handles = std::collections::BTreeSet::new();
    rows.len() <= 128
        && rows.iter().all(|row| {
            let name = &row.process_exe;
            row.target.valid()
                && handles.insert(row.target.hwnd)
                && name.len() <= 260
                && !name.chars().any(char::is_control)
                && !name.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|'])
                && name.rsplit_once('.').is_some_and(|(stem, ext)| {
                    !stem.trim_matches([' ', '.']).is_empty() && ext.eq_ignore_ascii_case("exe")
                })
        })
}

// Reject bare or zero-padded source sequences (decimal or hex), not just
// empty tokens. Shape is not authority: the local owner checks issuance,
// expiry and exact session/target/frame binding, then consumes it once.
fn control_token_valid(value: &str) -> bool {
    super::valid_id(value)
        && u64::from_str_radix(value, 16).is_err()
        && value.parse::<u64>().is_err()
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Action {
    InvokeButton { x: u32, y: u32, name: String },
    Click { x: u32, y: u32 },
    Key { vk: u8, hold_ms: u16 },
    MoveRelative { dx: i16, dy: i16 },
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Request {
    Discover,
    TaskList,
    Queue {
        tasks: Vec<Task>,
    },
    QueueStatus {
        batch_id: String,
    },
    QueueStop {
        batch_id: String,
    },
    Run {
        task_id: String,
        digest: String,
    },
    Track {
        run_id: String,
    },
    Stop {
        run_id: String,
    },
    TargetList,
    ReviewStep {
        target: Target,
        action: Action,
    },
    StepStatus {
        id: String,
    },
    ApplyStep {
        id: String,
        target: Target,
        action: Action,
        control_token: String,
    },
    Frame {
        target: Target,
    },
    /// Only this explicit request may create a control permit. The handler
    /// must confirm D3D11 frame return before issuing one.
    ControlFrame {
        target: Target,
    },
    Input {
        target: Target,
        /// Opaque single-use permit, verified by the local input owner;
        /// not a read-only source sequence, window handle or timestamp.
        control_token: String,
        action: Action,
    },
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Task {
    pub task_id: String,
    pub digest: String,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum RunState {
    Running,
    Stopping,
    Ended,
    Failed,
    Unknown,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Release {
    Held,
    Verified,
    Unknown,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Reply {
    Batch(BatchStatus),
    Capabilities(Vec<Operation>),
    Tasks(Vec<Task>),
    Run {
        run_id: String,
        state: RunState,
        release: Release,
    },
    Targets(Vec<TargetInfo>),
    /// Encoded result of a D3D11 readback only. Not an input binding.
    Frame {
        target: Target,
        sequence: u64,
        png_base64: String,
    },
    ControlFrame {
        target: Target,
        sequence: u64,
        png_base64: String,
        control_token: String,
    },
    /// The control accepted Invoke. No physical input was pressed or released.
    ButtonInvoked,
    /// Both messages returned, the original window answered a barrier and
    /// the target GUI thread retained no capture. Not a game-state receipt.
    WindowPair,
    StepReview {
        id: String,
        ready: bool,
    },
    Input {
        release: Release,
    },
}

fn task_valid(id: &str, digest: &str) -> bool {
    crate::queue::token(id) && digest.len() == 64 && digest.bytes().all(|b| b.is_ascii_hexdigit())
}

pub(crate) fn valid_button_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 128
        && name.trim() == name
        && !name.chars().any(char::is_control)
}

impl Request {
    pub(crate) fn operation(&self) -> Operation {
        match self {
            Self::Discover => Operation::Status,
            Self::TaskList => Operation::TaskList(Builtin),
            Self::Run { .. } | Self::Queue { .. } => Operation::Run(Builtin),
            Self::Track { .. } | Self::QueueStatus { .. } => Operation::Track(Builtin),
            Self::Stop { .. } | Self::QueueStop { .. } => Operation::Stop(Builtin),
            Self::TargetList => Operation::WindowList,
            Self::ReviewStep { .. } | Self::StepStatus { .. } | Self::ApplyStep { .. } => {
                Operation::WindowMessages
            }
            Self::Frame { .. } => Operation::D3d11,
            Self::Input {
                action: Action::MoveRelative { .. },
                ..
            } => Operation::MoveRelative,
            Self::ControlFrame { .. } => Operation::WindowInput,
            Self::Input {
                action: Action::InvokeButton { .. },
                ..
            } => Operation::InvokeButton,
            Self::Input {
                action: Action::Click { .. } | Action::Key { .. },
                ..
            } => Operation::WindowMessages,
        }
    }

    pub(super) fn mutates(&self) -> bool {
        matches!(
            self,
            // Tracking an ended Job may consume a local release confirmation.
            Self::Run { .. }
                | Self::Queue { .. }
                | Self::QueueStop { .. }
                | Self::Stop { .. }
                | Self::Track { .. }
                | Self::ControlFrame { .. }
                | Self::ReviewStep { .. }
                | Self::ApplyStep { .. }
                | Self::Input { .. }
        )
    }

    pub(super) fn validate(&self) -> Result<(), Failure> {
        let valid = match self {
            Self::Discover | Self::TaskList | Self::TargetList => true,
            Self::Run { task_id, digest } => task_valid(task_id, digest),
            Self::Queue { tasks } => {
                let mut ids = std::collections::BTreeSet::new();
                (1..=16).contains(&tasks.len())
                    && tasks.iter().all(|t| {
                        task_valid(&t.task_id, &t.digest)
                            && ids.insert(t.task_id.to_ascii_lowercase())
                    })
            }
            Self::QueueStatus { batch_id } | Self::QueueStop { batch_id } => {
                super::valid_id(batch_id)
            }
            Self::Track { run_id } | Self::Stop { run_id } => crate::queue::token(run_id),
            Self::Frame { target } | Self::ControlFrame { target } => target.valid(),
            Self::StepStatus { id } => super::valid_id(id),
            Self::ReviewStep { target, action } | Self::ApplyStep { target, action, .. } => {
                let valid = match action {
                    Action::Click { x, y } => {
                        crate::input_control::Stroke::click(*x, *y, target.size).is_some()
                    }
                    Action::Key { vk, hold_ms } => {
                        crate::input_control::Stroke::key(*vk, *hold_ms).is_some()
                    }
                    _ => false,
                };
                valid
                    && target.valid()
                    && match self {
                        Self::ApplyStep {
                            id, control_token, ..
                        } => super::valid_id(id) && control_token_valid(control_token),
                        _ => true,
                    }
            }
            Self::Input {
                target,
                control_token,
                action,
            } => {
                target.valid()
                    && control_token_valid(control_token)
                    && match action {
                        Action::InvokeButton { x, y, name } => {
                            *x < target.size[0] && *y < target.size[1] && valid_button_name(name)
                        }
                        Action::Click { x, y } => {
                            crate::input_control::Stroke::click(*x, *y, target.size).is_some()
                        }
                        Action::Key { vk, hold_ms } => {
                            crate::input_control::Stroke::key(*vk, *hold_ms).is_some()
                        }
                        Action::MoveRelative { dx, dy } => *dx != 0 || *dy != 0,
                    }
            }
        };
        valid.then_some(()).ok_or(Failure::Invalid)
    }

    pub(super) fn accepts(&self, reply: &Reply) -> bool {
        match (self, reply) {
            (Self::Discover, Reply::Capabilities(ops)) => ops.iter().all(|&op| {
                super::Consent {
                    scripts: true,
                    frames: true,
                    input: true,
                    messages: true,
                }
                .allows(op, false)
            }),
            (Self::Queue { tasks }, Reply::Batch(b)) => {
                b.valid()
                    && b.position == 1
                    && b.total == tasks.len()
                    && b.state == BatchState::Running
                    && tasks
                        .first()
                        .is_some_and(|task| task.task_id == b.task_id && task.digest == b.digest)
            }
            (Self::QueueStatus { batch_id } | Self::QueueStop { batch_id }, Reply::Batch(b)) => {
                b.valid()
                    && *batch_id == b.batch_id
                    && (!matches!(self, Self::QueueStop { .. }) || b.state != BatchState::Running)
            }
            (Self::TaskList, Reply::Tasks(tasks)) => {
                tasks.iter().all(|t| task_valid(&t.task_id, &t.digest))
            }
            (
                Self::Run { .. },
                Reply::Run {
                    run_id,
                    state,
                    release,
                },
            ) => {
                crate::queue::token(run_id)
                    && !matches!(state, RunState::Unknown)
                    && !matches!(release, Release::Unknown)
            }
            (Self::Track { run_id } | Self::Stop { run_id }, Reply::Run { run_id: found, .. }) => {
                run_id == found
            }
            (Self::ReviewStep { .. }, Reply::StepReview { id, ready: false }) => {
                super::valid_id(id)
            }
            (Self::StepStatus { id }, Reply::StepReview { id: found, .. }) => found == id,
            (Self::ApplyStep { .. }, Reply::WindowPair) => true,
            (Self::TargetList, Reply::Targets(rows)) => targets_valid(rows),
            (
                Self::ControlFrame { target },
                Reply::ControlFrame {
                    target: found,
                    sequence,
                    png_base64,
                    control_token,
                },
            ) => {
                target == found
                    && *sequence != 0
                    && !png_base64.is_empty()
                    && control_token_valid(control_token)
            }
            (
                Self::Frame { target },
                Reply::Frame {
                    target: found,
                    sequence,
                    png_base64,
                },
            ) => target == found && *sequence != 0 && !png_base64.is_empty(),
            (
                Self::Input {
                    action: Action::InvokeButton { .. },
                    ..
                },
                Reply::ButtonInvoked,
            ) => true,
            (
                Self::Input {
                    action: Action::Click { .. } | Action::Key { .. },
                    ..
                },
                Reply::WindowPair,
            ) => true,
            (
                Self::Input {
                    action: Action::MoveRelative { .. },
                    ..
                },
                Reply::Input {
                    release: Release::Verified,
                },
            ) => true,
            _ => false,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum BatchState {
    Running,
    Stopping,
    AwaitingRelease,
    Ended,
    Failed,
    Stopped,
    Blocked,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct BatchStatus {
    pub batch_id: String,
    pub run_id: String,
    pub task_id: String,
    pub digest: String,
    pub position: usize,
    pub total: usize,
    pub state: BatchState,
    pub released: bool,
}

impl BatchStatus {
    fn valid(&self) -> bool {
        use BatchState::*;
        super::valid_id(&self.batch_id)
            && super::valid_id(&self.run_id)
            && self.batch_id != self.run_id
            && task_valid(&self.task_id, &self.digest)
            && (1..=16).contains(&self.total)
            && (1..=self.total).contains(&self.position)
            && (self.state != Ended || self.position == self.total)
            && (self.state != Blocked || self.position < self.total)
            && self.released == matches!(self.state, Ended | Failed | Stopped | Blocked)
    }
}
