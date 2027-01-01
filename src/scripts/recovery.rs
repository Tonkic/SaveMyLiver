//! Guarded reward-only recovery for a locally reviewed script configuration.
//!
//! The MCP request carries task identity, never a file path or patch. The local
//! recipe is user-owned and pins the task digest, configuration hash and the
//! exact array fields that may be reduced to reward-only work.

use super::*;
use crate::{plugins, system_resources};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Path, PathBuf},
};

const RECIPE_FILE: &str = "local/reward_recovery.json";
const STATE_FILE: &str = "runs/reward-recovery.pending.json";
const MAX_CONFIG_BYTES: u64 = 4 * 1024 * 1024;

fn sha256(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn read_plain_file(path: &Path, max: u64) -> Result<Vec<u8>> {
    let meta = packs::plain(path)?;
    ensure!(meta.is_file() && meta.len() <= max, "invalid recovery file");
    Ok(fs::read(path)?)
}

fn recipe(root: &Path, args: &Value) -> Result<Value> {
    let bytes = read_plain_file(&root.join(RECIPE_FILE), 4 * 1024 * 1024)
        .context("missing local reward recovery recipe")?;
    let all: Value = serde_json::from_slice(&bytes).context("invalid reward recovery recipe")?;
    ensure!(
        all["format"] == 1,
        "unsupported reward recovery recipe format"
    );
    let digest = args["task_digest"]
        .as_str()
        .context("missing task_digest")?;
    let row = &all["recipes"][digest];
    ensure!(
        !row.is_null(),
        "no local reward recovery recipe for task digest"
    );
    ensure!(
        row["channel_id"] == args["channel_id"] && row["task_id"] == args["task"],
        "recovery recipe identity mismatch"
    );
    ensure!(
        row["config_sha256"]
            .as_str()
            .is_some_and(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())),
        "invalid recovery config hash"
    );
    ensure!(
        row["fields"].is_object() && !row["fields"].as_object().is_some_and(|m| m.is_empty()),
        "recovery recipe has no fields"
    );
    Ok(row.clone())
}

fn config_path(recipe: &Value) -> Result<PathBuf> {
    let path = PathBuf::from(
        recipe["config_path"]
            .as_str()
            .context("recovery recipe missing config_path")?,
    );
    ensure!(
        path.is_absolute() && !path.to_string_lossy().starts_with(r"\\"),
        "recovery config path must be a local absolute path"
    );
    ensure!(
        path.extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("json")),
        "recovery config must be JSON"
    );
    Ok(path)
}

fn reduced_config(original: &Value, fields: &Value) -> Result<Value> {
    let mut reduced = original.clone();
    let map = fields
        .as_object()
        .context("recovery fields must be an object")?;
    for (key, value) in map {
        ensure!(
            original[key].is_array() && value.is_array(),
            "recovery field '{key}' must replace an array"
        );
        reduced[key] = value.clone();
    }
    Ok(reduced)
}

fn pending_path(root: &Path) -> PathBuf {
    root.join(STATE_FILE)
}

pub(crate) fn restore_orphaned(root: &Path) -> Result<bool> {
    let state = pending_path(root);
    if !state.try_exists()? {
        return Ok(false);
    }
    let bytes = read_plain_file(&state, 1024 * 1024).context("invalid pending recovery state")?;
    let row: Value = serde_json::from_slice(&bytes).context("invalid pending recovery state")?;
    let target = PathBuf::from(
        row["config_path"]
            .as_str()
            .context("pending recovery missing config_path")?,
    );
    let backup = PathBuf::from(
        row["backup_path"]
            .as_str()
            .context("pending recovery missing backup_path")?,
    );
    let original = read_plain_file(&backup, MAX_CONFIG_BYTES)?;
    ensure!(
        sha256(&original) == row["config_sha256"],
        "pending recovery backup changed"
    );
    let current = read_plain_file(&target, MAX_CONFIG_BYTES)?;
    let current_hash = sha256(&current);
    if current_hash == row["config_sha256"] {
        fs::remove_file(backup)?;
        fs::remove_file(state)?;
        return Ok(true);
    }
    ensure!(
        current_hash == row["reduced_sha256"],
        "recovery config changed during execution; manual review required"
    );
    plugins::atomic(&target, &original)?;
    fs::remove_file(backup)?;
    fs::remove_file(state)?;
    Ok(true)
}

fn write_pending(
    root: &Path,
    target: &Path,
    backup: &Path,
    original_hash: &str,
    reduced_hash: &str,
) -> Result<()> {
    let state = pending_path(root);
    ensure!(!state.try_exists()?, "another reward recovery is pending");
    if let Some(parent) = state.parent() {
        fs::create_dir_all(parent)?;
    }
    plugins::atomic(
        &state,
        &serde_json::to_vec(&json!({
            "format": 1,
            "config_path": target,
            "backup_path": backup,
            "config_sha256": original_hash,
            "reduced_sha256": reduced_hash,
        }))?,
    )
}

fn run_evidence(api: &Local, args: &Value) -> Result<Value> {
    let evidence = crate::yomori::runs::snapshot(
        api,
        args["channel_id"].as_str().context("channel_id")?,
        args,
        false,
    )?;
    ensure!(
        evidence["terminal"] == true
            && evidence["channelId"] == args["channel_id"]
            && evidence["currentTaskId"] == args["task"],
        "original run is not terminal for this task"
    );
    ensure!(
        evidence["inputReleased"] == true && evidence["inputOwner"] != "script",
        "input release is not confirmed for reward recovery"
    );
    ensure!(
        evidence["state"] == "stopped"
            || evidence["taskState"] == "stopped"
            || evidence["state"] == "failed",
        "reward recovery only follows a failed or stopped run"
    );
    Ok(evidence)
}

pub(crate) fn run(args: &Value) -> Result<Value> {
    let root = packs::home()?;
    let full = access::is_full_access_in(&root)?;
    ensure!(
        full || args["confirm_input"] == true,
        "confirm_input: true required for reward recovery"
    );
    let channel = args["channel_id"].as_str().context("channel_id")?;
    let _recovery_lock = dispatch::dispatch_guard_for(&root, Some(channel))?;
    if restore_orphaned(&root)? {
        return Ok(json!({
            "action": "recover_rewards",
            "started": false,
            "reason": "orphaned_recovery_restored",
            "restored": true,
            "rewards_verified": false,
        }));
    }
    ensure!(!root.join("STOP").try_exists()?, "stopped");
    let guard = system_resources::Guard::from_args(args.get("resource_guard"))?;
    let resource = guard.check(system_resources::snapshot())?;
    ensure!(
        resource["guard_ok"] == true,
        "resource guard rejected reward recovery"
    );
    let api = Local::new()?;
    let proto = api.protocol()?;
    ensure!(proto.tasks, "Yomori yomori_tasks tool unavailable");
    let status = api.call("yomori_status", json!({"log_lines":0}))?;
    require_idle(&status, Some(channel))?;
    let evidence = run_evidence(&api, args)?;
    let list = api.call("yomori_tasks", json!({"action":"list","channel":channel}))?;
    let rows = assist::inventory(&list)?;
    let task = assist::verify(rows, args, channel)?;
    ensure!(task.task_id == args["task"], "reviewed task changed");
    let recipe = recipe(&root, args)?;
    let target = config_path(&recipe)?;
    let original = read_plain_file(&target, MAX_CONFIG_BYTES)?;
    let original_hash = sha256(&original);
    ensure!(
        recipe["config_sha256"] == original_hash,
        "recovery config changed since review"
    );
    let original_json: Value =
        serde_json::from_slice(&original).context("recovery config is not JSON")?;
    let reduced_json = reduced_config(&original_json, &recipe["fields"])?;
    let reduced_bytes = serde_json::to_vec_pretty(&reduced_json)?;
    ensure!(
        sha256(&reduced_bytes) != original_hash,
        "reward recovery patch makes no change"
    );
    let reduced_hash = sha256(&reduced_bytes);
    ensure!(
        reduced_hash != original_hash,
        "reward recovery patch makes no change"
    );
    let backup = root.join("runs").join(format!(
        "reward-recovery-{}.bak",
        uuid::Uuid::new_v4().simple()
    ));
    if let Some(parent) = backup.parent() {
        fs::create_dir_all(parent)?;
    }
    plugins::atomic(&backup, &original)?;
    write_pending(&root, &target, &backup, &original_hash, &reduced_hash)?;
    plugins::atomic(&target, &reduced_bytes)?;
    let mut start = json!({
        "action": "start",
        "channel_id": channel,
        "task": args["task"].clone(),
        "confirm_input": true,
        "auto_connect": false,
        "wait": true,
        "timeout_secs": args.get("timeout_secs").and_then(Value::as_u64).unwrap_or(300),
        "task_digest": args["task_digest"].clone(),
        "recovery_internal": true,
    });
    if let Some(post) = recipe.get("post_check") {
        start["post_check"] = post.clone();
    }
    let outcome = super::run(&start);
    let restore = restore_orphaned(&root);
    let mut out = match outcome {
        Ok(value) => value,
        Err(error) => {
            json!({"action":"recover_rewards","started":false,"reason":"reward_task_error","error":error.to_string()})
        }
    };
    out["action"] = json!("recover_rewards");
    out["resource_guard"] = resource;
    out["original_run"] = evidence;
    out["rewards_verified"] = json!(false);
    if let Err(error) = restore {
        out["restore_error"] = json!(error.to_string());
        out["restored"] = json!(false);
    } else {
        out["restored"] = json!(true);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reduction_only_changes_reviewed_array_fields() -> Result<()> {
        let original = json!({"reward":["all"],"other":["keep"],"flag":true});
        let reduced = reduced_config(&original, &json!({"reward":["claim"]}))?;
        assert_eq!(reduced["reward"], json!(["claim"]));
        assert_eq!(reduced["other"], json!(["keep"]));
        assert_eq!(reduced["flag"], true);
        assert!(reduced_config(&original, &json!({"flag":false})).is_err());
        Ok(())
    }
}
