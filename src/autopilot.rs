use crate::yomori::Backend;
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{thread, time::Duration};
use uuid::Uuid;

fn resolve_channels(api: &impl Backend, args: &Value) -> Result<Vec<String>> {
    let status = api.call("yomori_status", json!({"log_lines":0}))?;
    let status_rows = status["channels"]
        .as_array()
        .context("missing Yomori channels")?;
    if let Some(value) = args.get("channels") {
        let rows = value.as_array().context("channels must be an array")?;
        ensure!(
            (1..=16).contains(&rows.len()),
            "one to sixteen channels required"
        );
        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            let raw = row.as_str().context("channel id must be a string")?;
            ensure!(!raw.is_empty() && raw.len() <= 128, "invalid channel id");
            let resolved = if status_rows.iter().any(|c| c["id"].as_str() == Some(raw)) {
                raw.to_owned()
            } else {
                let matches: Vec<_> = status_rows
                    .iter()
                    .filter(|c| {
                        c["name"]
                            .as_str()
                            .is_some_and(|n| n.eq_ignore_ascii_case(raw))
                            || c["user"]
                                .as_str()
                                .is_some_and(|u| u.eq_ignore_ascii_case(raw))
                    })
                    .collect();
                if matches.len() == 1 {
                    matches[0]["id"].as_str().unwrap_or(raw).to_owned()
                } else {
                    raw.to_owned()
                }
            };
            ensure!(
                !out.iter().any(|existing| existing == &resolved),
                "duplicate channel"
            );
            out.push(resolved);
        }
        return Ok(out);
    }
    let mut out = vec![];
    for row in status_rows {
        if let Some(id) = row["id"].as_str()
            && !id.is_empty()
            && id.len() <= 128
            && !out.iter().any(|existing| existing == id)
        {
            out.push(id.to_owned());
            if out.len() == 16 {
                break;
            }
        }
    }
    ensure!(!out.is_empty(), "no configured Yomori channels");
    Ok(out)
}

fn recovery(
    api: &impl Backend,
    channel: &str,
    confirm: bool,
    allow_unavailable: bool,
) -> Result<Value> {
    let listed = match api.call(
        "yomori_conditional_queue",
        json!({"action":"recovery_list"}),
    ) {
        Ok(v) => v,
        Err(_) if allow_unavailable => return Ok(json!([])),
        Err(e) => return Err(e),
    };
    let operations = listed["operations"].as_array().cloned().unwrap_or_default();
    let mut rows = vec![];
    for operation in operations {
        let inspected = api.call(
            "yomori_conditional_queue",
            json!({
                "action":"recovery_inspect",
                "controller_id":operation["controller_id"],
                "operation_id":operation["operation_id"],
                "run_id":operation["run_id"]
            }),
        )?;
        if inspected["channel_id"] == channel
            && confirm
            && inspected["can_resolve"] == true
            && inspected["confirmation"].is_string()
        {
            let outcome = inspected["allowed_outcomes"]
                .as_array()
                .and_then(|v| v.iter().find(|x| *x == "outcome_unknown"))
                .and_then(Value::as_str)
                .unwrap_or("outcome_unknown");
            let reason = if outcome == "outcome_unknown" {
                "terminal_evidence_lost"
            } else {
                "dispatch_interrupted"
            };
            let resolved = api.call(
                "yomori_conditional_queue",
                json!({
                    "action":"recovery_resolve",
                    "controller_id":inspected["controller_id"],
                    "operation_id":inspected["operation_id"],
                    "run_id":inspected["run_id"],
                    "expected_revision":inspected["revision"],
                    "confirmation":inspected["confirmation"],
                    "confirm_resolution":true,
                    "outcome":outcome,
                    "reason_code":reason
                }),
            )?;
            rows.push(json!({"inspect":inspected,"resolved":resolved}));
        } else if inspected["channel_id"] == channel {
            rows.push(json!({"inspect":inspected,"resolved":false}));
        }
    }
    Ok(json!(rows))
}

fn task_inventory(api: &impl Backend, channel: &str) -> Result<Value> {
    let tasks = api.call("yomori_tasks", json!({"channel":channel,"view":"full"}))?;
    let scripts = api
        .call(
            "yomori_scripts",
            json!({"action":"installed","channelId":channel}),
        )
        .unwrap_or_else(|_| json!({"tasks":[]}));
    let rows = scripts["tasks"].as_array().cloned().unwrap_or_default();
    let inventory: Vec<_> = rows
        .into_iter()
        .filter(|row| row["channelId"] == channel)
        .map(|row| {
            let configured = row["projectId"].is_string()
                && row["presetId"].is_string()
                && !row["presetId"].as_str().unwrap_or_default().is_empty();
            json!({
                "task_id":row["taskId"],
                "task_ref":row["taskRef"],
                "name":row["name"],
                "enabled":row["enabled"],
                "kind":row["type"],
                "project_id":row["projectId"],
                "preset_id":row["presetId"],
                "configured":configured,
                "diagnosis":if configured {"runnable_configuration_present"} else {"wrapper_or_missing_configuration"}
            })
        })
        .collect();
    Ok(json!({"tasks":tasks,"installed":scripts,"inventory":inventory}))
}

pub(crate) fn selected_task_ids(inventory: &Value) -> Vec<String> {
    inventory["inventory"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|row| row["enabled"] == true)
        .filter_map(|row| row["task_id"].as_str().map(str::to_owned))
        .collect()
}

fn direct_start(api: &impl Backend, channel: &str, explicit_tasks: Option<&[String]>) -> Value {
    let mut req = json!({"action":"start","channel":channel});
    if let Some(tasks) = explicit_tasks
        && !tasks.is_empty()
    {
        req["tasks"] = json!(tasks);
    }
    match api.call("yomori_tasks", req) {
        Ok(reply) => json!({
            "start_method": "direct_tasks",
            "started": true,
            "start": reply,
            "diagnosis": "direct_tasks_dispatched"
        }),
        Err(error) => json!({
            "start_method": "direct_tasks",
            "started": false,
            "start": null,
            "error": error.to_string(),
            "diagnosis": "direct_tasks_failed"
        }),
    }
}

fn conditional_start(
    api: &impl Backend,
    channel: &str,
    task_ids: &[String],
    explicit_tasks: Option<&[String]>,
    fallback_direct: bool,
) -> Result<Value> {
    if task_ids.is_empty() && explicit_tasks.is_none_or(<[String]>::is_empty) {
        if fallback_direct {
            return Ok(direct_start(api, channel, explicit_tasks));
        }
        anyhow::bail!("no enabled script tasks");
    }
    let selected = explicit_tasks.filter(|t| !t.is_empty()).unwrap_or(task_ids);
    let snapshot = match api.call(
        "yomori_conditional_queue",
        json!({
            "action":"snapshot_selected",
            "scope_channel":channel,
            "task_ids":selected
        }),
    ) {
        Ok(snap) => snap,
        Err(error) if fallback_direct => {
            let mut out = direct_start(api, channel, explicit_tasks);
            out["conditional_error"] = json!(error.to_string());
            return Ok(out);
        }
        Err(error) => return Err(error),
    };
    if snapshot["executable"] != true {
        let blockers = snapshot["blockers"].as_array().cloned().unwrap_or_default();
        let has = |code: &str| blockers.iter().any(|row| row["code"] == code);
        let diagnosis = if has("unresolved_operation") {
            "conditional_queue_blocked_by_unresolved_operation"
        } else if has("uu_fix_pending") || has("uu_fix_running") {
            "conditional_queue_waiting_for_uu_fix"
        } else {
            "conditional_queue_not_executable"
        };
        return Ok(json!({
            "start_method": "conditional_queue",
            "snapshot":snapshot,
            "started":false,
            "start":null,
            "diagnosis":diagnosis
        }));
    }

    let controller_id = snapshot["controller_id"]
        .as_str()
        .context("conditional snapshot missing controller_id")?;
    let operation_id = Uuid::new_v4().simple().to_string();
    let start = api.call(
        "yomori_conditional_queue",
        json!({
            "action":"start_selected",
            "controller_id":controller_id,
            "operation_id":operation_id,
            "contract":snapshot["contract"],
            "revision":snapshot["revision"],
            "finish_digest":snapshot["finish_digest"],
            "tasks":snapshot["tasks"],
            "scope_channel":channel
        }),
    )?;
    Ok(json!({
        "start_method": "conditional_queue",
        "snapshot":snapshot,
        "started":start["terminal"] != true && start["status"] != "failed",
        "start":start,
        "operation_id":operation_id,
        "diagnosis":"conditional_queue_dispatched"
    }))
}

pub(crate) fn diagnosis(final_queue: &Value, started: bool) -> &'static str {
    if started
        && final_queue["isRunning"] == false
        && final_queue["progress"] == "0 / 0"
        && final_queue["hasAbnormal"] != true
    {
        "started_without_queue_progress"
    } else if final_queue["hasAbnormal"] == true {
        "queue_abnormal"
    } else if final_queue["isRunning"] == true {
        "queue_still_running"
    } else {
        "queue_idle_without_verified_completion"
    }
}

pub(crate) fn run_with_mode(api: &impl Backend, args: &Value, full: bool) -> Result<Value> {
    let scope_ok = match args.get("confirm_scope") {
        Some(v) => v == &json!(true),
        None => full,
    };
    ensure!(scope_ok, "confirm scope");
    let channels = resolve_channels(api, args)?;
    let wait = args["wait_seconds"].as_u64().unwrap_or(30).min(300);
    let auto_start = args.get("auto_start").is_none_or(|v| v == true);
    let continue_on_unknown = args.get("continue_on_unknown").is_none_or(|v| v == true);
    let confirm_recovery = match args.get("confirm_recovery") {
        Some(v) => v == &json!(true),
        None => full,
    };
    let fallback_direct = match args.get("fallback_direct_start") {
        Some(v) => v == &json!(true),
        None => full,
    };

    let explicit_tasks: Option<Vec<String>> = match args.get("tasks") {
        Some(v) => {
            let arr = v.as_array().context("tasks must be an array")?;
            let mut out = Vec::with_capacity(arr.len());
            for item in arr {
                let s = item.as_str().context("task selector must be a string")?;
                ensure!(!s.is_empty() && s.len() <= 128, "invalid task selector");
                out.push(s.to_owned());
            }
            Some(out)
        }
        None => None,
    };

    let initial_status = api.call("yomori_status", json!({"log_lines":0}))?;
    let mut connected = vec![];
    let mut reports = vec![];
    let mut any_started = false;
    for channel in &channels {
        let already_ready = initial_status["channels"]
            .as_array()
            .and_then(|rows| rows.iter().find(|row| row["id"] == *channel))
            .is_some_and(|row| {
                row["state"] == "Connected" && row["agentOnline"] == true && row["mcpReady"] == true
            });
        let connection = if already_ready {
            json!({"channel": channel, "reused": true})
        } else {
            api.call("yomori_connect", json!({"channel":channel}))?
        };
        let recovery = recovery(api, channel, confirm_recovery, fallback_direct)?;
        let inventory = task_inventory(api, channel)?;
        let unresolved = recovery
            .as_array()
            .is_some_and(|rows| rows.iter().any(|row| row["resolved"] != true));
        let status = api.call("yomori_status", json!({"log_lines":0}))?;
        let channel_state = status["channels"]
            .as_array()
            .and_then(|rows| rows.iter().find(|row| row["id"] == *channel))
            .cloned()
            .unwrap_or(Value::Null);
        let task_ids = selected_task_ids(&inventory);
        let mut start = Value::Null;
        let mut started = false;
        if auto_start
            && (!unresolved || continue_on_unknown)
            && status["queue"]["isRunning"] != true
            && status["queue"]["hasAbnormal"] != true
        {
            start = conditional_start(
                api,
                channel,
                &task_ids,
                explicit_tasks.as_deref(),
                fallback_direct,
            )?;
            started = start["started"] == true;
            any_started |= started;
        }
        connected.push(connection);
        reports.push(json!({
            "channel":channel,
            "channel_state":channel_state,
            "recovery":recovery,
            "unresolved":unresolved,
            "continued_on_unknown":unresolved && continue_on_unknown,
            "inventory":inventory,
            "selected_task_ids":task_ids,
            "started":started,
            "start":start
        }));
    }
    let mut observations = vec![];
    for _ in 0..wait {
        let status = api.call("yomori_status", json!({"log_lines":0}))?;
        observations.push(json!({
            "running":status["queue"]["isRunning"],
            "current_task":status["queue"]["currentTask"],
            "progress":status["queue"]["progress"],
            "abnormal":status["queue"]["hasAbnormal"],
            "abnormal_reason":status["queue"]["abnormalReason"]
        }));
        if status["queue"]["isRunning"] != true {
            break;
        }
        thread::sleep(Duration::from_secs(1));
    }
    let final_status = api.call("yomori_status", json!({"log_lines":0}))?;
    let final_queue = &final_status["queue"];
    Ok(json!({
        "mode": if full { "autopilot_full" } else { "autopilot" },
        "access_mode": if full { "full" } else { "standard" },
        "channels": channels,
        "connected": connected,
        "reports": reports,
        "observations": observations,
        "final_status": final_queue,
        "diagnosis": diagnosis(final_queue, any_started),
        "rewards_verified": false,
        "next": "inspect conditional receipts or game window to verify outcomes"
    }))
}
