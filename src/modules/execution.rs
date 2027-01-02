//! Graph policy over confirmed observations. No pixels, controller, lease, clock or storage.
use super::Cursor;
use crate::event::Node;
use anyhow::{Result, ensure};
use serde_json::Value;

#[cfg(test)]
mod tests;

pub(crate) struct Rules<'a> {
    pub live: bool,
    pub segments: u64,
    pub root_budget: usize,
    pub ignore_loop: bool,
    // Some(Null) is deliberately different from an ordinary (non-trial) run.
    pub reviewed_entry: Option<&'a Value>,
}

pub(crate) struct Step<'a> {
    pub node: &'a Node,
    pub previous: Option<&'a Node>,
    pub area: [u32; 4],
}

pub(crate) enum Action<'a> {
    Sequence,
    Click([u32; 2]),
    Key(&'a str),
    Wait,
}

impl<'a> Action<'a> {
    pub(crate) fn from_node(node: &'a Node) -> Result<Self> {
        if !node.sequence.is_empty() {
            return Ok(Self::Sequence);
        }
        if let Some(point) = node.click {
            return Ok(Self::Click(point));
        }
        if let Some(key) = node.key.as_deref() {
            return Ok(Self::Key(key));
        }
        ensure!(node.skill.as_deref() == Some("wait"), "unsupported action");
        Ok(Self::Wait)
    }

    pub(crate) fn preview_reason(&self) -> Option<&'static str> {
        match self {
            Self::Sequence => Some("before_sequence"),
            Self::Click(_) => Some("before_click"),
            Self::Key(_) => Some("before_key"),
            Self::Wait => None,
        }
    }
}

pub(crate) enum Delivery<T> {
    Applied(T),
    // Only the pointer moved. Never append a click to the trace or advance the graph.
    PrepositionLost(anyhow::Error),
}

pub(crate) enum Outcome<'a> {
    Confirmed {
        terminal: &'a str,
        coverage: Value,
    },
    Preview {
        label: String,
        node: &'a Node,
        reason: &'static str,
    },
    Handoff {
        key: bool,
        visible: [bool; 2],
        receipt: Option<Value>,
        segment: u64,
    },
    CaptureLost {
        preposition: bool,
        error: anyhow::Error,
    },
}

pub(crate) struct Report<'a> {
    pub trace: Vec<String>,
    pub outcome: Outcome<'a>,
}

// A control binding is minted by the observer and consumed by at most one action.
pub(crate) trait Observation {
    type Binding;
    fn observe<'a>(
        &mut self,
        cursor: &Cursor<'a>,
        previous: Option<&'a Node>,
    ) -> Result<(Step<'a>, Self::Binding)>;
    fn observed(&mut self, label: &str);
    fn decision(
        &mut self,
        permitted: bool,
        label: &str,
        node: &Node,
        ignore_loop: bool,
    ) -> Result<()>;
    fn advanced(&mut self, id: &str);
}

pub(crate) trait Dispatch: Observation {
    type Applied;
    fn dispatch(
        &mut self,
        step: &Step<'_>,
        cursor: &Cursor<'_>,
        binding: Self::Binding,
        action: Action<'_>,
    ) -> Result<Delivery<Self::Applied>>;
    fn record(&mut self, node: &Node, applied: &Self::Applied) -> Result<()>;
    fn restart(&mut self, node: &Node) -> Result<()>;
    fn post_check(
        &mut self,
        node: &Node,
        applied: &Self::Applied,
        can_resume: bool,
    ) -> Result<([bool; 2], bool)>;
    fn receipt(applied: Self::Applied) -> Option<Value>;
    fn transition(&mut self, applied: Self::Applied, position: Value);
}

pub(crate) fn drive<'a, D: Dispatch>(
    mut cursor: Cursor<'a>,
    mut previous: Option<&'a Node>,
    rules: Rules<'_>,
    io: &mut D,
) -> Result<Report<'a>> {
    let mut trace = Vec::new();
    let mut segment = 1;
    let mut first_input = true;
    let outcome = loop {
        let (step, binding) = io.observe(&cursor, previous)?;
        let node = step.node;
        ensure!(
            cursor.accepts(&node.id) && cursor.graph().nodes.iter().any(|n| std::ptr::eq(n, node)),
            "unexpected state; handoff"
        );
        let label = cursor.label(node);
        cursor.visit(node);
        let sends_input = node.click.is_some() || node.key.is_some() || !node.sequence.is_empty();
        if rules.live
            && first_input
            && sends_input
            && let Some(entry) = rules.reviewed_entry
        {
            ensure!(entry == label.as_str(), "entry changed after preview");
        }
        io.observed(&label);
        if node.skill.is_none() {
            if cursor.finish()? {
                break Outcome::Confirmed {
                    terminal: &node.id,
                    coverage: cursor.coverage(),
                };
            }
            previous = None;
            io.advanced(&node.id);
            continue;
        }
        let permitted = cursor.permits(node);
        io.decision(permitted, &label, node, rules.ignore_loop)?;
        ensure!(permitted, "budget exhausted");
        let action = Action::from_node(node)?;
        if !rules.live
            && let Some(reason) = action.preview_reason()
        {
            break Outcome::Preview {
                label,
                node,
                reason,
            };
        }
        first_input &= !sends_input;
        let applied = match io.dispatch(&step, &cursor, binding, action)? {
            Delivery::PrepositionLost(error) => {
                break Outcome::CaptureLost {
                    preposition: true,
                    error,
                };
            }
            Delivery::Applied(result) => result,
        };
        trace.push(label);
        // Publish the action before any fallible post-dispatch observation.
        io.record(node, &applied)?;
        if (node.click.is_some() || node.key.is_some())
            && let Err(error) = io.restart(node)
        {
            break Outcome::CaptureLost {
                preposition: false,
                error,
            };
        }
        if matches!(node.skill.as_deref(), Some("click_handoff" | "key_handoff")) {
            let can_resume = segment < rules.segments && trace.len() + 2 <= rules.root_budget;
            let (visible, in_time) = io.post_check(node, &applied, can_resume)?;
            if !can_resume || !in_time || visible != [false, false] {
                break Outcome::Handoff {
                    key: node.key.is_some(),
                    visible,
                    receipt: D::receipt(applied),
                    segment,
                };
            }
            cursor.resume_entry()?;
            segment += 1;
        } else {
            cursor.advance(node)?;
            io.advanced(&node.id);
        }
        previous = Some(node);
        io.transition(applied, cursor.position());
    };
    Ok(Report { trace, outcome })
}
