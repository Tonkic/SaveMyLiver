//! Bounded, read-only observation of the exact native batch. No stop or resubmission.
use anyhow::{Result, ensure};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

pub(super) fn wait(seconds: u64, mut read: impl FnMut() -> Result<Value>) -> Result<Value> {
    let deadline = Instant::now() + Duration::from_secs(seconds);
    let first = read()?;
    let mut current = first.clone();
    loop {
        let reason = reason(&first, &current, Instant::now() >= deadline)?;
        if let Some(reason) = reason {
            current["watch_reason"] = json!(reason);
            current["stop_requested"] = json!(false);
            current["rewards_verified"] = json!(false);
            return Ok(current);
        }
        std::thread::sleep(
            deadline
                .saturating_duration_since(Instant::now())
                .min(Duration::from_secs(1)),
        );
        if Instant::now() < deadline {
            current = read()?;
        }
    }
}
fn reason(first: &Value, now: &Value, expired: bool) -> Result<Option<&'static str>> {
    ensure!(
        first["session"] == now["session"]
            && first["batch_id"] == now["batch_id"]
            && first["total"] == now["total"],
        "batch identity changed"
    );
    let start = first["position"].as_u64().unwrap_or(0);
    let pos = now["position"].as_u64().unwrap_or(0);
    ensure!(
        start > 0 && pos >= start && (start == pos) == (first["run_id"] == now["run_id"]),
        "inconsistent batch progress"
    );
    if expired {
        return Ok(Some("timeout"));
    }
    Ok(match now["state"].as_str() {
        Some("ended" | "stopped" | "failed" | "blocked") if now["release"] == "verified" => {
            Some("terminal")
        }
        Some("awaiting_release") => Some("review_release"),
        Some("stopping") => Some("stopping"),
        Some("running") if pos > start => Some("advanced"),
        Some("running") => None,
        _ => anyhow::bail!("unknown native batch state"),
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn watch_never_stops_or_changes_owners() -> Result<()> {
        let first = json!({"session":"a","batch_id":"b","position":1,"total":2,"run_id":"one","state":"running","release":"held"});
        assert_eq!(reason(&first, &first, true)?, Some("timeout"));
        let mut next = first.clone();
        next["position"] = json!(2);
        assert!(reason(&first, &next, false).is_err());
        next["run_id"] = json!("two");
        assert_eq!(reason(&first, &next, false)?, Some("advanced"));
        next["session"] = json!("other");
        assert!(reason(&first, &next, false).is_err());
        let mut pending = first;
        pending["state"] = json!("awaiting_release");
        let mut calls = 0;
        let out = wait(2, || {
            calls += 1;
            Ok(pending.clone())
        })?;
        assert_eq!(calls, 1);
        assert_eq!(out["watch_reason"], "review_release");
        assert_eq!(out["stop_requested"], false);
        Ok(())
    }
}
