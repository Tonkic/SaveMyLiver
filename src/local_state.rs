//! Read the current safety switches for a pinned root without opening a controller or clearing markers.
use crate::{dispatch, local_paths::access};
use anyhow::Result;
use serde_json::{Value, json};
use std::path::Path;

pub(crate) const DAILY: &str = "runs/rust-daily/pending.json";
pub(crate) const LEGACY: &str = "runs/daily/pending-scope.json";

pub(crate) fn snapshot(root: &Path, port: u16) -> Result<Value> {
    let access_mode = access::access_mode_in(root)?;
    let agent_only = access_mode == "full" && access::agent_only_in(root).unwrap_or(false);
    let stop = root.join("STOP").try_exists()?;
    let input_pending = dispatch::has_any_input_pending(root)?;
    let dialogue_choice = match (stop, input_pending, agent_only) {
        (true, _, _) => "stop",
        (_, true, _) => "verify_delivery",
        (_, _, true) => "goal_or_first",
        _ => "default",
    };
    Ok(json!({
        "access_mode": access_mode, "full_access": access_mode == "full",
        "agent_only": agent_only, "dialogue_choice": dialogue_choice,
        "yomori_port": port, "home": root.display().to_string(),
        "markers": {"stop": stop, "input_pending": input_pending,
            "daily_pending": root.join(DAILY).try_exists()?,
            "legacy_daily_pending": root.join(LEGACY).try_exists()?},
        "cleared": []
    }))
}
