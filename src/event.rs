//! Pure replay of recognition results. A skill is a label, never executable code.
use crate::queue::token;
use anyhow::{Result, ensure};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Replay {
    graph: Graph,
    frames: Vec<Frame>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Graph {
    pub entry: String,
    pub budget: usize,
    pub nodes: Vec<Node>,
    pub size: Option<[u32; 2]>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Node {
    pub id: String,
    pub skill: Option<String>,
    pub next: Vec<String>,
    pub region: Option<[u32; 4]>,
    pub sha256: Option<String>,
    pub click: Option<[u32; 2]>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Frame {
    id: String,
    hits: Vec<String>,
}

pub fn replay(input: Value) -> Result<Value> {
    let digest = format!("{:x}", Sha256::digest(serde_json::to_vec(&input["graph"])?));
    let Replay { graph, frames } = serde_json::from_value(input)?;
    let nodes: HashMap<_, _> = graph.nodes.iter().map(|n| (&n.id, n)).collect();
    ensure!(
        nodes.len() == graph.nodes.len()
            && nodes.len() <= 256
            && nodes.contains_key(&graph.entry)
            && graph.budget <= 512
            && frames.len() <= 1024,
        "invalid graph limits or entry"
    );
    for n in nodes.values() {
        if let Some([width, height]) = graph.size {
            let [x, y, w, h] = n.region.ok_or_else(|| anyhow::anyhow!("missing region"))?;
            ensure!(
                width <= 8192
                    && height <= 8192
                    && w >= 8
                    && h >= 8
                    && w <= 512
                    && h <= 512
                    && x.saturating_add(w) <= width
                    && y.saturating_add(h) <= height
                    && n.sha256.as_deref().is_some_and(|s| s.len() == 64
                        && s.bytes()
                            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())),
                "invalid visual region"
            );
            ensure!(
                match (n.skill.as_deref(), n.click) {
                    (None, None) => true,
                    (Some("click"), Some([a, b])) => a < width && b < height,
                    _ => false,
                },
                "invalid click"
            );
        } else {
            ensure!(
                n.click.is_none() && n.region.is_none() && n.sha256.is_none(),
                "visual nodes require size"
            );
        }
        ensure!(
            token(&n.id)
                && n.next.is_empty() == n.skill.is_none()
                && n.skill.as_deref().is_none_or(token)
                && n.next.iter().all(|x| nodes.contains_key(x)),
            "invalid node or edge"
        );
    }
    let mut expected = std::slice::from_ref(&graph.entry);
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
        if let Some(last) = terminal {
            reason = if last == hit {
                "confirmed"
            } else {
                "terminal_changed"
            };
            break;
        }
        if !expected.contains(hit) {
            reason = "unexpected_state";
            break;
        }
        let node = nodes[hit];
        if node.skill.is_none() {
            terminal = Some(hit);
            continue;
        }
        if trace.len() >= graph.budget {
            reason = "budget";
            break;
        }
        trace.push(json!({"frame":f.id,"node":hit,"skill":node.skill}));
        expected = &node.next;
    }
    Ok(
        json!({"mode":"simulation","graph_digest":digest,"trace":trace,"reason":reason,"handoff":reason!="confirmed","rewards_verified":false}),
    )
}
