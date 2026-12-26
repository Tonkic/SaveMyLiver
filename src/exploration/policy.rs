use super::*;
pub fn validate(args: &Value) -> Result<&str> {
    let action = args["action"].as_str().context("missing action")?;
    let keys = match action {
        "help" => "",
        "list" => "offset limit",
        "status" => "exploration_id",
        "delete" => "exploration_id confirm_delete",
        "start" => {
            "target channel_id process_exe confirm_record scope goal limits regions retention_days capacity_mib risk"
        }
        "begin_round" => {
            "exploration_id target channel_id process_exe confirm_record parent_version"
        }
        "draft" => "exploration_id round_id range",
        "stage" => {
            "exploration_id round_id draft_digest graphs pack parent_version base_pack base_digest expected_revision reason"
        }
        "promote" => "exploration_id version_digest version",
        "versions" => "exploration_id offset limit",
        "compare" => "exploration_id left right",
        "checkout" => "exploration_id version_digest expected_revision",
        "end_round" | "stop" => "exploration_id round_id",
        "summary" => "exploration_id round_id filter offset limit",
        "step" => "exploration_id round_id step_id radius",
        "annotate" => "exploration_id round_id step_id purpose related_step",
        _ => anyhow::bail!("unsupported exploration action"),
    };
    ensure!(
        args.as_object()
            .context("expected object")?
            .keys()
            .all(|k| k == "action" || keys.split_whitespace().any(|a| k == a)),
        "unexpected exploration option"
    );
    if matches!(action, "start" | "begin_round") {
        ensure!(
            args["confirm_record"] == true
                && ((args["target"].is_string()
                    && !args["channel_id"].is_string()
                    && !args["process_exe"].is_string())
                    || (args["channel_id"].is_string()
                        && args["process_exe"].is_string()
                        && args["target"].is_null())),
            "explicit recording consent and one game window required"
        );
    }
    if action == "delete" {
        ensure!(args["confirm_delete"] == true, "confirm deletion");
    }
    if action == "annotate" {
        ensure!(
            matches!(
                args["purpose"].as_str(),
                Some(
                    "advance"
                        | "retry"
                        | "recovery"
                        | "invalid"
                        | "loading"
                        | "mechanic"
                        | "verify_anchor"
                        | "optimize_timing"
                )
            ),
            "invalid purpose"
        );
    }
    if action == "summary" {
        ensure!(
            args.get("filter").is_none_or(|v| v == "issues"),
            "invalid filter"
        );
    }
    Ok(action)
}
pub fn new_task(a: &Value) -> Result<Value> {
    let scope = &a["scope"];
    let fields = ["game", "rules", "stage", "difficulty"];
    ensure!(
        scope.as_object().is_some_and(|o| o.len() == fields.len())
            && fields.iter().all(|k| crate::queue::id(&scope[*k]).is_ok()),
        "scope requires four non-private codes"
    );
    let goal = &a["goal"];
    ensure!(
        goal.as_object().is_some_and(|o| o.keys().all(|k| matches!(
            k.as_str(),
            "metric" | "condition" | "sha256" | "threshold" | "levels"
        ))) && crate::queue::id(&goal["condition"]).is_ok()
            && matches!(
                goal["metric"].as_str(),
                Some("stage_reached" | "elapsed_ms" | "actions" | "rating")
            )
            && goal.get("sha256").is_none_or(crate::queue::digest)
            && goal.get("threshold").is_none_or(Value::is_u64),
        "invalid goal"
    );
    let limits = &a["limits"];
    let mut checked = json!({});
    ensure!(
        limits.as_object().is_some_and(|o| o.len() == 6),
        "six explicit limits required"
    );
    for (k, min, max) in [
        ("rounds", 1, 64),
        ("seconds", 1, 86400),
        ("actions", 1, 4096),
        ("failures", 1, 64),
        ("no_progress_rounds", 1, 64),
        ("resource_units", 0, 0),
    ] {
        ensure!(limits.get(k).is_some(), "missing limit");
        checked[k] = json!(number(limits, k, 0, min, max)?);
    }
    let regions: Vec<ev::Region> = serde_json::from_value(a["regions"].clone())
        .map_err(|_| anyhow::anyhow!("invalid regions"))?;
    ensure!(
        (1..=8).contains(&regions.len())
            && regions.iter().all(|&[x, y, w, h]| x <= 8192
                && y <= 8192
                && (8..=512).contains(&w)
                && (8..=512).contains(&h)),
        "invalid regions"
    );
    rating::validate(goal, &regions)?;
    let risk = a.get("risk").and_then(Value::as_str).unwrap_or("unknown");
    ensure!(
        matches!(risk, "unknown" | "no_cost"),
        "only non-consuming exploration is supported"
    );
    let created = now()?;
    Ok(
        json!({"schema":1,"exploration_id":uuid::Uuid::new_v4().to_string(),"revision":0,"scope":scope,"goal":goal,"limits":checked,"regions":regions,"risk":risk,"created":created,"expires":created+number(a,"retention_days",14,1,90)?*86400,"capacity_mib":number(a,"capacity_mib",64,1,128)?,"rounds":[],"spent":0,"failures":0,"stalled":0,"annotations":[]}),
    )
}
pub fn remaining(t: &Value) -> Result<(u64, u64)> {
    let l = &t["limits"];
    let n = |o: &Value, k: &str| o[k].as_u64().context("invalid budget");
    let start = n(t, "created")?;
    let time = now()?;
    let left = n(l, "seconds")?.saturating_sub(time.checked_sub(start).context("clock changed")?);
    let remaining = n(l, "actions")?.saturating_sub(n(t, "spent")?);
    ensure!(
        time < n(t, "expires")?
            && left > 0
            && remaining > 0
            && n(t, "failures")? < n(l, "failures")?
            && n(t, "stalled")? < n(l, "no_progress_rounds")?
            && t["stopped"] != true,
        "exploration stopped or budget exhausted"
    );
    Ok((left, remaining))
}
pub fn allowed(name: &str, a: &Value) -> bool {
    if a["force"] == true
        || a["ignore_loop"] == true
        || a["allow_busy_queue"] == true
        || a["auto_connect"] == true
    {
        return false;
    }
    if name == "game_input" {
        let allowed = |v: &Value| match v["type"].as_str() {
            Some("key") => v["key"].as_str().is_some_and(ev::safe_key),
            Some("chord") => v["keys"]
                .as_array()
                .is_some_and(|keys| keys.iter().all(|k| k.as_str().is_some_and(ev::safe_key))),
            Some("click" | "move" | "drag" | "move_relative" | "wait" | "wheel") => true,
            _ => false,
        };
        return match (a.get("action"), a["actions"].as_array()) {
            (Some(v), None) => allowed(v),
            (None, Some(v)) => v.iter().all(allowed),
            _ => false,
        };
    }
    matches!(
        name,
        "event_watch"
            | "event_execute"
            | "event_record"
            | "game_observe"
            | "game_view"
            | "game_wait"
            | "game_align"
            | "game_navigate"
            | "script_run"
            | "script_patrol"
    )
}
