//! Validate declarative graphs and replay recognition results without input.
use crate::{
    modules::{Cursor, Program},
    queue::token,
};
use anyhow::{Result, ensure};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Graph {
    pub activity_name: Option<String>,
    pub game_name: Option<String>,
    pub start_date: Option<String>,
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
    #[serde(default)]
    pub anchors: Vec<Anchor>,
    pub mask: Option<[u32; 4]>,
    pub template: Option<crate::recognition::Template>,
    pub transition_ms: Option<u64>,
    #[serde(default)]
    pub white_text: bool,
    #[serde(default)]
    pub preposition: bool,
    #[serde(default)]
    pub atomic_click: bool,
    pub sha256: Option<String>,
    pub call: Option<Call>,
    pub click: Option<[u32; 2]>,
    pub key: Option<String>,
}
#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Call {
    pub pack: String,
    pub digest: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Frame {
    id: String,
    hits: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Anchor {
    pub region: [u32; 4],
    pub sha256: String,
    #[serde(default)]
    pub white_text: bool,
    pub mask: Option<[u32; 4]>,
    pub template: Option<crate::recognition::Template>,
}

pub fn validate_mask(
    [x, y, w, h]: [u32; 4],
    white: bool,
    mask: Option<[u32; 4]>,
    point: Option<[u32; 2]>,
) -> Result<()> {
    if let Some([u, v, a, b]) = mask {
        ensure!(
            !white
                && a > 0
                && b > 0
                && u.saturating_add(a) <= w
                && v.saturating_add(b) <= h
                && a * b <= w * h / 2
                && w * h - a * b >= 64,
            "invalid RGB mask"
        );
        ensure!(
            point
                .is_none_or(|[px, py]| !(x + u..x + u + a).contains(&px)
                    || !(y + v..y + v + b).contains(&py)),
            "masked click point"
        );
    }
    Ok(())
}

fn validate_anchor(
    [x, y, w, h]: [u32; 4],
    digest: &str,
    white: bool,
    [width, height]: [u32; 2],
) -> Result<()> {
    ensure!(
        width <= 8192
            && height <= 8192
            && (8..=512).contains(&w)
            && (8..=512).contains(&h)
            && (!white || (w >= 32 && h >= 12))
            && x.saturating_add(w) <= width
            && y.saturating_add(h) <= height
            && digest.len() == 64
            && digest
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()),
        "invalid visual region"
    );
    Ok(())
}

pub fn validate(raw: &Value) -> Result<(Graph, String)> {
    let digest = format!("{:x}", Sha256::digest(serde_json::to_vec(raw)?));
    let graph: Graph = serde_json::from_value(raw.clone())?;
    validate_schedule(graph.game_name.as_deref(), graph.start_date.as_deref())?;
    if let Some(name) = &graph.activity_name {
        validate_name(name)?;
    }
    let nodes: HashMap<_, _> = graph.nodes.iter().map(|n| (&n.id, n)).collect();
    ensure!(
        nodes.len() == graph.nodes.len()
            && nodes.len() <= 256
            && nodes.contains_key(&graph.entry)
            && graph.budget <= 512,
        "invalid graph limits or entry"
    );
    for n in nodes.values() {
        ensure!(
            n.anchors.len() <= 3
                && ((n.anchors.is_empty() && n.mask.is_none() && n.template.is_none())
                    || (graph.size.is_some() && n.call.is_none())),
            "invalid extra regions"
        );
        if let Some(ms) = n.transition_ms {
            ensure!(
                graph.size.is_some()
                    && matches!(n.skill.as_deref(), Some("click" | "wait"))
                    && (100..=15000).contains(&ms),
                "invalid transition_ms"
            );
        }
        ensure!(
            token(&n.id)
                && n.next.iter().all(|x| nodes.contains_key(x))
                && (n.next.len() <= 1 || n.next.iter().all(|x| nodes[x].call.is_none())),
            "invalid edge or conditional module call"
        );
        ensure!(
            !n.preposition || n.click.is_some(),
            "preposition requires a click"
        );
        ensure!(
            !n.atomic_click || n.preposition,
            "atomic_click requires preposition"
        );
        if n.white_text {
            let [x, y, w, h] = n
                .region
                .ok_or_else(|| anyhow::anyhow!("missing text region"))?;
            ensure!(
                graph.size.is_some()
                    && n.call.is_none()
                    && w >= 32
                    && h >= 12
                    && n.click
                        .is_none_or(|[a, b]| (x..x.saturating_add(w)).contains(&a)
                            && (y..y.saturating_add(h)).contains(&b)),
                "invalid white text anchor"
            );
        }
        if let Some(call) = &n.call {
            ensure!(
                token(&call.pack)
                    && call.pack == call.pack.to_ascii_lowercase()
                    && call.digest.len() == 64
                    && call
                        .digest
                        .bytes()
                        .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
                    && !n.next.is_empty()
                    && n.skill.is_none()
                    && n.click.is_none()
                    && n.key.is_none()
                    && n.region.is_none()
                    && n.sha256.is_none(),
                "invalid module call"
            );
            continue;
        }
        if let Some([width, height]) = graph.size {
            let region = n.region.ok_or_else(|| anyhow::anyhow!("missing region"))?;
            validate_anchor(
                region,
                n.sha256.as_deref().unwrap_or_default(),
                n.white_text,
                [width, height],
            )?;
            validate_mask(region, n.white_text, n.mask, n.click)?;
            if let Some(template) = &n.template {
                ensure!(
                    !n.white_text && n.mask.is_none(),
                    "conflicting template mode"
                );
                template.validate(region, n.sha256.as_deref().unwrap_or_default())?;
                if n.click.is_some() || n.key.is_some() {
                    ensure!(
                        n.anchors.iter().any(|a| a.template.is_none()),
                        "input requires an exact anchor"
                    );
                }
                if let Some([px, py]) = n.click {
                    let [x, y, w, h] = region;
                    ensure!(
                        (x..x + w).contains(&px) && (y..y + h).contains(&py),
                        "click outside template"
                    );
                }
            }
            let mut seen = HashSet::from([region]);
            for a in &n.anchors {
                ensure!(seen.insert(a.region), "duplicate anchor region");
                validate_anchor(a.region, &a.sha256, a.white_text, [width, height])?;
                validate_mask(a.region, a.white_text, a.mask, n.click)?;
                if let Some(template) = &a.template {
                    ensure!(
                        !a.white_text && a.mask.is_none(),
                        "conflicting template mode"
                    );
                    template.validate(a.region, &a.sha256)?;
                }
            }
            ensure!(
                match (n.skill.as_deref(), n.click, n.key.as_deref()) {
                    (None | Some("wait"), None, None) => true,
                    (Some("key_handoff"), None, Some(key)) =>
                        n.next.is_empty()
                            && matches!(
                                key,
                                "f1" | "f2"
                                    | "f3"
                                    | "f4"
                                    | "f5"
                                    | "f6"
                                    | "f7"
                                    | "f8"
                                    | "f9"
                                    | "f10"
                                    | "f11"
                                    | "f12"
                                    | "esc"
                                    | "enter"
                                    | "space"
                                    | "tab"
                                    | "backspace"
                                    | "up"
                                    | "down"
                                    | "left"
                                    | "right"
                                    | "w"
                                    | "a"
                                    | "s"
                                    | "d"
                                    | "e"
                                    | "f"
                                    | "q"
                                    | "r"
                                    | "0"
                                    | "1"
                                    | "2"
                                    | "3"
                                    | "4"
                                    | "5"
                                    | "6"
                                    | "7"
                                    | "8"
                                    | "9"
                            ),
                    (Some("click"), Some([a, b]), None) => a < width && b < height,
                    (Some("click_handoff"), Some([a, b]), None) =>
                        n.next.is_empty() && a < width && b < height,
                    _ => false,
                },
                "invalid visual action"
            );
        } else {
            ensure!(
                n.key.is_none() && n.click.is_none() && n.region.is_none() && n.sha256.is_none(),
                "visual nodes require size"
            );
        }
        ensure!(
            n.next.is_empty()
                == (n.skill.is_none()
                    || (graph.size.is_some()
                        && matches!(n.skill.as_deref(), Some("click_handoff" | "key_handoff"))))
                && n.skill.as_deref().is_none_or(token),
            "invalid node or edge"
        );
    }
    Ok((graph, digest))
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

pub fn validate_name(name: &str) -> Result<()> {
    validate_label(name)?;
    ensure!(name.chars().any(|c| matches!(c, '\u{3400}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}' | '\u{20000}'..='\u{2fa1f}')), "expected a Chinese activity name");
    Ok(())
}
fn validate_label(name: &str) -> Result<()> {
    ensure!(!name.is_empty() && name.trim()==name && name.chars().count()<=48
        && !name.chars().any(|c| c.is_control() || matches!(c, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}')),
        "expected a single label (1-48 characters)");
    Ok(())
}

pub fn validate_schedule(game: Option<&str>, date: Option<&str>) -> Result<()> {
    if let Some(game) = game {
        validate_label(game)?;
    }
    let Some(date) = date else { return Ok(()) };
    ensure!(
        date.len() == 10
            && date.bytes().enumerate().all(|(i, b)| if i == 4 || i == 7 {
                b == b'-'
            } else {
                b.is_ascii_digit()
            }),
        "expected YYYY-MM-DD"
    );
    let year = date[..4].parse::<u32>()?;
    let month = date[5..7].parse::<usize>()?;
    let day = date[8..].parse::<u32>()?;
    let leap = year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400));
    let days = [
        0,
        31,
        28 + u32::from(leap),
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ];
    ensure!(
        year > 0 && day > 0 && month <= 12 && day <= days[month],
        "invalid activity date"
    );
    Ok(())
}
