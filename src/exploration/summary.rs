use super::*;

pub fn reason(result: &Result<Value>) -> &'static str {
    match result {
        Err(e) => {
            let text = e.to_string();
            for (needle, code) in [
                ("release", "release_unknown"),
                ("capture", "capture_failed"),
                ("window", "window_changed"),
                ("stopped", "stopped"),
                ("budget", "budget"),
                ("timeout", "timeout"),
                ("screen", "unknown_screen"),
            ] {
                if text.contains(needle) {
                    return code;
                }
            }
            "tool_error"
        }
        Ok(out) => match out["reason"].as_str() {
            Some("confirmed") => "graph_terminal",
            Some("post_input_capture_failed") => "capture_failed",
            Some("timeout") => "timeout",
            Some("before_click" | "before_key") => "preview",
            Some("completed") => "ended_unverified",
            Some("stopped" | "stopped_by_user") => "stopped",
            Some("matched") => "matched",
            _ if out["handoff"] == true => "handoff",
            _ => "returned",
        },
    }
}
pub fn page(items: Vec<Value>, a: &Value) -> Result<Value> {
    let total = items.len();
    let off = number(a, "offset", 0, 0, total as u64)? as usize;
    let end = total.min(off + number(a, "limit", 8, 1, 32)? as usize);
    Ok(
        json!({"items":items[off..end],"total":total,"next_offset":(end<total).then_some(end),"input_authorized":false}),
    )
}
pub fn rows(dir: &Path, r: &Value, lo: u64, hi: u64) -> Result<Vec<Value>> {
    let mut out = vec![];
    for call in r["calls"].as_array().context("missing call list")? {
        let first = call["first"].as_u64().context("missing step")?;
        let n = call["count"].as_u64().context("missing count")?;
        if hi < first || lo >= first + n {
            continue;
        }
        if call["segment"].is_null() {
            out.push(json!({"step_id":first,"issue":"write_failure"}));
            continue;
        }
        let bytes = store::read(dir, &call["segment"])?;
        let mut last = 0;
        for line in bytes.split(|&b| b == b'\n').filter(|b| !b.is_empty()) {
            let mut v: Value = serde_json::from_slice(line)?;
            let sub = v["substep"].as_u64().context("invalid substep")?;
            ensure!(sub > last && sub <= n, "invalid order");
            last = sub;
            let step = first + sub - 1;
            if !(lo..=hi).contains(&step) {
                continue;
            }
            v["step_id"] = json!(step);
            v["call"] = call.clone();
            let issue = if call["lost"] != 0 {
                "gap"
            } else if call["failed"] == true {
                call["reason"].as_str().unwrap_or("failed")
            } else if v["action"]["kind"] == "observe" {
                ""
            } else if v["dispatched"] != true {
                "dispatch_unknown"
            } else if v["released"] != true || call["closed"] != true {
                "release_unknown"
            } else if v["screen_changed"] != true {
                "transition_unverified"
            } else {
                ""
            };
            let issue = json!(issue);
            v["issue"] = issue;
            out.push(v);
        }
        ensure!(last == n || call["lost"] != 0, "truncated evidence");
    }
    Ok(out)
}
pub fn review(dir: &Path, t: &Value, index: usize, a: &Value) -> Result<Value> {
    let r = &t["rounds"][index];
    let count = r["steps"].as_u64().context("invalid step count")?;
    if a["action"] == "step" {
        let id = number(a, "step_id", 0, 1, count)?;
        let radius = number(a, "radius", 0, 0, 4)?;
        let rows = rows(dir, r, id.saturating_sub(radius), id + radius)?;
        let notes = t["annotations"]
            .as_array()
            .context("invalid annotations")?
            .iter()
            .rev()
            .filter(|x| x["step_id"] == id && x["round_id"] == r["round_id"])
            .take(8)
            .collect::<Vec<_>>();
        return Ok(
            json!({"items":rows,"annotations":notes,"regions":t["regions"],"input_authorized":false}),
        );
    }
    let mut items = Vec::new();
    let mut confirmed = 0;
    let mut issues = 0;
    for v in rows(dir, r, 1, count)? {
        if v["issue"] != "" {
            issues += 1;
        } else {
            if v["dispatched"] == true {
                confirmed += 1;
            }
            if a["filter"] == "issues" {
                continue;
            }
        }
        items.push(json!({"step_id":v["step_id"],"source":v["source"],"kind":v["action"]["kind"],"node":v["node"],"issue":v["issue"],"reason":v["call"]["reason"],"changed":v["screen_changed"]}));
    }
    let previous = index.checked_sub(1).map(|i| &t["rounds"][i]);
    let mut v = page(items, a)?;
    let edges = r["coverage"]["edges"].as_array().map_or(0, Vec::len);
    let nodes = r["coverage"]["trace"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let preview = nodes.iter().take(8).collect::<Vec<_>>();
    let prev_count = previous.and_then(|p| p["steps"].as_u64());
    v["summary"] = json!({"round_id":r["round_id"],"state":r["state"],"goal":t["goal"],"goal_met":r["goal_met"],"outcome":r["outcome"],"reason":r["reason"],"pending":r["pending"],"lost":r["dropped"],"steps":count,"confirmed_transitions":confirmed,"issues":issues,
        "coverage":{"verified":r["coverage"]["verified"],"edge_count":edges,"nodes":preview,"truncated":nodes.len()>8,"terminal":r["coverage"]["terminal"]},
        "previous_steps":prev_count,"step_delta":prev_count.map(|p|count as i64-p as i64),"previous_result":previous.map(|p|&p["outcome"]),"best_observed":t["best_observed"],"next":if issues>0 || r["pending"]==true || r["state"]=="incomplete" || r["state"]=="blocked"{"verify_release_and_state_no_retry"}else{"review_contiguous_steps"}});
    Ok(v)
}
