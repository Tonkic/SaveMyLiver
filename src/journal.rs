//! Best-effort local evidence. No model, controller, notifications or replay.
use anyhow::Result;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{path::Path, time::Instant};
pub(crate) mod live;
mod store;
#[cfg(test)]
mod tests;

fn hash(s: &str) -> String {
    format!("{:x}", Sha256::digest(s.as_bytes()))
}

fn label(v: &Value) -> Option<&str> {
    v.as_str().filter(|s| {
        (1..=128).contains(&s.len())
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_-:.".contains(&b))
    })
}

fn save(root: Option<&Path>, row: &Value) {
    if root.is_none_or(|r| store::append(r, row).is_err()) {
        eprintln!("local journal unavailable; verify operation status separately");
    }
}

pub(crate) struct Call {
    row: Value,
    begin: bool,
}

impl Call {
    pub(crate) fn new(
        tool: &str,
        args: &Value,
        group: Option<&str>,
        start_ms: u128,
    ) -> Option<Self> {
        let begin = match tool {
            "game_view" | "game_observe" | "game_wait" | "event_watch" => false,
            "game_input" | "game_align" | "game_navigate" | "event_execute" => true,
            "script_run" | "script_patrol" | "script_recover" => !matches!(
                args["action"].as_str(),
                Some("status" | "check" | "experience")
            ),
            _ => return None,
        };
        let mut row = json!({"schema":1,"id":uuid::Uuid::new_v4().to_string(),"start_ms":start_ms,
            "tool":tool,"phase":"begin","version":env!("CARGO_PKG_VERSION")});
        if let Some(g) = group {
            row["group"] = json!(hash(g));
        }
        for key in ["channel_id", "channel", "target", "process_exe", "task"] {
            if let Some(s) = args[key].as_str() {
                row[key] = json!(hash(s));
            }
        }
        if tool.starts_with("script_") {
            row["action"] = json!(label(&args["action"]).unwrap_or("start"));
        }
        if let Some(tasks) = args["tasks"].as_array() {
            row["task_ids"] = json!(
                tasks
                    .iter()
                    .filter_map(|t| t.as_str().map(hash))
                    .take(16)
                    .collect::<Vec<_>>()
            );
        }
        if let Some(pack) = label(&args["pack"]) {
            row["pack"] = json!(pack);
        }
        for key in ["task_digest", "digest"] {
            if crate::queue::digest(&args[key]) {
                row[key] = args[key].clone();
            }
        }
        Some(Self { row, begin })
    }

    pub(crate) fn capture(
        mut self,
        root: Option<&Path>,
        work: impl FnOnce() -> Result<Value>,
    ) -> Result<Value> {
        if self.begin {
            save(root, &self.row);
        }
        let start = Instant::now();
        let result = work();
        self.row["elapsed_us"] = json!(start.elapsed().as_micros());
        self.row["phase"] = json!("end");
        match &result {
            Ok(reply) => project(&mut self.row, reply),
            Err(_) => self.row["code"] = json!("tool_error"),
        }
        save(root, &self.row);
        result
    }
}

fn project(row: &mut Value, v: &Value) {
    // No arbitrary objects or free-form errors, even for post-dispatch failures.
    for key in [
        "frames",
        "checks",
        "input_dispatched",
        "input_handed_off",
        "click_dispatched",
        "handoff",
        "progress_confirmed",
        "matched",
        "stopped",
        "queue_idle",
        "stop_script_only_applied",
        "post_check_ok",
        "screen_changed",
        "attempts",
        "last_progress",
        "seen_running",
    ] {
        if v[key].is_u64() || v[key].is_boolean() {
            row[key] = v[key].clone();
        }
    }
    for key in ["input_stage", "run_id"] {
        if let Some(s) = label(&v[key]) {
            row[key] = json!(s);
        }
    }
    for key in ["target", "channel_id", "process_exe", "task"] {
        if let Some(s) = v[key].as_str() {
            row[key] = json!(hash(s));
        }
    }
    if let Some(tasks) = v["started_tasks"].as_array() {
        row["task_ids"] = json!(
            tasks
                .iter()
                .filter_map(|t| t["task_id"].as_str().map(hash))
                .take(16)
                .collect::<Vec<_>>()
        );
    }
    for key in ["trace", "results", "dispatched_actions"] {
        if let Some(items) = v[key].as_array() {
            row[key] = json!(items.len());
        }
    }
    if let Some(items) = v["results"].as_array() {
        row["operations"] = json!(
            items
                .iter()
                .filter_map(|r| label(&r["type"]))
                .take(64)
                .collect::<Vec<_>>()
        );
    }
    if let Some(s) = label(&v["diagnosis"]["failed_phase"]) {
        row["failed_phase"] = json!(s);
    }
    row["code"] = json!(
        label(&v["diagnosis"]["code"])
            .or_else(|| label(&v["reason"]))
            .unwrap_or(if v["handoff"] == true {
                "handoff"
            } else {
                "returned"
            })
    );
    if let Some(actions) = v["actions"].as_array() {
        let tail = actions.iter().rev().take(5).rev().map(|a| json!({"node":label(&a["node"]),
            "skill":label(&a["skill"]),"ms":a["elapsed_ms"].as_u64(),"to":label(&a["transition"]["to"])})).collect::<Vec<_>>();
        if let Some(last) = tail.last() {
            row["last_node"] = last["node"].clone();
        }
        row["actions"] = json!(tail);
    }
    let t = &v["transition"];
    if let Some(nodes) = t["target"]["expected"].as_array() {
        row["expected"] = json!(nodes.iter().filter_map(label).take(8).collect::<Vec<_>>());
        row["transition"] = json!({"state":label(&t["state"]),"to":label(&t["to"]),"old_frames":t["old_frames"].as_u64(),
            "unknown_frames":t["transient_frames"].as_u64(),"elapsed_ms":t["elapsed_ms"].as_u64(),"limit_ms":t["limit_ms"].as_u64()});
    }
    if let Some(events) = v["timeline"].as_array() {
        row["input_acks"] = json!(
            events
                .iter()
                .filter(|e| e["kind"] == "input" && e["data"]["ok"] == true)
                .count()
        );
        row["release_acks"] = json!(
            events
                .iter()
                .filter(|e| e["kind"] == "receipt" && e["data"]["released"] == true)
                .count()
        );
    }
}

// Worker evidence is independent of the lifetime of the calling MCP process.
pub(crate) fn patrol(root: &Path, summary: &Value, seconds: u64) {
    let mut row = json!({"schema":1,"tool":"patrol_worker","phase":"end","start_ms":seconds.saturating_mul(1000)});
    project(&mut row, summary);
    save(Some(root), &row);
}

pub(crate) fn archive(root: &Path, run: &Value) {
    let mut row = json!({"schema":1,"phase":"run","version":env!("CARGO_PKG_VERSION"),
        "tool":label(&run["mode"]),"run_id":label(&run["id"]),"pack":label(&run["pack"]),
        "digest":label(&run["digest"]),"start_ms":run["started_ms"].as_u64(),
        "elapsed_ms":run["elapsed_ms"].as_u64(),"last_confirmed":label(&run["node"])});
    project(&mut row, run);
    for phase in [
        "input",
        "capture",
        "recognition",
        "confirmation",
        "post_capture",
    ] {
        if let Some(us) = run["timings_us"][phase].as_u64() {
            row["timings_us"][phase] = json!(us);
        }
    }
    save(Some(root), &row);
}

fn suggestion(row: &Value, repeated: bool) -> &'static str {
    if row["tool"] == "script_run" && row["queue_idle"] == false {
        return "verify_release_and_state";
    }
    match row["code"].as_str().unwrap_or_default() {
        "release_uncertain"
        | "delivery_unconfirmed"
        | "post_input_capture_failed"
        | "capture_failed"
        | "tool_error"
        | "start_unconfirmed"
        | "dispatch_unconfirmed"
        | "queue_unknown"
        | "queue_abnormal"
        | "watch_unavailable"
        | "observation_gap" => "verify_release_and_state",
        "terminal_confirmed" | "completed" | "ended_unverified" | "stop_watch_matched" => {
            "verify_game_result"
        }
        "after_click_handoff"
        | "after_key_handoff"
        | "changed_unconfirmed"
        | "source_still_visible" => "observe_next_screen",
        "preview" | "cancelled" | "stopped_by_user" => "review_current_state",
        _ if repeated => "review_repeated_stop",
        "source_timeout" => "check_original_screen",
        "confirmation_timeout" | "unknown_screen" => "identify_current_screen",
        _ => "review_current_state",
    }
}

pub(crate) fn recall(root: &Path, scope: &str, id: &str) -> Result<Value> {
    let mut pending = std::collections::BTreeSet::new();
    let group = hash(id);
    let mut recent: Vec<(Value, Value)> = Vec::new();
    store::visit(root, |row| {
        let selected = match scope {
            "activity" => row["group"] == group,
            "task" => {
                row["task"] == group
                    || row["task_ids"]
                        .as_array()
                        .is_some_and(|ids| ids.iter().any(|task| task == &group))
            }
            "pack" => row["phase"] == "run" && row["pack"] == id,
            _ => false,
        };
        if !selected {
            return;
        }
        if let Some(call) = label(&row["id"]) {
            if row["phase"] == "begin" {
                pending.insert(call.to_owned());
                return;
            }
            if row["phase"] == "end" {
                pending.remove(call);
            }
        }
        if !matches!(row["phase"].as_str(), Some("end" | "run"))
            || matches!(
                row["code"].as_str(),
                Some("returned" | "matched" | "preview")
            )
        {
            return;
        }
        let key = json!([
            row["version"],
            row["tool"],
            row["channel_id"],
            row["channel"],
            row["process_exe"],
            row["target"],
            row["task"],
            row["task_ids"],
            row["task_digest"],
            row["pack"],
            row["digest"],
            row["action"],
            row["last_node"],
            row["last_confirmed"],
            row["queue_idle"],
            row["code"],
            row["expected"]
        ]);
        let count = recent
            .iter()
            .position(|(k, _)| *k == key)
            .and_then(|i| recent.remove(i).1["occurrences"].as_u64())
            .unwrap_or(0)
            + 1;
        let mut short = json!({"occurrences":count,"next":suggestion(&row,count>1),"at":row["start_ms"].as_u64()});
        for k in [
            "tool",
            "pack",
            "run_id",
            "code",
            "last_node",
            "last_confirmed",
        ] {
            if let Some(s) = label(&row[k]) {
                short[k] = json!(s);
            }
        }
        if let Some(nodes) = row["expected"].as_array() {
            short["expected"] = json!(nodes.iter().filter_map(label).take(2).collect::<Vec<_>>());
        }
        recent.insert(0, (key, short));
        recent.truncate(3);
    })?;
    Ok(
        json!({"input_authorized":false,"auto_retry":false,"unpaired_starts":pending.len(),"recent":recent.into_iter().map(|(_,v)| v).collect::<Vec<_>>()}),
    )
}
