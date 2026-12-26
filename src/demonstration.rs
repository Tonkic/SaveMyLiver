//! Offline demonstrations. Neither the exporter nor its receipts confer input authority.
mod draft;
pub(crate) mod segment;
mod store;
#[cfg(test)]
mod tests;

use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::Path;

const MAX_MS: u32 = 86_400_000;

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Record {
    schema: u8,
    authorized: bool,
    scope: String,
    size: [u32; 2],
    region: [u32; 4],
    steps: Vec<Step>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Step {
    seq: usize,
    target: u8,
    at_ms: u32,
    hold_ms: u32,
    action: Action,
    dispatch: Receipt,
    release: Receipt,
    before: Option<Pair>,
    after: Option<Pair>,
    #[serde(skip_serializing_if = "Option::is_none")]
    button: Option<Button>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum Action {
    Click([u32; 2]),
    Key(String),
    Unsupported,
}

#[derive(Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "snake_case")]
enum Receipt {
    Unknown,
    Received,
    Failed,
    Confirmed,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Pair {
    frames: [u64; 2],
    ms: [u32; 2],
    sha256: [String; 2],
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Button {
    region: [u32; 4],
    sha256: [String; 2],
}

fn digest(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

fn parse(bytes: &[u8]) -> Result<Record> {
    // Never propagate a serde error containing an untrusted field name or value.
    let record: Record = serde_json::from_slice(bytes)
        .map_err(|_| anyhow::anyhow!("invalid demonstration fields"))?;
    ensure!(
        record.schema == 1 && record.authorized && record.scope == "isolated_game",
        "expected authorized isolated game record v1"
    );
    ensure!(
        (1..=256).contains(&record.steps.len())
            && record.size.iter().all(|v| (8..=8192).contains(v)),
        "invalid demonstration limits"
    );
    let region_ok = |[x, y, w, h]: [u32; 4]| {
        (8..=512).contains(&w)
            && (8..=512).contains(&h)
            && x.saturating_add(w) <= record.size[0]
            && y.saturating_add(h) <= record.size[1]
    };
    ensure!(region_ok(record.region), "invalid state region");
    let mut last = None;
    for (i, step) in record.steps.iter().enumerate() {
        ensure!(
            step.seq == i + 1
                && last.is_none_or(|ms| ms < step.at_ms)
                && step.at_ms.saturating_add(step.hold_ms) <= MAX_MS,
            "invalid sequence or time"
        );
        last = Some(step.at_ms);
        match &step.action {
            Action::Click([x, y]) => ensure!(
                *x < record.size[0] && *y < record.size[1],
                "click outside window"
            ),
            Action::Key(k) => ensure!(
                matches!(
                    k.as_str(),
                    "esc" | "space" | "up" | "down" | "left" | "right"
                ),
                "invalid game key"
            ),
            Action::Unsupported => (),
        }
        if let Some(b) = &step.button {
            ensure!(
                matches!(step.action, Action::Click(_))
                    && region_ok(b.region)
                    && b.region != record.region
                    && b.sha256.iter().all(|h| digest(h)),
                "invalid button evidence"
            );
        }
        for p in step.before.iter().chain(&step.after) {
            ensure!(
                p.ms.iter().all(|&ms| ms <= MAX_MS) && p.sha256.iter().all(|h| digest(h)),
                "invalid frame evidence"
            );
        }
    }
    Ok(record)
}

pub(crate) fn run(home: &Path, args: &Value) -> Result<Value> {
    let id = args["id"]
        .as_str()
        .filter(|s| digest(s))
        .context("invalid demonstration id")?;
    let import = args["action"] == "import";
    ensure!(
        if import {
            args["confirm_import"] == true
        } else {
            args.get("confirm_import").is_none()
        },
        "confirm_import required only for import"
    );
    ensure!(
        (args["action"] == "timeline"
            || (args.get("limit").is_none() && args.get("offset").is_none()))
            && (args["action"] == "step") == args.get("seq").is_some(),
        "unexpected demonstration options"
    );
    let (record, record_id) = store::load(home, id, import)?;
    let mut out = review(&record, args)?;
    out["record_id"] = json!(record_id);
    Ok(out)
}

fn review(record: &Record, args: &Value) -> Result<Value> {
    let total = record.steps.len();
    let issues = draft::issues(record);
    let blocked = issues.iter().filter(|row| !row.is_empty()).count();
    let mut out = json!({"total":total,"size":record.size,"region":record.region,"blocked_steps":blocked,
        "source_verified":false,"review_required":true,"input_authorized":false,"rewards_verified":false});
    match args["action"].as_str() {
        Some("import") => (),
        Some("timeline") => {
            let offset = args
                .get("offset")
                .map_or(Some(0), Value::as_u64)
                .context("invalid offset")?;
            let limit = args
                .get("limit")
                .map_or(Some(8), Value::as_u64)
                .context("invalid limit")?;
            ensure!(
                offset < total as u64 && (1..=32).contains(&limit),
                "invalid timeline page"
            );
            let end = total.min((offset + limit) as usize);
            let rows = record.steps[offset as usize..end]
                .iter()
                .map(|s| {
                    json!({
                        "seq":s.seq,"at_ms":s.at_ms,"hold_ms":s.hold_ms,"action":s.action,
                        "dispatch":s.dispatch,"release":s.release,"issues":issues[s.seq-1]
                    })
                })
                .collect::<Vec<_>>();
            out["steps"] = json!(rows);
            out["next_offset"] = json!((end < total).then_some(end));
        }
        Some("step") => {
            let seq = args["seq"]
                .as_u64()
                .filter(|v| (1..=total as u64).contains(v))
                .context("invalid step number")?;
            out["step"] = json!(record.steps[seq as usize - 1]);
            out["issues"] = json!(issues[seq as usize - 1]);
        }
        Some("draft") if blocked == 0 => draft::build(record, &mut out)?,
        Some("draft") => {
            let rows = issues
                .iter()
                .enumerate()
                .filter(|(_, v)| !v.is_empty())
                .take(32)
                .map(|(i, v)| json!({"seq":i+1,"reasons":v}))
                .collect::<Vec<_>>();
            out["issues_truncated"] = json!(blocked > rows.len());
            out["issues"] = json!(rows);
        }
        _ => anyhow::bail!("unknown demonstration action"),
    }
    Ok(out)
}
