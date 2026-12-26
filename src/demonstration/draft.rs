//! Analyze the whole chain before emitting any graph. Never splice across a gap.
use super::{Action, Pair, Receipt, Record};
use crate::event;
use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use std::collections::HashSet;

fn valid_pair(p: &Pair) -> bool {
    p.frames[0] < p.frames[1] && p.ms[0] < p.ms[1] && p.sha256[0] == p.sha256[1]
}

pub(super) fn issues(record: &Record) -> Vec<Vec<&'static str>> {
    let mut seen = HashSet::new();
    let mut previous: Option<&Pair> = None;
    let mut rows = Vec::new();
    for s in &record.steps {
        let mut row = Vec::new();
        if s.seq > 32 {
            row.push("draft_budget");
        }
        if s.target == 0 || s.target != record.steps[0].target {
            row.push("target_changed");
        }
        if s.dispatch != Receipt::Confirmed {
            row.push("dispatch_unconfirmed");
        }
        if s.release != Receipt::Confirmed {
            row.push("release_unconfirmed");
        }
        if !(1..=250).contains(&s.hold_ms) {
            row.push("unsupported_hold");
        }
        match &s.action {
            Action::Unsupported => row.push("unsupported_action"),
            Action::Key(_) if s.seq != record.steps.len() => row.push("key_not_terminal"),
            Action::Key(_) => (),
            Action::Click([x, y]) => {
                let [u, v, w, h] = if let Some(b) = &s.button {
                    if b.sha256[0] != b.sha256[1] {
                        row.push("unstable_button");
                    }
                    b.region
                } else {
                    record.region
                };
                if !(u..u + w).contains(x) || !(v..v + h).contains(y) {
                    row.push("unanchored_click");
                }
            }
        }
        if s.before.is_none() {
            row.push("missing_before");
        }
        if s.after.is_none() {
            row.push("missing_after");
        }
        if let (Some(a), Some(b)) = (&s.before, &s.after) {
            if !valid_pair(a)
                || !valid_pair(b)
                || a.frames[1] >= b.frames[0]
                || a.ms[1] >= s.at_ms
                || b.ms[0] <= s.at_ms + s.hold_ms
            {
                row.push("invalid_frames");
            }
            if let Some(prev) = previous {
                if prev.frames[1] >= a.frames[0] || prev.ms[1] >= a.ms[0] {
                    row.push("stale_frames");
                }
                if prev.sha256[1] != a.sha256[0] {
                    row.push("discontinuous_state");
                }
            }
            seen.insert(&a.sha256[0]);
            if a.sha256[0] == b.sha256[0] {
                row.push("unchanged_state");
            } else if !seen.insert(&b.sha256[0]) {
                row.push("repeated_state");
            }
        }
        previous = s.after.as_ref();
        rows.push(row);
    }
    rows
}

pub(super) fn build(record: &Record, out: &mut Value) -> Result<()> {
    let mut nodes = Vec::new();
    let state = |i: usize, pair: &Pair| json!({"id":format!("s{i}"),"region":record.region,"sha256":pair.sha256[0],"next":[]});
    for s in &record.steps {
        let mut node = state(s.seq - 1, s.before.as_ref().context("missing before")?);
        match &s.action {
            Action::Click(point) => {
                node["skill"] = json!("click");
                node["click"] = json!(point);
                node["next"] = json!([format!("s{}", s.seq)]);
                if let Some(b) = &s.button {
                    node["anchors"] = json!([{"region":b.region,"sha256":b.sha256[0]}]);
                }
            }
            Action::Key(key) => {
                node["skill"] = json!("key_handoff");
                node["key"] = json!(key);
            }
            Action::Unsupported => bail!("unsupported action"),
        }
        nodes.push(node);
    }
    let last = record.steps.last().context("empty demonstration")?;
    if matches!(last.action, Action::Click(_)) {
        nodes.push(state(
            last.seq,
            last.after.as_ref().context("missing after")?,
        ));
    }
    let graph = json!({"entry":"s0","budget":record.steps.len(),"size":record.size,"nodes":nodes});
    let (parsed, digest) = event::validate(&graph)?;
    out["warnings"] = json!(event::audit(&parsed));
    out["digest"] = json!(digest);
    out["graph"] = graph;
    Ok(())
}
