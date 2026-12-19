use crate::yomori::Backend;
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::collections::HashSet;

pub const TOOL: &str = "yomori_conditional_queue";
pub fn token(s: &str) -> bool {
    (1..=128).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}
pub fn digest(v: &Value) -> bool {
    v.as_str()
        .is_some_and(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
}
pub fn id(v: &Value) -> Result<&str> {
    v.as_str()
        .filter(|s| token(s))
        .context("invalid identifier")
}

pub fn snapshot(api: &impl Backend, scope: &Value) -> Result<Value> {
    let channels: Vec<_> = scope
        .as_array()
        .context("channels required")?
        .iter()
        .map(id)
        .collect::<Result<_>>()?;
    let request = match channels.as_slice() {
        [a] => json!({"action":"snapshot","scope_channel":a}),
        [a, b] if !a.eq_ignore_ascii_case(b) => {
            json!({"action":"group_snapshot","scope_channels":scope})
        }
        _ => anyhow::bail!("expected one or two distinct channels"),
    };
    let snap = api.call(TOOL, request)?;
    id(&snap["controller_id"])?;
    ensure!(
        snap["contract"] == "conditional-queue-v1"
            && snap["max_channels"] == channels.len()
            && snap["finish_policy"] == "keep",
        "unexpected contract or finish policy"
    );
    ensure!(
        snap["executable"] == true,
        "snapshot blocked: {}",
        snap.get("blocker")
            .or_else(|| snap.get("channels"))
            .map(|v| if let Some(rows) = v.as_array() {
                rows.iter()
                    .map(|r| r["blocker"].to_string())
                    .collect::<Vec<_>>()
                    .join(",")
            } else {
                v.to_string()
            })
            .unwrap_or_default()
    );
    let rows = if channels.len() == 1 {
        std::slice::from_ref(&snap)
    } else {
        snap["channels"]
            .as_array()
            .context("missing group")?
            .as_slice()
    };
    ensure!(
        rows.len() == channels.len(),
        "missing or additional channel"
    );
    let mut ids = HashSet::new();
    let mut refs = HashSet::new();
    let mut scopes = vec![];
    for (ch, row) in channels.into_iter().zip(rows) {
        ensure!(
            row["scope_channel"] == ch
                && row["executable"] == true
                && row.get("blocker") == Some(&Value::Null)
                && digest(&row["revision"])
                && digest(&row["finish_digest"]),
            "incomplete or blocked scope"
        );
        let tasks = row["tasks"].as_array().context("missing ordered tasks")?;
        ensure!((1..=128).contains(&tasks.len()), "invalid task count");
        let mut ordered = vec![];
        for task in tasks {
            let key = id(&task["task_id"])?;
            ensure!(
                ids.insert(key)
                    && task["channel_id"] == ch
                    && digest(&task["binding_digest"])
                    && digest(&task["task_ref"])
                    && refs.insert(&task["task_ref"]),
                "invalid or duplicate task"
            );
            ordered.push(json!({"task_id":key,"channel_id":ch,"binding_digest":task["binding_digest"],"task_ref":task["task_ref"]}));
        }
        scopes.push(json!({"scope_channel":ch,"revision":row["revision"],"finish_digest":row["finish_digest"],"tasks":ordered}));
    }
    Ok(
        json!({"contract":snap["contract"],"controller_id":snap["controller_id"],"finish_policy":"keep","scopes":scopes}),
    )
}

pub fn report(api: &impl Backend, mut args: Value, cancel: bool) -> Result<Value> {
    id(&args["controller_id"])?;
    id(&args["operation_id"])?;
    if let Some(run) = args.get("run_id") {
        id(run)?;
    }
    if cancel {
        ensure!(
            args["confirm_cancel"] == true,
            "explicit cancellation required"
        );
        args.as_object_mut().unwrap().remove("confirm_cancel");
    }
    args["action"] = json!(if cancel { "cancel" } else { "receipt" });
    let response = api.call(TOOL, args.clone())?;
    receipt(&response, &args)
}

pub fn receipt(r: &Value, key: &Value) -> Result<Value> {
    ensure!(
        r["controller_id"] == key["controller_id"]
            && r["operation_id"] == key["operation_id"]
            && r.get("run_id").is_some()
            && key.get("run_id").is_none_or(|v| v == &r["run_id"]),
        "receipt identity mismatch"
    );
    let run = !r["run_id"].is_null();
    if run {
        id(&r["run_id"])?;
    }
    let flag = |k: &str| r[k].as_bool().context("missing receipt flag");
    let (done, running, never) = (
        flag("terminal")?,
        flag("is_running")?,
        flag("never_dispatched")?,
    );
    let stage = r["dispatch_stage"]
        .as_str()
        .context("missing dispatch stage")?;
    let status = r["status"].as_str().context("missing status")?;
    let valid_stage = if never {
        stage == "not_dispatched"
    } else if done {
        stage == "agent_terminal"
    } else if running {
        stage == "agent_accepted"
    } else {
        matches!(stage, "reserved" | "send_unconfirmed" | "sent")
    };
    let valid = match status {
        "accepted" => run && !done && !never,
        "completed" => run && done && !never,
        "failed" => run && done,
        "cancelled" => done && (run || never),
        "conflict" | "rejected" => done && never && !run,
        "unknown" => !done && !running && !never && stage == "send_unconfirmed",
        _ => false,
    };
    ensure!(
        valid && valid_stage && !(done && running),
        "contradictory receipt; dispatch unknown"
    );
    Ok(
        json!({"controller_id":r["controller_id"],"operation_id":r["operation_id"],"run_id":r["run_id"],"status":status,"stage":stage,"terminal":done,"running":running,"never_dispatched":never,"rewards_verified":false}),
    )
}
