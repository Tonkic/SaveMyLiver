//! Current run evidence. No proposal lookup, capture, dispatch or execution.
use crate::{local_paths, queue};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

pub(crate) fn file(target: &str) -> Result<PathBuf> {
    ensure!(queue::token(target), "invalid target");
    let dir = local_paths::home()?.join("runs").join("monitor");
    fs::create_dir_all(&dir)?;
    ensure!(
        local_paths::plain(&dir)?.is_dir(),
        "invalid monitor directory"
    );
    Ok(dir.join(format!("{}.json", local_paths::hash(target.as_bytes()))))
}
pub(crate) fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}
// A repair and a continuation must not both claim the last handoff.
pub(crate) fn decision_lock(target: &str) -> Result<fs::File> {
    let lock = fs::File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(file(target)?.with_extension("decision.lock"))?;
    lock.try_lock()
        .context("another handoff decision is in progress")?;
    Ok(lock)
}
pub(crate) fn cancel_file(path: &Path, record: &Value) -> Result<PathBuf> {
    let id = uuid::Uuid::parse_str(record["id"].as_str().context("missing run id")?)?;
    Ok(path.with_file_name(format!("{id}.cancel")))
}

pub(crate) fn read(target: &str) -> Result<Value> {
    read_at(&file(target)?, target, now())
}
fn read_at(path: &Path, target: &str, at: u64) -> Result<Value> {
    if !path.try_exists()? {
        return Ok(Value::Null);
    }
    let m = local_paths::plain(path)?;
    ensure!(m.is_file() && m.len() < 1048576, "invalid run record");
    let mut v: Value = serde_json::from_slice(&fs::read(path)?)?;
    ensure!(v["target"] == target, "record mismatch");
    if v["state"] == "running" && at.saturating_sub(v["updated_ms"].as_u64().unwrap_or(0)) > 15000 {
        v["state"] = json!("stale");
    } else if v["state"] == "running" && v["can_cancel"] == true {
        v["stopping"] = json!(cancel_file(path, &v)?.try_exists()?);
    }
    Ok(v)
}

#[test]
fn evidence_is_target_bound_and_never_mutates_history() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("run.json");
    assert!(read_at(&path, "a", 0)?.is_null());
    let record = json!({"state":"running","target":"a","can_cancel":true,"id":uuid::Uuid::new_v4().to_string(),"updated_ms":10});
    fs::write(&path, serde_json::to_vec(&record)?)?;
    assert!(read_at(&path, "b", 10).is_err());
    assert_eq!(read_at(&path, "a", 15010)?["stopping"], false);
    fs::write(cancel_file(&path, &record)?, b"")?;
    assert_eq!(read_at(&path, "a", 15010)?["stopping"], true);
    assert_eq!(read_at(&path, "a", 15011)?["state"], "stale");
    assert_eq!(serde_json::from_slice::<Value>(&fs::read(path)?)?, record);
    Ok(())
}
