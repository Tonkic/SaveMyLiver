//! Single controller submission for ordinary, observed, daily and reward-only requests.
use super::{Backend, ResolvedTask, claims, daily_update, patrol, require_idle};
use crate::bridges::yomori::{SubmitReceipt, parse_submit_receipt};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::path::Path;

pub(super) fn submit_start(api: &impl Backend, req: Value) -> Result<Value> {
    let reply = api
        .call("yomori_tasks", req)
        .context("dispatch unconfirmed; check script_run status")?;
    checked_reply(reply)
}

fn checked_reply(mut reply: Value) -> Result<Value> {
    match parse_submit_receipt(&reply) {
        SubmitReceipt::Rejected { .. } => bail!("start rejected; verify queue and release"),
        SubmitReceipt::Submitted { batch_id, .. } => {
            // Consumers use batchId. Never synthesize a started flag or use a run ID as a batch.
            for key in ["batchId", "batch_id"] {
                ensure!(
                    reply[key].is_null() || reply[key] == batch_id,
                    "dispatch unconfirmed; conflicting batch identifiers"
                );
            }
            reply["batchId"] = Value::String(batch_id);
            Ok(reply)
        }
        // Older controllers may return started without a batch. Do not fabricate one.
        SubmitReceipt::Unknown { .. }
            if reply["started"] == true
                && reply["batchId"].is_null()
                && reply["batch_id"].is_null() =>
        {
            Ok(reply)
        }
        SubmitReceipt::Unknown { .. } => bail!("dispatch unconfirmed; check script_run status"),
    }
}

// The caller owns the lane lock and has already checked the entry screen and resources.
pub(super) fn dispatch(
    api: &impl Backend,
    root: &Path,
    ch: &str,
    tasks: &[ResolvedTask],
    args: &Value,
    req: Value,
    marker: &Path,
) -> Result<Value> {
    ensure!(!root.join("STOP").try_exists()?, "stopped");
    claims::require_settled(root)?;
    daily_update::require_settled(root)?;
    if args["patrol"] == true {
        return patrol::observe_submission(api, root, ch, tasks, args, || submit_start(api, req));
    }
    patrol::require_clear(root, ch)?;
    require_idle(
        &api.call("yomori_status", json!({"log_lines":0}))?,
        Some(ch),
    )?;
    ensure!(!root.join("STOP").try_exists()?, "stopped");
    crate::dispatch::record_pending(
        marker,
        json!({"format":2,"kind":"script_start","channel_id":ch}),
    )?;
    let reply = submit_start(api, req)?;
    std::fs::remove_file(marker)
        .context("submitted; inspect pending script_start before retrying")?;
    Ok(reply)
}

#[test]
fn batch_aliases_never_imply_execution_or_override_conflicts() -> Result<()> {
    let accepted = checked_reply(json!({"accepted":true,"batch_id":"abcdef123456"}))?;
    assert_eq!(accepted["batchId"], "abcdef123456");
    assert!(accepted.get("started").is_none());
    assert!(checked_reply(json!({"started":true,"batch_id":"a","batchId":"b"})).is_err());
    assert!(checked_reply(json!({"started":true,"batch_id":""})).is_err());
    assert!(checked_reply(json!({"accepted":true,"run_id":"abc"})).is_err());
    assert!(checked_reply(json!({"started":true}))?["batchId"].is_null());
    Ok(())
}
