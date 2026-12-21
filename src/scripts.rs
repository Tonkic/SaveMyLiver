//! Guarded handoff and monitoring for local script tasks configured in Yomori.
//! SML never stores script paths, presets, or a second daily queue; it coordinates
//! single-input-owner handoff, bounded timeout, STOP abort, and read-only VRAM stop_watch.
use crate::{
    event::{Graph, Node},
    frames, packs, queue, repair,
    window::{self, Target},
    yomori::{Backend, Local},
};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{
    path::Path,
    thread,
    time::{Duration, Instant},
};

const MAX_TASKS_PER_RUN: usize = 16;
const STOP_CONFIRM_WAIT: Duration = Duration::from_secs(10);
const START_GRACE_DEFAULT: Duration = Duration::from_millis(1500);

#[derive(Clone, Debug)]
struct ResolvedTask {
    task_id: String,
    index: Option<u64>,
    name: String,
    channel_id: String,
    channel: String,
    enabled: bool,
    kind: String,
}

#[derive(Clone, Debug)]
struct AnchorWatch {
    id: String,
    region: [u32; 4],
    sha256: String,
    white_text: bool,
    mask: Option<[u32; 4]>,
}

enum WatchSpec {
    Anchors {
        items: Vec<AnchorWatch>,
        area: [u32; 4],
    },
    Pack {
        pack_id: String,
        graph: Graph,
        area: [u32; 4],
    },
}

struct PreparedWatch {
    target: Target,
    spec: WatchSpec,
}

struct WatchHit {
    matched: String,
    transport: &'static str,
}

fn summarize_task(row: &Value) -> Value {
    let args_non_empty = row["args"].as_str().is_some_and(|s| !s.trim().is_empty());
    json!({
        "task_id": row["taskId"],
        "index": row["index"],
        "name": row["name"],
        "channel_id": row["channelId"],
        "channel": row["channel"],
        "enabled": row["enabled"] == true,
        "kind": row["kind"],
        "badge": row["badge"],
        "has_args": args_non_empty
    })
}

fn summarize_installed_scripts(reply: &Value) -> Vec<Value> {
    let Some(entries) = reply["entries"].as_array() else {
        return vec![];
    };
    entries
        .iter()
        .map(|item| {
            let entry = &item["entry"];
            let presets: Vec<Value> = entry["presets"]
                .as_array()
                .map(|rows| {
                    rows.iter()
                        .map(|p| {
                            json!({
                                "preset_id": p["presetId"],
                                "label": p["label"],
                                "primary": p["primary"] == true
                            })
                        })
                        .collect()
                })
                .unwrap_or_default();
            json!({
                "project_id": item["projectId"],
                "entry_id": entry["entryId"],
                "version": entry["version"],
                "managed": entry["managed"] == true,
                "source": item["source"],
                "needs_manual_setup": entry["needsManualSetup"] == true,
                "presets": presets
            })
        })
        .collect()
}

fn queue_summary(status: &Value) -> Value {
    let q = &status["queue"];
    json!({
        "is_running": q["isRunning"] == true,
        "has_abnormal": q["hasAbnormal"] == true,
        "current_task": q["currentTask"],
        "progress": q["progress"],
        "elapsed": q["elapsed"],
        "status_text": q["statusText"]
    })
}

fn resolve_optional_channel(status: &Value, args: &Value) -> Result<Option<String>> {
    let requested = args
        .get("channel")
        .or_else(|| args.get("channel_id"))
        .and_then(Value::as_str);
    match requested {
        Some(req) => Ok(Some(
            window::resolve_channel_from_status(status, Some(req))?.0,
        )),
        None => Ok(None),
    }
}

pub fn list_tasks(api: &Local, args: &Value) -> Result<Value> {
    let proto = api.protocol()?;
    ensure!(proto.tasks, "Yomori yomori_tasks tool unavailable");
    list_tasks_with_backend(api, proto.scripts, args)
}

fn list_tasks_with_backend<B: Backend>(api: &B, has_scripts: bool, args: &Value) -> Result<Value> {
    let status = api.call("yomori_status", json!({"log_lines":0}))?;
    let channel_filter = resolve_optional_channel(&status, args)?;
    let enabled_only = args["enabled_only"] == true;

    let mut req = json!({"action": "list"});
    if let Some(ch) = &channel_filter {
        req["channel"] = json!(ch);
    }
    let reply = api.call("yomori_tasks", req)?;
    let tasks: Vec<Value> = reply["tasks"]
        .as_array()
        .map(|rows| {
            rows.iter()
                .filter(|r| {
                    channel_filter
                        .as_deref()
                        .is_none_or(|ch| r["channelId"].as_str() == Some(ch))
                })
                .filter(|r| !enabled_only || r["enabled"] == true)
                .map(summarize_task)
                .collect()
        })
        .unwrap_or_default();

    let installed = if has_scripts {
        api.call("yomori_scripts", json!({"action": "installed"}))
            .ok()
            .map(|r| summarize_installed_scripts(&r))
            .unwrap_or_default()
    } else {
        vec![]
    };

    let channels: Vec<Value> = status["channels"]
        .as_array()
        .map(|rows| {
            rows.iter()
                .filter(|c| {
                    channel_filter
                        .as_deref()
                        .is_none_or(|ch| c["id"].as_str() == Some(ch))
                })
                .map(|c| {
                    json!({
                        "id": c["id"],
                        "name": c["name"],
                        "state": c["state"],
                        "ready": c["state"] == "Connected"
                            && c["agentOnline"] == true
                            && c["mcpReady"] == true
                    })
                })
                .collect()
        })
        .unwrap_or_default();

    Ok(json!({
        "control_allowed": status["controlAllowed"] == true,
        "queue": queue_summary(&status),
        "channel_filter": channel_filter,
        "channels": channels,
        "count": tasks.len(),
        "tasks": tasks,
        "installed_scripts": installed
    }))
}

fn collect_requested_refs(args: &Value) -> Result<Vec<String>> {
    let mut refs = Vec::new();
    if let Some(single) = args.get("task").and_then(Value::as_str) {
        let trimmed = single.trim();
        ensure!(!trimmed.is_empty(), "task must not be empty");
        refs.push(trimmed.to_owned());
    }
    if let Some(list) = args.get("tasks").and_then(Value::as_array) {
        ensure!(
            !list.is_empty() && list.len() <= MAX_TASKS_PER_RUN,
            "tasks must contain 1..={MAX_TASKS_PER_RUN} entries"
        );
        for item in list {
            let s = item
                .as_str()
                .context("each tasks entry must be a string")?
                .trim();
            ensure!(!s.is_empty(), "tasks entry must not be empty");
            refs.push(s.to_owned());
        }
    }
    ensure!(
        !refs.is_empty() && refs.len() <= MAX_TASKS_PER_RUN,
        "task or tasks required (1..={MAX_TASKS_PER_RUN} entries)"
    );
    Ok(refs)
}

fn parse_task_row(row: &Value) -> Option<ResolvedTask> {
    let task_id = row["taskId"].as_str()?.trim();
    let channel_id = row["channelId"].as_str()?.trim();
    if task_id.is_empty() || channel_id.is_empty() {
        return None;
    }
    Some(ResolvedTask {
        task_id: task_id.to_owned(),
        index: row["index"].as_u64(),
        name: row["name"].as_str().unwrap_or_default().trim().to_owned(),
        channel_id: channel_id.to_owned(),
        channel: row["channel"].as_str().unwrap_or_default().to_owned(),
        enabled: row["enabled"] == true,
        kind: row["kind"].as_str().unwrap_or("script").to_owned(),
    })
}

fn resolve_task_refs(
    rows: &[Value],
    refs: &[String],
    channel_filter: Option<&str>,
) -> Result<(String, Vec<ResolvedTask>)> {
    let pool: Vec<ResolvedTask> = rows
        .iter()
        .filter_map(parse_task_row)
        .filter(|t| channel_filter.is_none_or(|ch| t.channel_id == ch))
        .collect();
    ensure!(!pool.is_empty(), "no configured Yomori tasks available");

    let mut resolved = Vec::with_capacity(refs.len());
    let mut target_channel: Option<String> = channel_filter.map(str::to_owned);

    for raw in refs {
        let by_id: Vec<&ResolvedTask> = pool.iter().filter(|t| t.task_id == *raw).collect();
        let matched = if by_id.len() == 1 {
            by_id[0]
        } else {
            let by_name: Vec<&ResolvedTask> = pool
                .iter()
                .filter(|t| t.name.eq_ignore_ascii_case(raw))
                .collect();
            if by_name.len() == 1 {
                by_name[0]
            } else if by_name.len() > 1 {
                bail!("ambiguous task name '{raw}'; specify channel or task_id");
            } else if let Ok(idx) = raw.parse::<u64>() {
                let by_idx: Vec<&ResolvedTask> =
                    pool.iter().filter(|t| t.index == Some(idx)).collect();
                ensure!(
                    by_idx.len() == 1,
                    if by_idx.is_empty() {
                        format!("unknown Yomori task '{raw}'")
                    } else {
                        format!("ambiguous task index '{raw}'; specify channel or task_id")
                    }
                );
                by_idx[0]
            } else {
                bail!("unknown Yomori task '{raw}'");
            }
        };

        if let Some(ch) = &target_channel {
            ensure!(
                matched.channel_id == *ch,
                "all tasks in one script_run must belong to the same channel"
            );
        } else {
            target_channel = Some(matched.channel_id.clone());
        }
        if !resolved
            .iter()
            .any(|t: &ResolvedTask| t.task_id == matched.task_id)
        {
            resolved.push(matched.clone());
        }
    }

    let channel_id = target_channel.context("failed to resolve target channel")?;
    Ok((channel_id, resolved))
}

fn parse_anchor_watch(
    obj: &serde_json::Map<String, Value>,
    default_id: String,
    window_size: [u32; 2],
) -> Result<AnchorWatch> {
    ensure!(
        obj.keys().all(|k| matches!(
            k.as_str(),
            "id" | "region" | "sha256" | "white_text" | "mask" | "process_exe" | "target"
        )),
        "invalid stop_watch anchor field"
    );
    let id = match obj.get("id") {
        Some(v) => v
            .as_str()
            .filter(|s| !s.is_empty())
            .context("stop_watch id must be a non-empty string")?
            .to_owned(),
        None => default_id,
    };
    let region: [u32; 4] = serde_json::from_value(
        obj.get("region")
            .cloned()
            .context("stop_watch requires region")?,
    )?;
    let sha256_val = obj.get("sha256").context("stop_watch requires sha256")?;
    ensure!(queue::digest(sha256_val), "invalid stop_watch sha256");
    let sha256 = sha256_val.as_str().unwrap().to_owned();
    let white_text = obj
        .get("white_text")
        .map(|v| v.as_bool().context("white_text must be boolean"))
        .transpose()?
        .unwrap_or(false);
    let mask: Option<[u32; 4]> = obj
        .get("mask")
        .cloned()
        .map(serde_json::from_value)
        .transpose()?;
    let [x, y, w, h] = region;
    ensure!(
        (8..=512).contains(&w)
            && (8..=512).contains(&h)
            && x.saturating_add(w) <= window_size[0]
            && y.saturating_add(h) <= window_size[1]
            && (!white_text || (w >= 32 && h >= 12)),
        "invalid stop_watch region size"
    );
    crate::event::validate_mask(region, white_text, mask, None)?;
    Ok(AnchorWatch {
        id,
        region,
        sha256,
        white_text,
        mask,
    })
}

fn anchors_area(items: &[AnchorWatch]) -> Result<[u32; 4]> {
    let (mut left, mut top, mut right, mut bottom) = (u32::MAX, u32::MAX, 0u32, 0u32);
    for a in items {
        let [x, y, w, h] = a.region;
        left = left.min(x);
        top = top.min(y);
        right = right.max(x + w);
        bottom = bottom.max(y + h);
    }
    ensure!(left < right && top < bottom, "empty stop_watch area");
    Ok([left, top, right - left, bottom - top])
}

fn prepare_watch(
    root: &Path,
    api: &Local,
    channel_id: &str,
    raw: &Value,
    full: bool,
) -> Result<PreparedWatch> {
    let obj = raw
        .as_object()
        .context("stop_watch must be a JSON object")?;
    ensure!(
        obj.keys().all(|k| matches!(
            k.as_str(),
            "target"
                | "process_exe"
                | "pack"
                | "conditions"
                | "id"
                | "region"
                | "sha256"
                | "white_text"
                | "mask"
        )),
        "invalid stop_watch field"
    );

    let mut target_args = json!({"channel_id": channel_id, "auto_connect": false});
    if let Some(t) = obj.get("target") {
        target_args["target"] = t.clone();
    }
    if let Some(exe) = obj.get("process_exe") {
        target_args["process_exe"] = exe.clone();
    }
    let target = window::resolve_target(root, api, &target_args, full)?;
    ensure!(
        target.channel_id == channel_id,
        "stop_watch target belongs to a different channel"
    );

    let has_pack = obj.contains_key("pack");
    let has_conditions = obj.contains_key("conditions");
    let has_single = obj.contains_key("region") || obj.contains_key("sha256");
    let mode_count = usize::from(has_pack) + usize::from(has_conditions) + usize::from(has_single);
    ensure!(
        mode_count == 1,
        "stop_watch must specify exactly one of: (region+sha256), conditions, or pack"
    );

    let spec = if has_pack {
        let key = queue::id(&obj["pack"])?;
        let mut program = crate::plugins::get(key)?.program()?;
        let graph = program.graphs.remove(key).context("missing root graph")?;
        ensure!(
            graph.size == Some(target.size),
            "stop_watch pack size does not match target window"
        );
        let visual: Vec<&Node> = graph.nodes.iter().filter(|n| n.call.is_none()).collect();
        let area = crate::modules::nodes_area(visual)?;
        WatchSpec::Pack {
            pack_id: key.to_owned(),
            graph,
            area,
        }
    } else if has_conditions {
        let list = obj["conditions"]
            .as_array()
            .context("stop_watch.conditions must be an array")?;
        ensure!(
            (1..=16).contains(&list.len()),
            "stop_watch.conditions must have 1..=16 entries"
        );
        let mut items = Vec::with_capacity(list.len());
        for (idx, item) in list.iter().enumerate() {
            let map = item
                .as_object()
                .context("each stop_watch.conditions entry must be an object")?;
            items.push(parse_anchor_watch(
                map,
                format!("condition_{idx}"),
                target.size,
            )?);
        }
        let area = anchors_area(&items)?;
        WatchSpec::Anchors { items, area }
    } else {
        let item = parse_anchor_watch(obj, "watch".into(), target.size)?;
        let area = item.region;
        WatchSpec::Anchors {
            items: vec![item],
            area,
        }
    };

    Ok(PreparedWatch { target, spec })
}

fn check_watch_once(api: &Local, watch: &PreparedWatch) -> Result<Option<WatchHit>> {
    let area = match &watch.spec {
        WatchSpec::Anchors { area, .. } | WatchSpec::Pack { area, .. } => *area,
    };
    let res = frames::with_source(api, &watch.target, false, area, |source| {
        let a = source.next()?;
        let first = match_watch_frame(&watch.spec, &a.pixels, area)?;
        let Some(id_a) = first else {
            return Ok(json!({"matched": Value::Null, "transport": source.transport_name()}));
        };
        let b = source.next()?;
        let second = match_watch_frame(&watch.spec, &b.pixels, area)?;
        let confirmed = second.filter(|id_b| id_b == &id_a);
        Ok(json!({
            "matched": confirmed,
            "transport": source.transport_name()
        }))
    })?;
    let transport = match res["transport"].as_str() {
        Some("d3d11") => "d3d11",
        Some("screenshot_v2") => "screenshot_v2",
        _ => "png_v1",
    };
    Ok(res["matched"].as_str().map(|m| WatchHit {
        matched: m.to_owned(),
        transport,
    }))
}

fn match_watch_frame(
    spec: &WatchSpec,
    img: &image::RgbImage,
    area: [u32; 4],
) -> Result<Option<String>> {
    match spec {
        WatchSpec::Anchors { items, .. } => {
            for item in items {
                let local = [
                    item.region[0] - area[0],
                    item.region[1] - area[1],
                    item.region[2],
                    item.region[3],
                ];
                if window::anchor(img, local, item.white_text, item.mask)?.as_deref()
                    == Some(item.sha256.as_str())
                {
                    return Ok(Some(item.id.clone()));
                }
            }
            Ok(None)
        }
        WatchSpec::Pack { pack_id, graph, .. } => {
            for node in &graph.nodes {
                if node.call.is_none() && window::matches_node(node, img, area)? {
                    return Ok(Some(format!("{pack_id}::{}", node.id)));
                }
            }
            Ok(None)
        }
    }
}

fn request_stop<B: Backend>(
    api: &B,
    channel_id: Option<&str>,
    wait_limit: Duration,
    poll: Duration,
) -> Result<(bool, Value)> {
    let mut stop_args = json!({"action": "stop"});
    if let Some(ch) = channel_id {
        stop_args["channel"] = json!(ch);
    }
    let _ = api.call("yomori_tasks", stop_args)?;
    let start = Instant::now();
    loop {
        let status = api.call("yomori_status", json!({"log_lines":0}))?;
        let idle = status["queue"]["isRunning"] != true;
        if idle || start.elapsed() >= wait_limit {
            return Ok((idle, status));
        }
        thread::sleep(poll.min(Duration::from_millis(250)));
    }
}

struct MonitorConfig {
    timeout: Duration,
    poll: Duration,
    start_grace: Duration,
    stop_wait: Duration,
    stop_on_timeout: bool,
    initially_running: bool,
}

fn monitor_queue<B, W>(
    api: &B,
    root: &Path,
    channel_id: Option<&str>,
    cfg: MonitorConfig,
    mut check_watch: W,
) -> Result<Value>
where
    B: Backend,
    W: FnMut() -> Result<Option<WatchHit>>,
{
    let stop_file = root.join("STOP");
    let start = Instant::now();
    let mut seen_running = cfg.initially_running;
    let mut checks = 0u32;
    let mut last_watch_error: Option<String> = None;

    loop {
        if stop_file.try_exists()? {
            let (idle, status) = request_stop(api, channel_id, cfg.stop_wait, cfg.poll)?;
            return Ok(json!({
                "reason": "stopped_by_user",
                "queue_idle": idle,
                "elapsed_ms": start.elapsed().as_millis(),
                "checks": checks,
                "queue": queue_summary(&status)
            }));
        }

        let status = api.call("yomori_status", json!({"log_lines":0}))?;
        let running = status["queue"]["isRunning"] == true;
        if running {
            seen_running = true;
        } else if seen_running || start.elapsed() >= cfg.start_grace {
            return Ok(json!({
                "reason": "completed",
                "queue_idle": true,
                "has_abnormal": status["queue"]["hasAbnormal"] == true,
                "elapsed_ms": start.elapsed().as_millis(),
                "checks": checks,
                "queue": queue_summary(&status),
                "last_watch_error": last_watch_error
            }));
        }

        checks = checks.saturating_add(1);
        match check_watch() {
            Ok(Some(hit)) => {
                let (idle, final_status) = request_stop(api, channel_id, cfg.stop_wait, cfg.poll)?;
                return Ok(json!({
                    "reason": "stop_watch_matched",
                    "matched": hit.matched,
                    "transport": hit.transport,
                    "queue_idle": idle,
                    "elapsed_ms": start.elapsed().as_millis(),
                    "checks": checks,
                    "queue": queue_summary(&final_status)
                }));
            }
            Ok(None) => {}
            Err(err) => {
                last_watch_error = Some(err.to_string());
            }
        }

        if start.elapsed() >= cfg.timeout {
            if cfg.stop_on_timeout {
                let (idle, final_status) = request_stop(api, channel_id, cfg.stop_wait, cfg.poll)?;
                return Ok(json!({
                    "reason": "timeout",
                    "stopped": true,
                    "queue_idle": idle,
                    "elapsed_ms": start.elapsed().as_millis(),
                    "checks": checks,
                    "queue": queue_summary(&final_status),
                    "last_watch_error": last_watch_error
                }));
            }
            return Ok(json!({
                "reason": "timeout",
                "stopped": false,
                "queue_idle": !running,
                "elapsed_ms": start.elapsed().as_millis(),
                "checks": checks,
                "queue": queue_summary(&status),
                "last_watch_error": last_watch_error
            }));
        }

        let remaining = cfg.timeout.saturating_sub(start.elapsed());
        thread::sleep(cfg.poll.min(remaining));
    }
}

pub fn run(args: &Value) -> Result<Value> {
    let root = packs::home()?;
    let full = repair::is_full_access_in(&root)?;
    let api = Local::new()?;
    let proto = api.protocol()?;
    ensure!(proto.tasks, "Yomori yomori_tasks tool unavailable");

    let action = args
        .get("action")
        .and_then(Value::as_str)
        .unwrap_or("start");
    let confirm = args["confirm_input"] == true;
    let auto_connect = args
        .get("auto_connect")
        .and_then(Value::as_bool)
        .unwrap_or(full);
    let timeout_secs = args
        .get("timeout_secs")
        .and_then(Value::as_u64)
        .unwrap_or(300);
    ensure!(
        (1..=3600).contains(&timeout_secs),
        "timeout_secs must be 1..=3600"
    );
    let poll_ms = args.get("poll_ms").and_then(Value::as_u64).unwrap_or(500);
    ensure!(
        (200..=5000).contains(&poll_ms),
        "poll_ms must be 200..=5000"
    );
    let stop_on_timeout = args
        .get("stop_on_timeout")
        .and_then(Value::as_bool)
        .unwrap_or(true);

    match action {
        "status" => status_with_backend(&api, &root, args),
        "stop" => {
            ensure!(
                full || confirm,
                "confirm_input: true required to stop Yomori queue in standard mode"
            );
            let status = api.call("yomori_status", json!({"log_lines":0}))?;
            let channel_id = resolve_optional_channel(&status, args)?;
            let (idle, final_status) = request_stop(
                &api,
                channel_id.as_deref(),
                STOP_CONFIRM_WAIT,
                Duration::from_millis(poll_ms),
            )?;
            Ok(json!({
                "action": "stop",
                "channel_id": channel_id,
                "reason": if idle { "stopped" } else { "stop_requested" },
                "queue_idle": idle,
                "queue": queue_summary(&final_status)
            }))
        }
        "wait" => {
            let has_watch = args.get("stop_watch").is_some();
            if has_watch || stop_on_timeout {
                ensure!(
                    full || confirm,
                    "confirm_input: true required for wait with stop_watch or stop_on_timeout in standard mode"
                );
            }
            let _lock = window::dispatch_lock(&root)?;
            let status = api.call("yomori_status", json!({"log_lines":0}))?;
            let channel_id = resolve_optional_channel(&status, args)?;
            let watch = if let Some(raw_watch) = args.get("stop_watch") {
                let ch = match &channel_id {
                    Some(c) => c.clone(),
                    None => window::resolve_channel_from_status(&status, None)?.0,
                };
                Some(prepare_watch(&root, &api, &ch, raw_watch, full)?)
            } else {
                None
            };
            let mut out = monitor_queue(
                &api,
                &root,
                channel_id.as_deref(),
                MonitorConfig {
                    timeout: Duration::from_secs(timeout_secs),
                    poll: Duration::from_millis(poll_ms),
                    start_grace: Duration::from_millis(0),
                    stop_wait: STOP_CONFIRM_WAIT,
                    stop_on_timeout,
                    initially_running: status["queue"]["isRunning"] == true,
                },
                || match &watch {
                    Some(w) => check_watch_once(&api, w),
                    None => Ok(None),
                },
            )?;
            out["action"] = json!("wait");
            out["channel_id"] = json!(channel_id);
            Ok(out)
        }
        "start" => {
            let wait = args.get("wait").and_then(Value::as_bool).unwrap_or(true);
            ensure!(
                wait || args.get("stop_watch").is_none(),
                "stop_watch requires wait: true"
            );
            let watch_raw = args.get("stop_watch").cloned();
            let (channel_id, resolved, start_reply, _lock) = start_checked(
                &api,
                &root,
                args,
                full,
                |ch| {
                    if auto_connect {
                        crate::channel::prepare_mode(&api, ch, full)?;
                    }
                    Ok(())
                },
                |ch| match &watch_raw {
                    Some(raw) => Ok(Some(prepare_watch(&root, &api, ch, raw, full)?)),
                    None => Ok(None),
                },
            )?;
            let (start_reply, prepared_watch) = start_reply;
            let started_summary: Vec<Value> = resolved
                .iter()
                .map(|t| {
                    json!({
                        "task_id": t.task_id,
                        "index": t.index,
                        "name": t.name,
                        "channel_id": t.channel_id,
                        "channel": t.channel,
                        "enabled": t.enabled,
                        "kind": t.kind
                    })
                })
                .collect();
            if !wait {
                return Ok(json!({
                    "action": "start",
                    "reason": "started",
                    "channel_id": channel_id,
                    "started_tasks": started_summary,
                    "queue_idle": false,
                    "input_handed_off": true,
                    "start_reply": start_reply
                }));
            }
            let mut out = monitor_queue(
                &api,
                &root,
                Some(&channel_id),
                MonitorConfig {
                    timeout: Duration::from_secs(timeout_secs),
                    poll: Duration::from_millis(poll_ms),
                    start_grace: START_GRACE_DEFAULT,
                    stop_wait: STOP_CONFIRM_WAIT,
                    stop_on_timeout,
                    initially_running: false,
                },
                || match &prepared_watch {
                    Some(w) => check_watch_once(&api, w),
                    None => Ok(None),
                },
            )?;
            out["action"] = json!("start");
            out["channel_id"] = json!(channel_id);
            out["started_tasks"] = json!(started_summary);
            out["input_handed_off"] = json!(true);
            Ok(out)
        }
        other => bail!("unsupported action '{other}'"),
    }
}

fn status_with_backend<B: Backend>(api: &B, root: &Path, args: &Value) -> Result<Value> {
    let status = api.call("yomori_status", json!({"log_lines":0}))?;
    let channel_id = resolve_optional_channel(&status, args)?;
    let stop_exists = root.join("STOP").try_exists()?;
    let input_pending = root.join("runs/rust-daily/input.pending").try_exists()?;
    Ok(json!({
        "action": "status",
        "channel_id": channel_id,
        "control_allowed": status["controlAllowed"] == true,
        "queue_idle": status["queue"]["isRunning"] != true,
        "queue": queue_summary(&status),
        "markers": {
            "stop": stop_exists,
            "input_pending": input_pending
        }
    }))
}

#[allow(clippy::type_complexity)]
fn start_checked<B, P, V, W>(
    api: &B,
    root: &Path,
    args: &Value,
    full: bool,
    prepare_channel: P,
    validate_watch: V,
) -> Result<(String, Vec<ResolvedTask>, (Value, W), std::fs::File)>
where
    B: Backend,
    P: FnOnce(&str) -> Result<()>,
    V: FnOnce(&str) -> Result<W>,
{
    let confirm = args["confirm_input"] == true;
    ensure!(
        full || confirm,
        "confirm_input: true required to start Yomori script tasks in standard mode"
    );
    ensure!(!root.join("STOP").try_exists()?, "stopped");
    let (lock, _guard) = window::dispatch_guard(root)?;

    let refs = collect_requested_refs(args)?;
    let status = api.call("yomori_status", json!({"log_lines":0}))?;
    ensure!(
        status["controlAllowed"] == true,
        "Yomori control is currently unavailable"
    );
    ensure!(
        status["queue"]["isRunning"] != true && status["queue"]["hasAbnormal"] != true,
        "Yomori queue is already running or abnormal"
    );
    let channel_filter = resolve_optional_channel(&status, args)?;

    let mut list_req = json!({"action": "list"});
    if let Some(ch) = &channel_filter {
        list_req["channel"] = json!(ch);
    }
    let list_reply = api.call("yomori_tasks", list_req)?;
    let rows = list_reply["tasks"]
        .as_array()
        .context("missing tasks array from yomori_tasks")?;
    let (channel_id, resolved) = resolve_task_refs(rows, &refs, channel_filter.as_deref())?;

    prepare_channel(&channel_id)?;
    window::channel_ready(api, &channel_id, true, true)?;

    // Validate stop_watch BEFORE dispatching start so invalid watch specs never launch scripts.
    let prepared_watch = validate_watch(&channel_id)?;

    let task_ids: Vec<&str> = resolved.iter().map(|t| t.task_id.as_str()).collect();
    let start_reply = api.call(
        "yomori_tasks",
        json!({
            "action": "start",
            "channel": channel_id,
            "tasks": task_ids
        }),
    )?;
    Ok((channel_id, resolved, (start_reply, prepared_watch), lock))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    struct MockYomori {
        status_seq: RefCell<Vec<Value>>,
        tasks_reply: Value,
        scripts_reply: Value,
        calls: RefCell<Vec<(String, Value)>>,
    }

    impl MockYomori {
        fn new(statuses: Vec<Value>) -> Self {
            Self {
                status_seq: RefCell::new(statuses),
                tasks_reply: json!({
                    "isRunning": false,
                    "tasks": [
                        {
                            "index": 1,
                            "taskId": "t_auto_battle",
                            "name": "Auto Battle Helper",
                            "enabled": false,
                            "kind": "script",
                            "channelId": "ch2",
                            "channel": "Gamer2",
                            "path": "D:\\private\\secret\\launcher.exe",
                            "args": "--battle",
                            "badge": "空闲"
                        },
                        {
                            "index": 2,
                            "taskId": "t_daily",
                            "name": "Daily Routine",
                            "enabled": true,
                            "kind": "script",
                            "channelId": "ch1",
                            "channel": "Gamer1",
                            "path": "C:\\private\\daily.exe",
                            "args": "",
                            "badge": "空闲"
                        },
                        {
                            "index": 3,
                            "taskId": "t_dup",
                            "name": "Shared Name",
                            "enabled": true,
                            "kind": "script",
                            "channelId": "ch1",
                            "channel": "Gamer1"
                        },
                        {
                            "index": 4,
                            "taskId": "t_dup2",
                            "name": "Shared Name",
                            "enabled": true,
                            "kind": "script",
                            "channelId": "ch2",
                            "channel": "Gamer2"
                        }
                    ]
                }),
                scripts_reply: json!({
                    "entries": [
                        {
                            "projectId": "demo_pkg",
                            "source": "local",
                            "entry": {
                                "entryId": "E1",
                                "version": "1.0.0",
                                "managed": false,
                                "path": "C:\\private\\demo.exe",
                                "needsManualSetup": false,
                                "presets": [
                                    {"presetId": "demo:main", "label": "Run", "primary": true}
                                ]
                            }
                        }
                    ]
                }),
                calls: RefCell::new(vec![]),
            }
        }
    }

    impl Backend for MockYomori {
        fn call(&self, name: &str, args: Value) -> Result<Value> {
            self.calls
                .borrow_mut()
                .push((name.to_owned(), args.clone()));
            match name {
                "yomori_status" => {
                    let mut seq = self.status_seq.borrow_mut();
                    if seq.len() > 1 {
                        Ok(seq.remove(0))
                    } else {
                        Ok(seq[0].clone())
                    }
                }
                "yomori_tasks" => match args["action"].as_str() {
                    Some("list") => Ok(self.tasks_reply.clone()),
                    Some("start") => Ok(json!({"started": true})),
                    Some("stop") => Ok(json!({"stopped": true})),
                    _ => bail!("unexpected action"),
                },
                "yomori_scripts" => Ok(self.scripts_reply.clone()),
                _ => bail!("unexpected tool {name}"),
            }
        }
    }

    fn status_json(running: bool) -> Value {
        json!({
            "controlAllowed": true,
            "queue": {
                "isRunning": running,
                "hasAbnormal": false,
                "currentTask": if running { "Auto Battle Helper" } else { "-" },
                "progress": if running { "1 / 1" } else { "0 / 0" }
            },
            "channels": [
                {
                    "id": "ch1",
                    "name": "Gamer1",
                    "state": "Connected",
                    "agentOnline": true,
                    "mcpReady": true,
                    "clientMode": "direct_gpu",
                    "width": 1920,
                    "height": 1080
                },
                {
                    "id": "ch2",
                    "name": "Gamer2",
                    "state": "Connected",
                    "agentOnline": true,
                    "mcpReady": true,
                    "clientMode": "direct_gpu",
                    "width": 1920,
                    "height": 1080
                }
            ]
        })
    }

    #[test]
    fn list_tasks_filters_and_redacts_host_paths() -> Result<()> {
        let mock = MockYomori::new(vec![status_json(false)]);
        let out = list_tasks_with_backend(&mock, true, &json!({"channel": "Gamer2"}))?;
        let text = out.to_string();
        assert!(!text.contains("D:\\\\private"));
        assert!(!text.contains("C:\\\\private"));
        assert_eq!(out["count"], 2);
        assert_eq!(out["tasks"][0]["task_id"], "t_auto_battle");
        assert_eq!(out["tasks"][0]["has_args"], true);
        assert_eq!(out["installed_scripts"][0]["project_id"], "demo_pkg");

        let enabled = list_tasks_with_backend(
            &mock,
            false,
            &json!({"channel": "Gamer2", "enabled_only": true}),
        )?;
        assert_eq!(enabled["count"], 1);
        assert_eq!(enabled["tasks"][0]["task_id"], "t_dup2");
        Ok(())
    }

    #[test]
    fn start_enforces_standard_confirm_stop_pending_and_busy_queue() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let mock = MockYomori::new(vec![status_json(false)]);
        // Standard mode requires confirm_input: true
        assert!(
            start_checked(
                &mock,
                root,
                &json!({"task": "Auto Battle Helper"}),
                false,
                |_| Ok(()),
                |_| Ok(()),
            )
            .is_err()
        );
        // STOP file blocks start
        std::fs::write(root.join("STOP"), b"1").unwrap();
        assert!(
            start_checked(
                &mock,
                root,
                &json!({"task": "Auto Battle Helper", "confirm_input": true}),
                true,
                |_| Ok(()),
                |_| Ok(()),
            )
            .is_err()
        );
        std::fs::remove_file(root.join("STOP")).unwrap();
        // input.pending blocks start
        std::fs::create_dir_all(root.join("runs/rust-daily")).unwrap();
        std::fs::write(root.join("runs/rust-daily/input.pending"), b"").unwrap();
        assert!(
            start_checked(
                &mock,
                root,
                &json!({"task": "Auto Battle Helper", "confirm_input": true}),
                true,
                |_| Ok(()),
                |_| Ok(()),
            )
            .is_err()
        );
        std::fs::remove_file(root.join("runs/rust-daily/input.pending")).unwrap();
        // Busy queue blocks start
        let busy = MockYomori::new(vec![status_json(true)]);
        assert!(
            start_checked(
                &busy,
                root,
                &json!({"task": "Auto Battle Helper", "confirm_input": true}),
                true,
                |_| Ok(()),
                |_| Ok(()),
            )
            .is_err()
        );
        // Ambiguous task name without channel fails; with channel succeeds
        assert!(
            start_checked(
                &mock,
                root,
                &json!({"task": "Shared Name"}),
                true,
                |_| Ok(()),
                |_| Ok(()),
            )
            .is_err()
        );
        let (ch, tasks, _, _lock) = start_checked(
            &mock,
            root,
            &json!({"channel": "Gamer2", "task": "Shared Name"}),
            true,
            |_| Ok(()),
            |_| Ok(()),
        )
        .unwrap();
        assert_eq!(ch, "ch2");
        assert_eq!(tasks[0].task_id, "t_dup2");
    }

    #[test]
    fn monitor_completes_stops_on_watch_and_stops_on_timeout() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        // 1. Completes cleanly when queue transitions true -> false
        let m1 = MockYomori::new(vec![status_json(true), status_json(false)]);
        let r1 = monitor_queue(
            &m1,
            tmp.path(),
            Some("ch2"),
            MonitorConfig {
                timeout: Duration::from_secs(5),
                poll: Duration::from_millis(5),
                start_grace: Duration::from_millis(50),
                stop_wait: Duration::from_secs(1),
                stop_on_timeout: true,
                initially_running: false,
            },
            || Ok(None),
        )?;
        assert_eq!(r1["reason"], "completed");
        assert_eq!(r1["queue_idle"], true);

        // 2. stop_watch hit issues yomori_tasks stop and confirms idle
        let m2 = MockYomori::new(vec![status_json(true), status_json(false)]);
        let r2 = monitor_queue(
            &m2,
            tmp.path(),
            Some("ch2"),
            MonitorConfig {
                timeout: Duration::from_secs(5),
                poll: Duration::from_millis(5),
                start_grace: Duration::from_millis(50),
                stop_wait: Duration::from_secs(1),
                stop_on_timeout: true,
                initially_running: false,
            },
            || {
                Ok(Some(WatchHit {
                    matched: "victory_banner".into(),
                    transport: "d3d11",
                }))
            },
        )?;
        assert_eq!(r2["reason"], "stop_watch_matched");
        assert_eq!(r2["matched"], "victory_banner");
        assert_eq!(r2["transport"], "d3d11");
        assert_eq!(r2["queue_idle"], true);
        assert!(
            m2.calls
                .borrow()
                .iter()
                .any(|(t, a)| t == "yomori_tasks" && a["action"] == "stop")
        );

        // 3. Timeout with stop_on_timeout issues stop
        let m3 = MockYomori::new(vec![
            status_json(true),
            status_json(true),
            status_json(false),
        ]);
        let r3 = monitor_queue(
            &m3,
            tmp.path(),
            Some("ch2"),
            MonitorConfig {
                timeout: Duration::from_millis(10),
                poll: Duration::from_millis(5),
                start_grace: Duration::from_millis(50),
                stop_wait: Duration::from_secs(1),
                stop_on_timeout: true,
                initially_running: true,
            },
            || {
                thread::sleep(Duration::from_millis(15));
                Ok(None)
            },
        )?;
        assert_eq!(r3["reason"], "timeout");
        assert_eq!(r3["stopped"], true);
        assert_eq!(r3["queue_idle"], true);
        assert!(
            m3.calls
                .borrow()
                .iter()
                .any(|(t, a)| t == "yomori_tasks" && a["action"] == "stop")
        );

        // 4. STOP file immediately aborts and stops queue
        std::fs::write(tmp.path().join("STOP"), b"1")?;
        let m4 = MockYomori::new(vec![status_json(false)]);
        let r4 = monitor_queue(
            &m4,
            tmp.path(),
            Some("ch2"),
            MonitorConfig {
                timeout: Duration::from_secs(5),
                poll: Duration::from_millis(5),
                start_grace: Duration::from_millis(50),
                stop_wait: Duration::from_secs(1),
                stop_on_timeout: true,
                initially_running: true,
            },
            || Ok(None),
        )?;
        assert_eq!(r4["reason"], "stopped_by_user");
        assert_eq!(r4["queue_idle"], true);
        Ok(())
    }
}
