//! Replay supplied recognition results only. An inline graph cannot load modules.
use super::{Cursor, Program};
use crate::{event::validate, queue::token};
use anyhow::{Result, ensure};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashSet;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Frame {
    id: String,
    hits: Vec<String>,
}

pub fn replay(input: Value) -> Result<Value> {
    ensure!(
        input.as_object().is_some_and(|m| m.len() == 2),
        "expected graph and frames"
    );
    let (graph, digest) = validate(&input["graph"])?;
    ensure!(
        graph.nodes.iter().all(|n| n.call.is_none()),
        "use event_run to resolve module dependencies"
    );
    let program = Program {
        name: String::new(),
        raw: Value::Null,
        digest,
        graphs: std::collections::BTreeMap::from([(String::new(), graph)]),
        dependencies: Default::default(),
    };
    simulate(&program, &input["frames"])
}
pub fn simulate(program: &Program, raw: &Value) -> Result<Value> {
    let frames: Vec<Frame> = serde_json::from_value(raw.clone())?;
    ensure!(frames.len() <= 1024, "too many frames");
    let mut cursor = Cursor::new(program)?;
    let digest = &program.digest;
    let mut terminal = None;
    let mut seen = HashSet::new();
    let mut trace = vec![];
    let mut reason = "frames_exhausted";
    for f in &frames {
        if !token(&f.id) || !seen.insert(&f.id) {
            reason = "invalid_frame";
            break;
        }
        let [hit] = f.hits.as_slice() else {
            reason = "unknown_or_ambiguous";
            break;
        };
        if let Some(last) = terminal.take() {
            if last != hit {
                reason = "terminal_changed";
                break;
            }
            if cursor.finish()? {
                reason = "confirmed";
                break;
            }
            continue;
        }
        if !cursor.accepts(hit) {
            reason = "unexpected_state";
            break;
        }
        let node = cursor
            .graph()
            .nodes
            .iter()
            .find(|n| n.id == *hit)
            .ok_or_else(|| anyhow::anyhow!("invalid state"))?;
        if node.skill.is_none() {
            terminal = Some(hit);
            continue;
        }
        if !cursor.available() {
            reason = "budget";
            break;
        }
        trace.push(json!({"frame":f.id,"node":cursor.label(node),"skill":node.skill}));
        if (node.click.is_some() || node.key.is_some()) && node.next.is_empty() {
            reason = if node.key.is_some() {
                "after_key_handoff"
            } else {
                "after_click_handoff"
            };
            break;
        }
        cursor.advance(node)?;
    }
    Ok(
        json!({"mode":"simulation","graph_digest":digest,"trace":trace,"reason":reason,"handoff":reason!="confirmed","rewards_verified":false}),
    )
}
