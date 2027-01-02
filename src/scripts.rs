//! Guarded handoff and monitoring for local script tasks configured in Yomori.
//! SML never stores script paths, presets, or a second daily queue; it coordinates
//! single-input-owner handoff, bounded timeout, STOP abort, and read-only VRAM stop_watch.
use crate::{
    binding,
    channel::{channel_ready, selection},
    dispatch,
    event::{Graph, Node},
    frames::{self, Target},
    local_paths::access,
    packs,
    queue::{self, Access, QueueState, channel_queue, queue_state},
    yomori::{Backend, Local},
};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{
    path::Path,
    thread,
    time::{Duration, Instant},
};
mod assist;
mod claims;
#[cfg(any(windows, test))]
pub(crate) mod daily_start;
pub(crate) mod daily_update;
mod diagnosis;
pub(crate) mod patrol;
pub(crate) mod providers;
mod queue_policy;
mod skills;
mod submission;
mod transfer;
use crate::system_resources;
use queue_policy::{Phase, TaskScope};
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

enum WatchRule {
    Anchors(Vec<AnchorWatch>),
    Packs(Vec<(String, Graph)>),
    ColorBlob {
        id: String,
        spec: crate::recognition::ColorBlobSpec,
        region: [u32; 4],
    },
    Ocr {
        id: String,
        language: String,
        white_text: bool,
        contains: Vec<String>,
        region: [u32; 4],
        ocr_scale: Option<u32>,
    },
}

struct WatchSpec {
    rules: Vec<WatchRule>,
    area: [u32; 4],
    stop_on_match: bool,
    stop_script_only: bool,
}

struct PreparedWatch {
    target: Target,
    spec: WatchSpec,
}

struct PreparedPreCheck {
    reject_if: Option<PreparedWatch>,
    require: Option<PreparedWatch>,
}

struct WatchHit {
    matched: String,
    transport: &'static str,
}

fn sanitize_log_line(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len().min(160));
    let bytes = raw.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() && out.chars().count() < 160 {
        let is_win_path = i + 2 < bytes.len()
            && bytes[i].is_ascii_alphabetic()
            && bytes[i + 1] == b':'
            && (bytes[i + 2] == b'\\' || bytes[i + 2] == b'/');
        if is_win_path {
            out.push_str("<host_path>");
            i += 3;
            while i < bytes.len()
                && !bytes[i].is_ascii_whitespace()
                && !matches!(bytes[i], b'"' | b'\'' | b')' | b']' | b',' | b';')
            {
                i += 1;
            }
            continue;
        }
        let ch = raw[i..].chars().next().unwrap();
        if !ch.is_control() || ch == ' ' {
            out.push(ch);
        }
        i += ch.len_utf8();
    }
    out.trim().to_owned()
}

fn recent_log_tail(status: &Value) -> Vec<String> {
    let mut lines = Vec::new();
    let candidates = status
        .get("recentLogs")
        .or_else(|| status.get("logs"))
        .or_else(|| status["queue"].get("recentLogs"))
        .or_else(|| status["queue"].get("logs"))
        .and_then(Value::as_array);
    if let Some(arr) = candidates {
        for item in arr.iter().rev().take(6) {
            let text = item
                .as_str()
                .or_else(|| item.get("message").and_then(Value::as_str))
                .or_else(|| item.get("text").and_then(Value::as_str));
            if let Some(s) = text {
                let clean = sanitize_log_line(s);
                if !clean.is_empty() {
                    lines.push(clean);
                    if lines.len() >= 3 {
                        break;
                    }
                }
            }
        }
        lines.reverse();
    }
    lines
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

fn is_shell_window(exe: &str, class_name: &str) -> bool {
    exe.eq_ignore_ascii_case("explorer.exe")
        || matches!(
            class_name,
            "Shell_TrayWnd" | "Progman" | "WorkerW" | "Microsoft.UI.Content.PopupWindowSiteBridge"
        )
}

fn summarize_channel_windows<B: Backend>(
    api: &B,
    has_window_v2: bool,
    channel_id: Option<&str>,
) -> Option<Vec<Value>> {
    if !has_window_v2 {
        return None;
    }
    let ch = channel_id?;
    let reply = api
        .call("yomori_window", json!({"action": "list", "channel": ch}))
        .ok()?;
    let rows = reply["windows"].as_array()?;
    let mut windows = Vec::new();
    for w in rows {
        if w["visible"] == false {
            continue;
        }
        let exe = w["processExe"]
            .as_str()
            .or_else(|| w["process_exe"].as_str())
            .unwrap_or_default();
        let class_name = w["className"]
            .as_str()
            .or_else(|| w["class_name"].as_str())
            .unwrap_or_default();
        if exe.is_empty() || is_shell_window(exe, class_name) {
            continue;
        }
        let title = w["title"].as_str().unwrap_or_default();
        let width = w["clientWidth"]
            .as_u64()
            .or_else(|| w["width"].as_u64())
            .unwrap_or(0);
        let height = w["clientHeight"]
            .as_u64()
            .or_else(|| w["height"].as_u64())
            .unwrap_or(0);
        windows.push(json!({
            "process_exe": exe,
            "title": title,
            "size": [width, height]
        }));
    }
    Some(windows)
}

fn channel_input_locked(status: &Value, channel_id: Option<&str>) -> Option<bool> {
    let channels = status["channels"].as_array()?;
    let row = match channel_id {
        Some(ch) => channels.iter().find(|c| c["id"].as_str() == Some(ch)),
        None if channels.len() == 1 => channels.first(),
        None => None,
    }?;
    row.get("inputLocked").and_then(Value::as_bool)
}

fn sample_stall_frame(api: &Local, target: &Target) -> Result<Option<image::RgbImage>> {
    let area = [0, 0, target.size[0], target.size[1]];
    let mut thumb: Option<image::RgbImage> = None;
    frames::with_source(api, target, false, area, |source| {
        let frame = source.next()?;
        thumb = Some(image::imageops::resize(
            &frame.pixels,
            32,
            18,
            image::imageops::FilterType::Nearest,
        ));
        Ok(Value::Null)
    })?;
    Ok(thumb)
}

fn stall_target(
    root: &Path,
    source: &impl binding::Inventory,
    ch: &str,
    args: &Value,
    timeout: Option<Duration>,
    watch: Option<&PreparedWatch>,
) -> Option<Target> {
    timeout?;
    if let Some(watch) = watch {
        return Some(watch.target.clone());
    }
    let query = json!({"process_exe":args["process_exe"]});
    binding::observe(root, source, &query, Some(ch)).ok()
}

fn attach_optional_image(
    root: &Path,
    api: &Local,
    channel_id: Option<&str>,
    args: &Value,
    out: &mut Value,
) {
    if args["include_image"] != true {
        return;
    }
    let target_args = json!({"channel":args.get("channel").or_else(|| args.get("channel_id")), "process_exe":args["process_exe"]});
    let shot_args = crate::vision::forward_image_args(args);
    match binding::observe(root, api, &target_args, channel_id)
        .and_then(|t| crate::vision::capture(api, &t, &shot_args))
    {
        Ok(shot) => {
            if let Some(img) = shot.get("image") {
                out["image"] = img.clone();
            }
            out["capture"] = json!({
                "transport": shot["transport"],
                "captured_at_ms": shot["captured_at_ms"],
                "image_size": shot["image_size"],
                "format": shot["format"],
                "mean_luma": shot["mean_luma"],
                "image_digest": shot["image_digest"],
                "collage_layout": shot["collage_layout"]
            });
        }
        Err(err) => {
            out["image_error"] = json!(err.to_string());
        }
    }
}

fn monitored_state(status: &Value, channel: Option<&str>) -> QueueState {
    let q = &status["queue"];
    let state = queue_state(q);
    let Some(ch) = channel else { return state };
    let local = channel_queue(status, ch);
    if state == QueueState::Abnormal || local == Some(QueueState::Abnormal) {
        return QueueState::Abnormal;
    }
    if local.is_some_and(|lane| lane != state) {
        return QueueState::Unknown;
    }
    let owner = &q["channelId"];
    // A named owner scopes idle reports too. Only an unscoped idle can
    // serve as global evidence for a controller without per-channel queues.
    if !owner.is_null() && owner != "" && owner != ch {
        return QueueState::Unknown;
    }
    if state == QueueState::Running
        && (owner.is_null() || owner == "")
        && local.is_none()
        && status["channels"]
            .as_array()
            .is_none_or(|rows| rows.len() != 1)
    {
        return QueueState::Unknown;
    }
    state
}

// An unscoped status/stop cannot confirm idle against explicit lane evidence.
// This is a reporting rule, not permission to stop additional channels.
fn reported_state(status: &Value, channel: Option<&str>) -> QueueState {
    let state = monitored_state(status, channel);
    if channel.is_some() || state != QueueState::Idle || status["channels"].is_null() {
        return state;
    }
    let Some(rows) = status["channels"].as_array() else {
        return QueueState::Unknown;
    };
    let mut confirmed = QueueState::Idle;
    for row in rows.iter().filter(|row| !row["queue"].is_null()) {
        let lane = queue::id(&row["id"])
            .ok()
            .and_then(|id| channel_queue(status, id));
        match lane {
            Some(QueueState::Abnormal) => return QueueState::Abnormal,
            Some(QueueState::Idle) => (),
            _ => confirmed = QueueState::Unknown,
        }
    }
    confirmed
}

// Freeze the lane once, before taking its lock. Never follow a later queue owner.
fn wait_channel(status: &Value, args: &Value) -> Result<String> {
    let id = if let Some(requested) = resolve_optional_channel(status, args)? {
        requested
    } else if let Some(owner) = status["queue"]["channelId"]
        .as_str()
        .filter(|id| !id.is_empty())
    {
        owner.to_owned()
    } else {
        ensure!(
            status["channels"]
                .as_array()
                .is_some_and(|rows| rows.len() == 1),
            "cannot identify queue channel; specify channel_id"
        );
        selection::select(status, None)?.0
    };
    ensure!(
        queue::token(&id)
            && status["channels"].as_array().is_some_and(|rows| rows
                .iter()
                .filter(|row| row["id"] == id)
                .count()
                == 1),
        "cannot identify queue channel; specify channel_id"
    );
    Ok(id)
}

fn require_idle(status: &Value, channel: Option<&str>) -> Result<()> {
    ensure!(
        monitored_state(status, channel).can_start(status["controlAllowed"] == true),
        "control unavailable or queue busy, abnormal or unknown"
    );
    Ok(())
}

fn tracked_state(status: &Value, ch: &str, tasks: &mut TaskScope) -> QueueState {
    let state = monitored_state(status, Some(ch));
    let id = status["queue"]["currentTaskId"]
        .as_str()
        .filter(|id| !id.is_empty())
        .or_else(|| {
            status["channels"]
                .as_array()?
                .iter()
                .find(|row| row["id"] == ch)?["queue"]["currentTaskId"]
                .as_str()
                .filter(|id| !id.is_empty())
        });
    tasks.observe(state, id)
}

// Pin the first observed task, but never authorize monitoring a replacement
// (or a newly started task) from the pre-lock lookup alone.
fn wait_initial(before: &Value, locked: &Value, ch: &str, tasks: &mut TaskScope) -> QueueState {
    let previous = tracked_state(before, ch, tasks);
    let current = tracked_state(locked, ch, tasks);
    match (previous, current) {
        (QueueState::Abnormal, _) | (_, QueueState::Abnormal) => QueueState::Abnormal,
        (QueueState::Unknown, _) | (QueueState::Idle, QueueState::Running) => QueueState::Unknown,
        _ => current,
    }
}

fn queue_summary(status: &Value, channel: Option<&str>) -> Value {
    state_summary(status, monitored_state(status, channel))
}

fn state_summary(status: &Value, state: QueueState) -> Value {
    let q = &status["queue"];
    json!({
        "state": state,
        "is_running": q["isRunning"].as_bool(),
        "has_abnormal": q["hasAbnormal"].as_bool(),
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
        Some(req) => Ok(Some(selection::select(status, Some(req))?.0)),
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
    if args["skills"] == true {
        return skills::discover(api, has_scripts, &reply, args, channel_filter.as_deref());
    }
    if args.get("game_name").is_some() || args.get("capability").is_some() {
        return assist::candidates(assist::inventory(&reply)?, args, channel_filter.as_deref());
    }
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
        "queue": queue_summary(&status, channel_filter.as_deref()),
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
    crate::anchors::validate_mask(region, white_text, mask, None)?;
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
    api: &impl binding::Inventory,
    channel_id: &str,
    raw: &Value,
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
                | "packs"
                | "conditions"
                | "color_blob"
                | "ocr"
                | "id"
                | "region"
                | "sha256"
                | "white_text"
                | "mask"
                | "stop_on_match"
                | "stop_script_only"
        )),
        "invalid stop_watch field"
    );
    let stop_on_match = match obj.get("stop_on_match") {
        None | Some(Value::Null) => true,
        Some(v) => v
            .as_bool()
            .context("stop_watch.stop_on_match must be boolean")?,
    };
    let stop_script_only = match obj.get("stop_script_only") {
        None | Some(Value::Null) => false,
        Some(v) => v
            .as_bool()
            .context("stop_watch.stop_script_only must be boolean")?,
    };

    let target = binding::observe(root, api, raw, Some(channel_id))?;

    let has_pack = obj.contains_key("pack");
    let has_packs = obj.contains_key("packs");
    let has_conditions = obj.contains_key("conditions");
    let has_single = obj.contains_key("region") || obj.contains_key("sha256");
    let has_blob = obj.contains_key("color_blob");
    let has_ocr = obj.contains_key("ocr");
    ensure!(
        !(has_pack && has_packs),
        "stop_watch cannot combine pack and packs"
    );
    ensure!(
        !(has_conditions && has_single),
        "stop_watch cannot combine conditions and single region+sha256"
    );
    ensure!(
        has_pack || has_packs || has_conditions || has_single || has_blob || has_ocr,
        "stop_watch requires at least one of: pack, packs, conditions, region+sha256, color_blob, or ocr"
    );

    let mut rules = Vec::new();
    let mut union_area: Option<[u32; 4]> = None;
    let mut extend_area = |r: [u32; 4]| {
        union_area = Some(match union_area {
            None => r,
            Some(prev) => crate::recognition::union_rect(prev, r),
        });
    };

    if has_pack || has_packs {
        let ids: Vec<String> = if has_pack {
            vec![queue::id(&obj["pack"])?.to_owned()]
        } else {
            let arr = obj["packs"]
                .as_array()
                .context("stop_watch.packs must be an array")?;
            ensure!(
                (1..=8).contains(&arr.len()),
                "stop_watch.packs must have 1..=8 entries"
            );
            arr.iter()
                .map(|v| queue::id(v).map(str::to_owned))
                .collect::<Result<Vec<_>>>()?
        };
        let mut loaded = Vec::with_capacity(ids.len());
        for key in ids {
            let mut program = crate::plugins::get(&key)?.program()?;
            let graph = program.graphs.remove(&key).context("missing root graph")?;
            ensure!(
                graph.size == Some(target.size),
                "stop_watch pack '{key}' size does not match target window"
            );
            let visual: Vec<&Node> = graph.nodes.iter().filter(|n| n.call.is_none()).collect();
            let a = crate::modules::nodes_area(visual)?;
            extend_area(a);
            loaded.push((key, graph));
        }
        rules.push(WatchRule::Packs(loaded));
    }

    if has_conditions {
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
        let a = anchors_area(&items)?;
        extend_area(a);
        rules.push(WatchRule::Anchors(items));
    } else if has_single {
        let mut single_map = serde_json::Map::new();
        for k in ["id", "region", "sha256", "white_text", "mask"] {
            if let Some(v) = obj.get(k) {
                single_map.insert(k.to_owned(), v.clone());
            }
        }
        let item = parse_anchor_watch(&single_map, "watch".into(), target.size)?;
        extend_area(item.region);
        rules.push(WatchRule::Anchors(vec![item]));
    }

    if has_blob {
        let raw_blob = obj["color_blob"]
            .as_object()
            .context("stop_watch.color_blob must be an object")?;
        let mut blob_val = Value::Object(raw_blob.clone());
        let id = blob_val
            .as_object_mut()
            .and_then(|m| m.remove("id"))
            .and_then(|v| v.as_str().map(str::to_owned))
            .unwrap_or_else(|| "color_blob".to_owned());
        let spec: crate::recognition::ColorBlobSpec = serde_json::from_value(blob_val)?;
        let area = spec.validate(target.size)?;
        extend_area(area);
        rules.push(WatchRule::ColorBlob {
            id,
            spec,
            region: area,
        });
    }

    if has_ocr {
        let ocr_obj = obj["ocr"]
            .as_object()
            .context("stop_watch.ocr must be an object")?;
        ensure!(
            ocr_obj.keys().all(|k| matches!(
                k.as_str(),
                "id" | "language" | "region" | "contains" | "white_text" | "ocr_scale"
            )),
            "invalid stop_watch.ocr field"
        );
        let id = ocr_obj
            .get("id")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .unwrap_or("ocr")
            .to_owned();
        let language = ocr_obj
            .get("language")
            .and_then(Value::as_str)
            .context("stop_watch.ocr.language required")?
            .to_owned();
        let white_text = ocr_obj
            .get("white_text")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let ocr_scale = crate::recognition::parse_ocr_scale(ocr_obj.get("ocr_scale"))?;
        let contains_arr = ocr_obj
            .get("contains")
            .and_then(Value::as_array)
            .context("stop_watch.ocr.contains array required")?;
        ensure!(
            (1..=16).contains(&contains_arr.len()),
            "stop_watch.ocr.contains must have 1..=16 entries"
        );
        let mut contains = Vec::with_capacity(contains_arr.len());
        for v in contains_arr {
            let s = v
                .as_str()
                .context("stop_watch.ocr.contains entries must be strings")?;
            ensure!(
                !s.trim().is_empty(),
                "stop_watch.ocr.contains entry must not be empty"
            );
            contains.push(s.to_owned());
        }
        let region: [u32; 4] = match ocr_obj.get("region") {
            Some(v) => serde_json::from_value(v.clone())?,
            None => [0, 0, target.size[0], target.size[1]],
        };
        ensure!(
            region[2] > 0
                && region[3] > 0
                && region[0].saturating_add(region[2]) <= target.size[0]
                && region[1].saturating_add(region[3]) <= target.size[1],
            "stop_watch.ocr.region outside window"
        );
        crate::recognition::resolve_ocr_scale(region[2], region[3], ocr_scale)?;
        crate::recognition::validate_mode(region, white_text, false, false, Some(&language))?;
        extend_area(region);
        rules.push(WatchRule::Ocr {
            id,
            language,
            white_text,
            contains,
            region,
            ocr_scale,
        });
    }

    let area = union_area.context("empty stop_watch area")?;
    Ok(PreparedWatch {
        target,
        spec: WatchSpec {
            rules,
            area,
            stop_on_match,
            stop_script_only,
        },
    })
}

fn prepare_pre_check(
    root: &Path,
    api: &impl binding::Inventory,
    channel_id: &str,
    raw: &Value,
) -> Result<PreparedPreCheck> {
    let obj = raw.as_object().context("pre_check must be a JSON object")?;
    ensure!(
        obj.keys()
            .all(|k| matches!(k.as_str(), "reject_if" | "require")),
        "pre_check only supports reject_if and require"
    );
    let reject_if = match obj.get("reject_if") {
        Some(v) if !v.is_null() => Some(prepare_watch(root, api, channel_id, v)?),
        _ => None,
    };
    let require = match obj.get("require") {
        Some(v) if !v.is_null() => Some(prepare_watch(root, api, channel_id, v)?),
        _ => None,
    };
    ensure!(
        reject_if.is_some() || require.is_some(),
        "pre_check requires reject_if or require"
    );
    Ok(PreparedPreCheck { reject_if, require })
}

fn check_watch_once(api: &Local, watch: &PreparedWatch) -> Result<Option<WatchHit>> {
    let area = watch.spec.area;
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
    // Evaluate cheap pixel/anchor/blob checks before OCR rules so fast paths stay sub-millisecond.
    for rule in &spec.rules {
        match rule {
            WatchRule::Anchors(items) => {
                for item in items {
                    let local = [
                        item.region[0] - area[0],
                        item.region[1] - area[1],
                        item.region[2],
                        item.region[3],
                    ];
                    if crate::anchors::anchor(img, local, item.white_text, item.mask)?.as_deref()
                        == Some(item.sha256.as_str())
                    {
                        return Ok(Some(item.id.clone()));
                    }
                }
            }
            WatchRule::Packs(packs) => {
                for (pack_id, graph) in packs {
                    for node in &graph.nodes {
                        if node.call.is_none()
                            && crate::modules::scene::matches_node(node, img, area)?
                        {
                            return Ok(Some(format!("{pack_id}::{}", node.id)));
                        }
                    }
                }
            }
            WatchRule::ColorBlob {
                id,
                spec: bspec,
                region,
            } => {
                let local = [
                    region[0] - area[0],
                    region[1] - area[1],
                    region[2],
                    region[3],
                ];
                let outcome =
                    crate::recognition::find_color_blob(img, bspec, local, [area[0], area[1]])?;
                if outcome.matched {
                    return Ok(Some(format!("color_blob::{id}")));
                }
            }
            WatchRule::Ocr { .. } => {}
        }
    }
    for rule in &spec.rules {
        if let WatchRule::Ocr {
            id,
            language,
            white_text,
            contains,
            region,
            ocr_scale,
        } = rule
        {
            let lx = region[0] - area[0];
            let ly = region[1] - area[1];
            let cropped = image::imageops::crop_imm(img, lx, ly, region[2], region[3]).to_image();
            if let Some(hit) = crate::recognition::ocr_contains_in_frame(
                &cropped,
                language,
                *white_text,
                [region[0], region[1]],
                None,
                contains,
                *ocr_scale,
                crate::recognition::OcrEngineMode::Auto,
            )? {
                let q = hit["query"].as_str().unwrap_or("");
                return Ok(Some(format!("ocr::{id}:{q}")));
            }
        }
    }
    Ok(None)
}

fn manual_stop(
    api: &impl Backend,
    channel_id: Option<&str>,
    poll: Duration,
    stop_script_only: bool,
    supports_stop_script_only: bool,
) -> Result<Value> {
    let (idle, queue, applied) = request_stop(
        api,
        channel_id,
        STOP_CONFIRM_WAIT,
        poll,
        stop_script_only,
        supports_stop_script_only,
        None,
    )?;
    Ok(json!({
        "action": "stop",
        "channel_id": channel_id,
        "reason": if idle { "stopped" } else { "stop_requested" },
        "stop_script_only_applied": applied,
        "queue_idle": idle,
        "queue": queue
    }))
}

fn request_stop<B: Backend>(
    api: &B,
    channel_id: Option<&str>,
    wait_limit: Duration,
    poll: Duration,
    stop_script_only: bool,
    supports_stop_script_only: bool,
    mut tasks: Option<&mut TaskScope>,
) -> Result<(bool, Value, bool)> {
    let mut stop_args = json!({"action": "stop"});
    if let Some(ch) = channel_id {
        stop_args["channel"] = json!(ch);
    }
    ensure!(
        !stop_script_only || supports_stop_script_only,
        "script-only stop unavailable; refusing broader stop"
    );
    let applied = stop_script_only && supports_stop_script_only;
    if applied {
        stop_args["stop_script_only"] = json!(true);
    }
    let receipt = api.call("yomori_tasks", stop_args)?;
    ensure!(
        receipt["ok"] != false
            && receipt["stopped"] != false
            && receipt["success"] != false
            && receipt["error"].is_null(),
        "stop unconfirmed; verify queue and input release"
    );
    let start = Instant::now();
    loop {
        let status = api.call("yomori_status", json!({"log_lines":0}))?;
        let state = match (channel_id, tasks.as_deref_mut()) {
            (Some(ch), Some(scope)) => tracked_state(&status, ch, scope),
            _ => reported_state(&status, channel_id),
        };
        if state != QueueState::Running || start.elapsed() >= wait_limit {
            return Ok((
                state == QueueState::Idle,
                state_summary(&status, state),
                applied,
            ));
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
    stop_script_only: bool,
    supports_stop_script_only: bool,
    stop_on_watch_match: bool,
    watch_stop_script_only: bool,
    stop_on_watch_error: bool,
    stall_timeout: Option<Duration>,
    stop_on_stall: bool,
    stall_threshold: f64,
    stall_sample_interval: Duration,
    phase: Phase,
    tasks: TaskScope,
}

fn monitor_queue<B, W, S>(
    api: &B,
    root: &Path,
    channel: &str,
    cfg: MonitorConfig,
    mut check_watch: W,
    mut sample_stall: S,
) -> Result<Value>
where
    B: Backend,
    W: FnMut() -> Result<Option<WatchHit>>,
    S: FnMut() -> Result<Option<image::RgbImage>>,
{
    let channel_id = Some(channel);
    let stop_file = root.join("STOP");
    let start = Instant::now();
    let mut phase = cfg.phase;
    let mut tasks = cfg.tasks;
    let mut checks = 0u32;
    let mut last_watch_error: Option<String> = None;
    let mut stall_baseline: Option<image::RgbImage> = None;
    let mut stall_since: Option<Instant> = None;
    let mut last_stall_sample: Option<Instant> = None;

    // Screen checks may take time. Revalidate the same queue immediately before
    // issuing a channel-scoped stop, then check the identity on its receipt too.
    let stop = |tasks: &mut TaskScope,
                phase: Phase,
                reason: &str,
                script_only: bool,
                checks: u32|
     -> Result<Value> {
        let fresh = api.call("yomori_status", json!({"log_lines":0}))?;
        let state = tracked_state(&fresh, channel, tasks);
        let (idle, queue, applied) = if state == QueueState::Running {
            request_stop(
                api,
                channel_id,
                cfg.stop_wait,
                cfg.poll,
                script_only,
                cfg.supports_stop_script_only,
                Some(tasks),
            )?
        } else {
            (
                phase.confirms_idle(state),
                state_summary(&fresh, state),
                false,
            )
        };
        let reason = match queue["state"].as_str() {
            Some("unknown") => "queue_unknown",
            Some("abnormal") => "queue_abnormal",
            _ => reason,
        };
        Ok(
            json!({"reason":reason, "stopped":state == QueueState::Running && idle,
            "stop_script_only_applied":applied, "queue_idle":idle,
            "elapsed_ms":start.elapsed().as_millis(), "checks":checks, "queue":queue}),
        )
    };

    loop {
        if stop_file.try_exists()? {
            return stop(
                &mut tasks,
                phase,
                "stopped_by_user",
                cfg.stop_script_only,
                checks,
            );
        }

        let status = api.call("yomori_status", json!({"log_lines":0}))?;
        let state = tracked_state(&status, channel, &mut tasks);
        let grace_left = cfg
            .start_grace
            .min(cfg.timeout)
            .saturating_sub(start.elapsed());
        if let Some(reason) = phase.observe_queue(state, grace_left.is_zero()) {
            return Ok(json!({
                "reason": reason,
                "queue_idle": phase.confirms_idle(state),
                "has_abnormal": status["queue"]["hasAbnormal"].as_bool(),
                "elapsed_ms": start.elapsed().as_millis(),
                "checks": checks,
                "queue": state_summary(&status, state),
                "last_watch_error": last_watch_error
            }));
        }

        // An accepted start is not evidence that the task ran. Do not trigger
        // a watch or issue a timeout stop against an unconfirmed task.
        if phase == Phase::Starting {
            thread::sleep(cfg.poll.min(grace_left));
            continue;
        }
        checks = checks.saturating_add(1);
        match check_watch() {
            Ok(Some(hit)) => {
                if cfg.stop_on_watch_match {
                    let mut out = stop(
                        &mut tasks,
                        phase,
                        "stop_watch_matched",
                        cfg.watch_stop_script_only || cfg.stop_script_only,
                        checks,
                    )?;
                    out["matched"] = json!(hit.matched);
                    out["transport"] = json!(hit.transport);
                    return Ok(out);
                }
                return Ok(json!({
                    "reason": "stop_watch_alert",
                    "matched": hit.matched,
                    "transport": hit.transport,
                    "stopped": false,
                    "queue_idle": false,
                    "elapsed_ms": start.elapsed().as_millis(),
                    "checks": checks,
                    "queue": queue_summary(&status, channel_id)
                }));
            }
            Ok(None) => {}
            Err(err) => {
                if cfg.stop_on_watch_error {
                    return stop(&mut tasks, phase, "watch_unavailable", true, checks);
                }
                last_watch_error = Some(err.to_string());
            }
        }

        if let Some(stall_limit) = cfg.stall_timeout
            && last_stall_sample.is_none_or(|t| t.elapsed() >= cfg.stall_sample_interval)
        {
            last_stall_sample = Some(Instant::now());
            match sample_stall() {
                Ok(Some(sample)) => {
                    let now = Instant::now();
                    if let Some(base) = &stall_baseline {
                        let diff = crate::vision::frame_diff(base, &sample);
                        if diff > cfg.stall_threshold {
                            stall_baseline = Some(sample);
                            stall_since = Some(now);
                        } else if let Some(since) = stall_since
                            && since.elapsed() >= stall_limit
                        {
                            let stalled_secs = since.elapsed().as_secs_f64();
                            if cfg.stop_on_stall {
                                let mut out = stop(
                                    &mut tasks,
                                    phase,
                                    "screen_stalled",
                                    cfg.stop_script_only,
                                    checks,
                                )?;
                                out["stalled_secs"] = json!((stalled_secs * 10.0).round() / 10.0);
                                out["frame_diff"] = json!((diff * 10000.0).round() / 10000.0);
                                out["last_watch_error"] = json!(last_watch_error);
                                return Ok(out);
                            }
                            return Ok(json!({
                                "reason": "screen_stalled",
                                "stopped": false,
                                "stalled_secs": (stalled_secs * 10.0).round() / 10.0,
                                "frame_diff": (diff * 10000.0).round() / 10000.0,
                                "queue_idle": false,
                                "elapsed_ms": start.elapsed().as_millis(),
                                "checks": checks,
                                "queue": queue_summary(&status, channel_id),
                                "last_watch_error": last_watch_error
                            }));
                        }
                    } else {
                        stall_baseline = Some(sample);
                        stall_since = Some(now);
                    }
                }
                Ok(None) => {}
                Err(err) => {
                    last_watch_error = Some(err.to_string());
                }
            }
        }

        if start.elapsed() >= cfg.timeout {
            if cfg.stop_on_timeout {
                let mut out = stop(&mut tasks, phase, "timeout", cfg.stop_script_only, checks)?;
                out["last_watch_error"] = json!(last_watch_error);
                return Ok(out);
            }
            return Ok(json!({
                "reason": "timeout",
                "stopped": false,
                "queue_idle": false,
                "elapsed_ms": start.elapsed().as_millis(),
                "checks": checks,
                "queue": queue_summary(&status, channel_id),
                "last_watch_error": last_watch_error
            }));
        }

        let remaining = cfg.timeout.saturating_sub(start.elapsed());
        thread::sleep(cfg.poll.min(remaining));
    }
}

fn evaluate_post_check<F>(
    post_check: Option<&PreparedPreCheck>,
    mut check_watch: F,
    out: &mut Value,
) -> Result<()>
where
    F: FnMut(&PreparedWatch) -> Result<Option<WatchHit>>,
{
    let Some(pc) = post_check else {
        return Ok(());
    };
    if out["reason"] != "completed" {
        return Ok(());
    }
    if let Some(rej) = &pc.reject_if
        && let Some(hit) = check_watch(rej)?
    {
        out["reason"] = json!("post_check_rejected");
        out["post_check_ok"] = json!(false);
        out["post_check_matched"] = json!(hit.matched);
        out["post_check_transport"] = json!(hit.transport);
        return Ok(());
    }
    if let Some(req) = &pc.require
        && check_watch(req)?.is_none()
    {
        out["reason"] = json!("post_check_unmet");
        out["post_check_ok"] = json!(false);
        return Ok(());
    }
    out["post_check_ok"] = json!(true);
    Ok(())
}

pub fn run(args: &Value) -> Result<Value> {
    if args["action"] == "help" {
        ensure!(
            args.as_object().is_some_and(|m| m.len() == 1),
            "help takes no other fields"
        );
        return Ok(
            json!({"offline":true,"start":"默认同步 300 秒，长任务显式 wait:false。用 start_reply.batchId 查询。",
            "recovery":"每款游戏独立切换前查 script_patrol check 的 resource_guard。异常后用 run(detail:true) 核对 diagnosis、脚本和释放；只在确认漏领且有本机配方时调用 script_recover。按返回的批次等待并验收，不重启整套。",
            "run":"channel_id；可选 batch_id、run_id、detail、after_seq。按 currentRunId 确认当前实例，不使用巡检 run_id。",
            "wait_events":"channel_id + batch_id 或 run_id；after_seq 传 next_seq，timeout_ms 1..15000。只等待，不停止。",
            "transfer":"同一常驻 MCP，full，channel_id、batch_id、run_id、task ID、confirm_input:true。不要与旧巡检混用。",
            "review_handoff":"review 预约自然退出验收；handoff 申请停止当前脚本交接。均需 task_digest，受理后等 handoff 并复核 scriptExited/gameAlive/inputReleased。",
            "input":"交接中 game_input 需 channel_id、process_exe、auto_connect:false、单步 click/key；handoff 对象含 batch_id、run_id、task、window_id、window_generation、confirm_released:true。",
            "decision":"continue/skip/restart 另需 confirm_released:true。restart 从头执行，另传 task_digest 和 confirm_restart:true，不支持断点恢复。",
            "safety":"交接最长 120 秒；不明回执只查状态。运行结束或跳过不证明领奖。"}),
        );
    }
    let root = packs::home()?;
    let full = access::is_full_access_in(&root)?;
    let api = Local::new()?;
    let proto = api.protocol()?;
    ensure!(proto.tasks, "Yomori yomori_tasks tool unavailable");
    ensure!(
        args.get("recovery_internal").is_none(),
        "internal flags are not accepted"
    );
    if args["action"] == "recover_rewards" {
        ensure!(
            full && proto.run_status && proto.wait_events && args["confirm_input"] == true,
            "recovery needs full access, confirmed input and controller run evidence"
        );
        return claims::run(&root, &api, args);
    }
    if let Some(mut result) = transfer::route(&root, &api, &proto, args, full)? {
        if matches!(args["action"].as_str(), Some("run" | "wait_events")) {
            diagnosis::annotate(&root, &mut result);
            claims::annotate(&root, &mut result);
        }
        return Ok(result);
    }
    if args.get("task_digest").is_some() {
        assist::validate(args, proto.tasks_stop_script_only)?;
    }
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
    let stop_script_only = args
        .get("stop_script_only")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let stall_timeout = match args.get("stall_timeout_secs") {
        None | Some(Value::Null) => None,
        Some(v) => {
            let s = v
                .as_u64()
                .context("stall_timeout_secs must be an integer")?;
            ensure!(
                (10..=1800).contains(&s),
                "stall_timeout_secs must be 10..=1800"
            );
            Some(Duration::from_secs(s))
        }
    };
    let stop_on_stall = args
        .get("stop_on_stall")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let stall_threshold = match args.get("stall_threshold") {
        None | Some(Value::Null) => 0.003f64,
        Some(v) => {
            let th = v.as_f64().context("stall_threshold must be a number")?;
            ensure!(
                th.is_finite() && (0.0005..=0.05).contains(&th),
                "stall_threshold must be 0.0005..=0.05"
            );
            th
        }
    };
    if args["include_image"] == true {
        crate::vision::EncodeOpts::from_args(args)?;
    }

    match action {
        "status" => {
            let mut out = status_with_backend(&api, &root, args, proto.window_v2)?;
            let ch = out["channel_id"].as_str().map(str::to_owned);
            attach_optional_image(&root, &api, ch.as_deref(), args, &mut out);
            Ok(out)
        }
        "stop" => {
            ensure!(
                full || confirm,
                "confirm_input: true required to stop Yomori queue in standard mode"
            );
            let status = api.call("yomori_status", json!({"log_lines":0}))?;
            let channel_id = resolve_optional_channel(&status, args)?;
            let mut out = manual_stop(
                &api,
                channel_id.as_deref(),
                Duration::from_millis(poll_ms),
                stop_script_only,
                proto.tasks_stop_script_only,
            )?;
            if let Some(windows) =
                summarize_channel_windows(&api, proto.window_v2, channel_id.as_deref())
            {
                out["remaining_windows"] = json!(windows);
            }
            attach_optional_image(&root, &api, channel_id.as_deref(), args, &mut out);
            Ok(out)
        }
        "wait" => {
            let has_watch = args.get("stop_watch").is_some();
            if has_watch || stop_on_timeout || stop_on_stall {
                ensure!(
                    full || confirm,
                    "confirm_input: true required for wait with stop_watch, stop_on_timeout, or stop_on_stall in standard mode"
                );
            }
            let before = api.call("yomori_status", json!({"log_lines":0}))?;
            let channel_id = wait_channel(&before, args)?;
            let ch = channel_id.as_str();
            let _lock = dispatch::dispatch_lock_for(&root, Some(ch))?;
            let status = api.call("yomori_status", json!({"log_lines":0}))?;
            let finish = |mut out: Value| {
                out["action"] = json!("wait");
                out["channel_id"] = json!(ch);
                if let Some(windows) = summarize_channel_windows(&api, proto.window_v2, Some(ch)) {
                    out["remaining_windows"] = json!(windows);
                }
                attach_optional_image(&root, &api, Some(ch), args, &mut out);
                out
            };
            let mut tasks = TaskScope::default();
            let initial = wait_initial(&before, &status, ch, &mut tasks);
            let mut phase = Phase::Waiting;
            if let Some(reason) = phase.observe_queue(initial, true)
                && (initial != QueueState::Idle || !root.join("STOP").try_exists()?)
            {
                return Ok(finish(json!({
                    "queue_idle":initial == QueueState::Idle, "reason":reason,
                    "queue":state_summary(&status, initial), "checks":0, "elapsed_ms":0,
                    "has_abnormal":status["queue"]["hasAbnormal"].as_bool()
                })));
            }
            let watch = if let Some(raw_watch) = args.get("stop_watch") {
                Some(prepare_watch(&root, &api, ch, raw_watch)?)
            } else {
                None
            };
            let post_check = if let Some(raw_post) = args.get("post_check")
                && !raw_post.is_null()
            {
                Some(prepare_pre_check(&root, &api, ch, raw_post)?)
            } else {
                None
            };
            let stall_target = stall_target(&root, &api, ch, args, stall_timeout, watch.as_ref());
            let stop_on_watch_match = watch.as_ref().is_none_or(|w| w.spec.stop_on_match);
            let watch_stop_script_only = watch.as_ref().is_some_and(|w| w.spec.stop_script_only);
            let mut out = monitor_queue(
                &api,
                &root,
                ch,
                MonitorConfig {
                    timeout: Duration::from_secs(timeout_secs),
                    poll: Duration::from_millis(poll_ms),
                    start_grace: Duration::from_millis(0),
                    stop_wait: STOP_CONFIRM_WAIT,
                    stop_on_timeout,
                    stop_script_only,
                    supports_stop_script_only: proto.tasks_stop_script_only,
                    stop_on_watch_match,
                    watch_stop_script_only,
                    stop_on_watch_error: false,
                    stall_timeout,
                    stop_on_stall,
                    stall_threshold,
                    stall_sample_interval: Duration::from_secs(2),
                    phase,
                    tasks,
                },
                || match &watch {
                    Some(w) => check_watch_once(&api, w),
                    None => Ok(None),
                },
                || match &stall_target {
                    Some(t) => sample_stall_frame(&api, t),
                    None => Ok(None),
                },
            )?;
            evaluate_post_check(post_check.as_ref(), |w| check_watch_once(&api, w), &mut out)?;
            Ok(finish(out))
        }
        "start" => {
            let wait = args.get("wait").and_then(Value::as_bool).unwrap_or(true);
            ensure!(
                wait || args.get("stop_watch").is_none(),
                "stop_watch requires wait: true"
            );
            ensure!(
                wait || args.get("post_check").is_none(),
                "post_check requires wait: true"
            );
            ensure!(
                wait || stall_timeout.is_none(),
                "stall_timeout_secs requires wait: true"
            );
            let watch_raw = args.get("stop_watch").cloned();
            let pre_check_raw = args.get("pre_check").cloned();
            let post_check_raw = args.get("post_check").cloned();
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
                |ch| {
                    let prepared_watch = match &watch_raw {
                        Some(raw) => Some(prepare_watch(&root, &api, ch, raw)?),
                        None => None,
                    };
                    let prepared_post = match &post_check_raw {
                        Some(raw) if !raw.is_null() => {
                            Some(prepare_pre_check(&root, &api, ch, raw)?)
                        }
                        _ => None,
                    };
                    let pre = match &pre_check_raw {
                        Some(raw) if !raw.is_null() => {
                            Some(prepare_pre_check(&root, &api, ch, raw)?)
                        }
                        _ => None,
                    };
                    if let Some(pc) = pre {
                        if let Some(rej) = &pc.reject_if
                            && let Some(hit) = check_watch_once(&api, rej)?
                        {
                            return Ok(PreStartResult::Rejected(json!({
                                "reason": "pre_check_rejected",
                                "matched": hit.matched,
                                "transport": hit.transport
                            })));
                        }
                        if let Some(req) = &pc.require
                            && check_watch_once(&api, req)?.is_none()
                        {
                            return Ok(PreStartResult::Rejected(json!({
                                "reason": "pre_check_unmet"
                            })));
                        }
                    }
                    Ok(PreStartResult::Proceed((prepared_watch, prepared_post)))
                },
            )?;
            let (start_reply, pre_outcome) = start_reply;
            let (prepared_watch, prepared_post) = match pre_outcome {
                PreStartResult::Proceed(pair) => pair,
                PreStartResult::Rejected(mut info) => {
                    info["action"] = json!("start");
                    info["channel_id"] = json!(channel_id);
                    info["started"] = json!(false);
                    // No dispatch; the pre-check itself cannot certify queue state.
                    info["queue_idle"] = json!(false);
                    info["input_handed_off"] = json!(false);
                    return Ok(info);
                }
            };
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
            let stall_target = stall_target(
                &root,
                &api,
                &channel_id,
                args,
                stall_timeout,
                prepared_watch.as_ref(),
            );
            let stop_on_watch_match = prepared_watch.as_ref().is_none_or(|w| w.spec.stop_on_match);
            let watch_stop_script_only = prepared_watch
                .as_ref()
                .is_some_and(|w| w.spec.stop_script_only);
            let mut out = monitor_queue(
                &api,
                &root,
                &channel_id,
                MonitorConfig {
                    timeout: Duration::from_secs(timeout_secs),
                    poll: Duration::from_millis(poll_ms),
                    start_grace: START_GRACE_DEFAULT,
                    stop_wait: STOP_CONFIRM_WAIT,
                    stop_on_timeout,
                    stop_script_only,
                    supports_stop_script_only: proto.tasks_stop_script_only,
                    stop_on_watch_match,
                    watch_stop_script_only,
                    stop_on_watch_error: args.get("task_digest").is_some(),
                    stall_timeout,
                    stop_on_stall,
                    stall_threshold,
                    stall_sample_interval: Duration::from_secs(2),
                    phase: Phase::Starting,
                    tasks: if args.get("task_digest").is_some() {
                        TaskScope::pinned(resolved[0].task_id.clone())
                    } else {
                        TaskScope::dispatched(resolved.iter().map(|t| t.task_id.clone()).collect())
                    },
                },
                || match &prepared_watch {
                    Some(w) => check_watch_once(&api, w),
                    None => Ok(None),
                },
                || match &stall_target {
                    Some(t) => sample_stall_frame(&api, t),
                    None => Ok(None),
                },
            )?;
            evaluate_post_check(
                prepared_post.as_ref(),
                |w| check_watch_once(&api, w),
                &mut out,
            )?;
            out["action"] = json!("start");
            out["batch_id"] = start_reply["batchId"].clone();
            out["rewards_verified"] = json!(false);
            out["channel_id"] = json!(channel_id);
            out["started_tasks"] = json!(started_summary);
            out["input_handed_off"] = json!(true);
            if let Some(windows) =
                summarize_channel_windows(&api, proto.window_v2, Some(&channel_id))
            {
                out["remaining_windows"] = json!(windows);
            }
            attach_optional_image(&root, &api, Some(&channel_id), args, &mut out);
            Ok(out)
        }
        other => bail!("unsupported action '{other}'"),
    }
}

fn status_with_backend<B: Backend>(
    api: &B,
    root: &Path,
    args: &Value,
    has_window_v2: bool,
) -> Result<Value> {
    let status = api.call("yomori_status", json!({"log_lines": 5}))?;
    let channel_id = resolve_optional_channel(&status, args)?;
    let effective_ch = channel_id
        .clone()
        .or_else(|| selection::select(&status, None).ok().map(|(id, _)| id));
    let stop_exists = root.join("STOP").try_exists()?;
    let input_pending = match channel_id.as_deref() {
        Some(ch) => {
            dispatch::input_pending_path(root, None).try_exists()?
                || dispatch::input_pending_path(root, Some(ch)).try_exists()?
        }
        None => dispatch::has_any_input_pending(root)?,
    };
    let state = reported_state(&status, channel_id.as_deref());
    let mut out = json!({
        "action": "status",
        "channel_id": channel_id,
        "control_allowed": status["controlAllowed"] == true,
        "resource_guard": system_resources::Guard::parse(args.get("resource_guard"))?.check(),
        "reward_recovery_pending": claims::pending(root)?,
        "queue_idle": state == QueueState::Idle,
        "queue": state_summary(&status, state),
        "markers": {
            "stop": stop_exists,
            "input_pending": input_pending
        }
    });
    if let Some(locked) = channel_input_locked(&status, effective_ch.as_deref()) {
        out["input_locked"] = json!(locked);
    }
    if let Some(windows) = summarize_channel_windows(api, has_window_v2, effective_ch.as_deref()) {
        out["active_windows"] = json!(windows);
    }
    let log_tail = recent_log_tail(&status);
    if !log_tail.is_empty() {
        out["recent_logs"] = json!(log_tail);
    }
    Ok(out)
}

enum PreStartResult<W> {
    Proceed(W),
    Rejected(Value),
}

#[allow(clippy::type_complexity)]
fn start_checked<B, P, V, W>(
    api: &B,
    root: &Path,
    args: &Value,
    full: bool,
    prepare_channel: P,
    validate_watch: V,
) -> Result<(
    String,
    Vec<ResolvedTask>,
    (Value, PreStartResult<W>),
    std::fs::File,
)>
where
    B: Backend,
    P: FnOnce(&str) -> Result<()>,
    V: FnOnce(&str) -> Result<PreStartResult<W>>,
{
    let confirm = args["confirm_input"] == true;
    ensure!(
        full || confirm,
        "confirm_input: true required to start Yomori script tasks in standard mode"
    );
    ensure!(!root.join("STOP").try_exists()?, "stopped");

    let refs = collect_requested_refs(args)?;
    let status = api.call("yomori_status", json!({"log_lines":0}))?;
    if args["patrol"] == true {
        ensure!(
            status["controlAllowed"] == true,
            "Yomori control is currently unavailable"
        );
    } else {
        require_idle(&status, None)?;
    }
    let channel_filter = resolve_optional_channel(&status, args)?;

    let mut list_req = json!({"action": "list"});
    if let Some(ch) = &channel_filter {
        list_req["channel"] = json!(ch);
    }
    let list_reply = api.call("yomori_tasks", list_req)?;
    let (channel_id, resolved) = if args.get("task_digest").is_some() {
        let channel = channel_filter.context("channel_id required")?;
        let task = assist::verify(assist::inventory(&list_reply)?, args, &channel)?;
        (channel, vec![task])
    } else {
        let rows = list_reply["tasks"]
            .as_array()
            .context("missing tasks array from yomori_tasks")?;
        resolve_task_refs(rows, &refs, channel_filter.as_deref())?
    };
    let (lock, marker) = dispatch::dispatch_guard_for(root, Some(&channel_id))?;
    let access = if args["patrol"] == true {
        let lane = patrol::snapshot(api, &channel_id, &resolved[0].task_id)?;
        patrol::check_lane(&lane, &channel_id)?;
        Access::PatrolPreflight
    } else {
        Access::Input {
            allow_parallel: false,
        }
    };

    prepare_channel(&channel_id)?;
    channel_ready(api, &channel_id, access)?;

    // Validate stop_watch & evaluate pre_check BEFORE dispatching start so invalid specs
    // or blocked screens (e.g., modal popups) never launch scripts.
    let pre_outcome = validate_watch(&channel_id)?;
    if matches!(pre_outcome, PreStartResult::Rejected(_)) {
        return Ok((channel_id, resolved, (Value::Null, pre_outcome), lock));
    }

    if args.get("task_digest").is_some() {
        // The task can be edited while the channel connects or the entry screen is checked.
        let latest = api.call(
            "yomori_tasks",
            json!({"action":"list","channel":channel_id}),
        )?;
        assist::verify(assist::inventory(&latest)?, args, &channel_id)?;
    }
    let task_ids: Vec<&str> = resolved.iter().map(|t| t.task_id.as_str()).collect();
    let guard = claims::preflight(root, &channel_id, &task_ids, args.get("resource_guard"))?;
    if guard["guard_ok"] != true {
        let blocked = json!({"reason":"resource_guard_rejected","resource_guard":guard});
        return Ok((
            channel_id,
            resolved,
            (Value::Null, PreStartResult::Rejected(blocked)),
            lock,
        ));
    }
    let logs = diagnosis::baseline(root, &channel_id, &task_ids);
    let start_reply = submission::dispatch(
        api,
        root,
        &channel_id,
        &resolved,
        args,
        json!({
            "action": "start",
            "channel": channel_id,
            "tasks": task_ids
        }),
        &marker,
    )?;
    diagnosis::save(root, &channel_id, &start_reply, logs);
    Ok((channel_id, resolved, (start_reply, pre_outcome), lock))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    #[test]
    fn watch_and_stall_sampling_only_use_the_selected_inventory() -> Result<()> {
        struct Snapshot(std::cell::Cell<usize>);
        impl binding::Inventory for Snapshot {
            fn status(&self) -> Result<Value> {
                self.0.set(self.0.get() + 1);
                Ok(json!({"channels":[{"id":"lane","name":"missing"}]}))
            }
            fn registration(
                &self,
                _: &Path,
                _: &str,
            ) -> Result<Option<crate::targets::StoredTarget>> {
                panic!("not a registered alias")
            }
            fn supports_windows(&self) -> Result<bool> {
                Ok(false)
            }
            fn list(&self, _: &str, _: Option<&str>) -> Result<Value> {
                panic!("no enumeration")
            }
        }
        let api = Snapshot(std::cell::Cell::new(0));
        let root = Path::new(".");
        let args = json!({"require":{"region":[0,0,16,16],"sha256":"a".repeat(64)}});
        assert!(stall_target(root, &api, "lane", &args, None, None).is_none());
        assert_eq!(api.0.get(), 0);
        let check = prepare_pre_check(root, &api, "lane", &args)?;
        let sample = stall_target(
            root,
            &api,
            "lane",
            &args,
            Some(Duration::from_secs(10)),
            check.require.as_ref(),
        )
        .unwrap();
        assert_eq!(sample.channel_id, "lane");
        assert_eq!(api.0.get(), 1);
        assert!(prepare_pre_check(root, &api, "missing", &args).is_err());
        Ok(())
    }

    struct MockYomori {
        status_seq: RefCell<Vec<Value>>,
        tasks_reply: Value,
        start_reply: Option<Value>,
        scripts_reply: Value,
        calls: RefCell<Vec<(String, Value)>>,
    }

    impl MockYomori {
        fn new(statuses: Vec<Value>) -> Self {
            Self {
                status_seq: RefCell::new(statuses),
                start_reply: Some(json!({"started": true})),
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
                    Some("start") => self.start_reply.clone().context("missing receipt"),
                    Some("stop") => Ok(json!({"stopped": true})),
                    _ => bail!("unexpected action"),
                },
                "yomori_scripts" => Ok(self.scripts_reply.clone()),
                "yomori_window" => Ok(json!({
                    "windows": [
                        {"processExe": "explorer.exe", "className": "Shell_TrayWnd", "visible": true, "title": "", "width": 1920, "height": 40},
                        {"processExe": "Client-Win64-Shipping.exe", "className": "UnrealWindow", "visible": true, "title": "Wuthering Waves", "clientWidth": 1920, "clientHeight": 1080}
                    ]
                })),
                _ => bail!("unexpected tool {name}"),
            }
        }
    }

    fn status_json(running: bool) -> Value {
        json!({
            "controlAllowed": true,
            "queue": {
                "isRunning": running,
                "channelId": if running { "ch2" } else { "" },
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
                    "inputLocked": true,
                    "clientMode": "direct_gpu",
                    "width": 1920,
                    "height": 1080
                }
            ]
        })
    }

    #[test]
    fn skill_discovery_on_legacy_controller_never_dispatches() -> Result<()> {
        let mock = MockYomori::new(vec![status_json(false)]);
        let out = list_tasks_with_backend(
            &mock,
            false,
            &json!({"skills":true,"channel_id":"ch2","game_name":"Auto"}),
        )?;
        assert_eq!(out["task_count"], 1);
        assert_eq!(out["tasks"][0]["source"], "name_only");
        assert!(
            mock.calls
                .borrow()
                .iter()
                .all(|(name, args)| name == "yomori_status"
                    || (name == "yomori_tasks" && args["action"] == "list"))
        );
        Ok(())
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
    fn pinned_assist_rechecks_the_list_and_dispatches_exactly_one_id() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let mock = MockYomori::new(vec![status_json(false)]);
        let found = list_tasks_with_backend(
            &mock,
            true,
            &json!({
                "channel_id":"ch2","game_name":"Auto","capability":"Battle"
            }),
        )?;
        let one = &found["tasks"][0];
        let request = json!({"task":one["task_id"],"channel_id":one["channel_id"],
            "task_digest":one["task_digest"],"confirm_input":true,"stop_script_only":true,
            "pre_check":{"require":{"process_exe":"example.exe"}},"stop_watch":{"process_exe":"example.exe"}});
        assist::validate(&request, true)?;
        mock.calls.borrow_mut().clear();
        let (_ch, _tasks, _reply, _lock) = start_checked(
            &mock,
            tmp.path(),
            &request,
            false,
            |_| Ok(()),
            |_| Ok(PreStartResult::Proceed(())),
        )?;
        let calls = mock.calls.borrow();
        let requests: Vec<_> = calls
            .iter()
            .filter(|(name, _)| name == "yomori_tasks")
            .map(|(_, v)| v)
            .collect();
        assert_eq!(requests.len(), 3);
        assert_eq!(requests[0]["action"], "list");
        assert_eq!(requests[1]["action"], "list");
        assert_eq!(
            *requests[2],
            json!({"action":"start","channel":"ch2","tasks":["t_auto_battle"]})
        );
        Ok(())
    }

    #[test]
    fn ordinary_start_never_hands_off_a_refusal_or_retries_a_lost_reply() -> Result<()> {
        for wait in [true, false] {
            for reply in [
                Some(json!({"started":false})),
                Some(json!({"started":true,"ok":false})),
                Some(json!({"success":false})),
                Some(json!({"error":"refused"})),
                None,
            ] {
                let tmp = tempfile::tempdir()?;
                let mut mock = MockYomori::new(vec![status_json(false)]);
                let expected = if reply.is_some() {
                    "start rejected"
                } else {
                    "dispatch unconfirmed"
                };
                mock.start_reply = reply;
                let result = start_checked(
                    &mock,
                    tmp.path(),
                    &json!({"task":"t_daily","wait":wait}),
                    true,
                    |_| Ok(()),
                    |_| Ok(PreStartResult::Proceed(())),
                );
                let Err(error) = result else {
                    panic!("unexpected handoff")
                };
                assert!(error.to_string().contains(expected), "{error}");
                assert!(dispatch::has_any_input_pending(tmp.path())?);
                let retry = start_checked(
                    &mock,
                    tmp.path(),
                    &json!({"task":"t_daily","wait":wait}),
                    true,
                    |_| Ok(()),
                    |_| Ok(PreStartResult::Proceed(())),
                );
                assert!(matches!(retry, Err(e) if e.to_string().contains("unresolved operation")));
                assert_eq!(
                    mock.calls
                        .borrow()
                        .iter()
                        .filter(|(_, a)| a["action"] == "start")
                        .count(),
                    1
                );
            }
        }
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
                |_| Ok(PreStartResult::Proceed(())),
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
                |_| Ok(PreStartResult::Proceed(())),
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
                |_| Ok(PreStartResult::Proceed(())),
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
                |_| Ok(PreStartResult::Proceed(())),
            )
            .is_err()
        );
        // The pre-check can race with another queue start. Re-read before dispatch.
        let changed = MockYomori::new(vec![status_json(false)]);
        assert!(
            start_checked(
                &changed,
                root,
                &json!({"task":"t_daily"}),
                true,
                |_| Ok(()),
                |_| {
                    *changed.status_seq.borrow_mut() = vec![status_json(true)];
                    Ok(PreStartResult::Proceed(()))
                }
            )
            .is_err()
        );
        assert!(
            !changed
                .calls
                .borrow()
                .iter()
                .any(|(_, a)| a["action"] == "start")
        );
        // Ambiguous task name without channel fails; with channel succeeds
        assert!(
            start_checked(
                &mock,
                root,
                &json!({"task": "Shared Name"}),
                true,
                |_| Ok(()),
                |_| Ok(PreStartResult::Proceed(())),
            )
            .is_err()
        );
        // Pre-check rejection must prevent dispatching yomori_tasks start!
        let pre_mock = MockYomori::new(vec![status_json(false)]);
        let (_, _, (_, pre_res), _lock0) = start_checked(
            &pre_mock,
            root,
            &json!({"channel": "Gamer2", "task": "Shared Name"}),
            true,
            |_| Ok(()),
            |_| {
                Ok(PreStartResult::<()>::Rejected(json!({
                    "reason": "pre_check_rejected",
                    "matched": "ocr::guide:战斗引导"
                })))
            },
        )
        .unwrap();
        assert!(matches!(pre_res, PreStartResult::Rejected(_)));
        assert!(
            !pre_mock
                .calls
                .borrow()
                .iter()
                .any(|(t, a)| t == "yomori_tasks" && a["action"] == "start")
        );
        drop(_lock0);

        let (ch, tasks, _, _lock) = start_checked(
            &mock,
            root,
            &json!({"channel": "Gamer2", "task": "Shared Name"}),
            true,
            |_| Ok(()),
            |_| Ok(PreStartResult::Proceed(())),
        )
        .unwrap();
        assert_eq!(ch, "ch2");
        assert_eq!(tasks[0].task_id, "t_dup2");

        // Host path sanitization & color_blob watch matching
        let cleaned = sanitize_log_line(r"Starting D:\private\runner.py with C:\Users\alice\a.log");
        assert!(!cleaned.contains("D:\\private"));
        assert!(!cleaned.contains("C:\\Users"));
        assert!(cleaned.contains("<host_path>"));

        let mut frame = image::RgbImage::new(60, 40);
        for y in 10..20 {
            for x in 15..25 {
                frame.put_pixel(x, y, image::Rgb([250, 120, 10]));
            }
        }
        let blob_spec = crate::recognition::ColorBlobSpec {
            search_region: Some([0, 0, 60, 40]),
            rgb_min: Some([220, 90, 0]),
            rgb_max: Some([255, 160, 40]),
            hsv_min: None,
            hsv_max: None,
            min_area: 50,
            max_area: None,
            aspect_range: None,
            min_fill_ratio: None,
            select: "largest".into(),
            reference_point: None,
            max_drift_px: 4.0,
        };
        let watch = WatchSpec {
            rules: vec![WatchRule::ColorBlob {
                id: "s_badge".into(),
                spec: blob_spec,
                region: [0, 0, 60, 40],
            }],
            area: [0, 0, 60, 40],
            stop_on_match: true,
            stop_script_only: false,
        };
        assert_eq!(
            match_watch_frame(&watch, &frame, [0, 0, 60, 40])
                .unwrap()
                .as_deref(),
            Some("color_blob::s_badge")
        );
    }

    #[test]
    fn incomplete_or_abnormal_queue_never_confirms_idle_or_completion() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        for (queue, state, reason) in [
            (json!({}), "unknown", "queue_unknown"),
            (json!({"isRunning":false}), "unknown", "queue_unknown"),
            (
                json!({"isRunning":null,"hasAbnormal":false}),
                "unknown",
                "queue_unknown",
            ),
            (
                json!({"isRunning":"false","hasAbnormal":false}),
                "unknown",
                "queue_unknown",
            ),
            (
                json!({"isRunning":true,"hasAbnormal":0}),
                "unknown",
                "queue_unknown",
            ),
            (
                json!({"isRunning":false,"hasAbnormal":true}),
                "abnormal",
                "queue_abnormal",
            ),
            (
                json!({"isRunning":true,"hasAbnormal":true}),
                "abnormal",
                "queue_abnormal",
            ),
        ] {
            let mut status = status_json(false);
            status["queue"] = queue;
            let m = MockYomori::new(vec![status]);
            let out = status_with_backend(&m, tmp.path(), &json!({}), false)?;
            assert_eq!(out["queue_idle"], false);
            assert_eq!(out["queue"]["state"], state);
            assert!(
                start_checked(
                    &m,
                    tmp.path(),
                    &json!({"task":"t_daily"}),
                    true,
                    |_| Ok(()),
                    |_| Ok(PreStartResult::Proceed(()))
                )
                .is_err()
            );
            let mut cfg = monitor_config(Duration::ZERO, true);
            cfg.stop_wait = Duration::ZERO;
            let out = monitor_queue(
                &m,
                tmp.path(),
                "ch2",
                cfg,
                || panic!("no watch on uncertain state"),
                || panic!("no capture"),
            )?;
            assert_eq!(out["reason"], reason);
            assert_eq!(out["queue_idle"], false);
            assert!(
                !m.calls
                    .borrow()
                    .iter()
                    .any(|(name, _)| name == "yomori_tasks")
            );
            assert!(
                !request_stop(
                    &m,
                    Some("ch2"),
                    Duration::ZERO,
                    Duration::ZERO,
                    true,
                    true,
                    None
                )?
                .0
            );
        }
        Ok(())
    }

    #[test]
    fn wait_rechecks_the_same_task_under_lock() {
        let mut running = status_json(true);
        running["queue"]["currentTaskId"] = json!("first");
        let mut replaced = running.clone();
        replaced["queue"]["currentTaskId"] = json!("next");
        let idle = status_json(false);
        let check = |before: &Value, locked: &Value| {
            wait_initial(before, locked, "ch2", &mut TaskScope::default())
        };
        assert_eq!(check(&running, &running), QueueState::Running);
        assert_eq!(check(&running, &replaced), QueueState::Unknown);
        assert_eq!(check(&idle, &running), QueueState::Unknown);
        assert_eq!(check(&running, &idle), QueueState::Idle);
        replaced["queue"]["channelId"] = json!("ch1");
        assert_eq!(check(&running, &replaced), QueueState::Unknown);
    }

    #[test]
    fn wait_binds_initial_owner_and_rejects_conflicting_local_identity() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let mut status = status_json(true);
        let bound = wait_channel(&status, &json!({}))?;
        assert_eq!(bound, "ch2");
        status["queue"]["channelId"] = json!("ch1");
        let mock = MockYomori::new(vec![status, status_json(false)]);
        let out = monitor_queue(
            &mock,
            tmp.path(),
            &bound,
            monitor_config(Duration::ZERO, true),
            || panic!("wrong channel"),
            || panic!("wrong channel"),
        )?;
        assert_eq!(out["reason"], "queue_unknown");
        assert_eq!(mock.calls.borrow().len(), 1);
        let mut status = status_json(true);
        status["queue"]["channelId"] = Value::Null;
        status["channels"][0]["agentOnline"] = json!(false);
        assert!(wait_channel(&status, &json!({})).is_err());
        assert_eq!(wait_channel(&status, &json!({"channel_id":"ch2"}))?, "ch2");
        status["channels"][1]["queue"] =
            json!({"channelId":"ch1","isRunning":true,"hasAbnormal":false});
        assert_eq!(monitored_state(&status, Some(&bound)), QueueState::Unknown);
        Ok(())
    }

    #[test]
    fn foreign_idle_and_conflicting_task_ids_never_confirm_handoff() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let mut foreign = status_json(false);
        foreign["queue"]["channelId"] = json!("ch1");
        let mut conflict = status_json(true);
        conflict["queue"]["currentTaskId"] = json!("first");
        conflict["channels"][1]["queue"] = conflict["queue"].clone();
        assert_eq!(monitored_state(&conflict, Some("ch2")), QueueState::Running);
        conflict["channels"][1]["queue"]["currentTaskId"] = json!("second");
        for status in [foreign, conflict] {
            assert!(require_idle(&status, Some("ch2")).is_err());
            let mock = MockYomori::new(vec![status]);
            let out = monitor_queue(
                &mock,
                tmp.path(),
                "ch2",
                monitor_config(Duration::ZERO, true),
                || panic!("unexpected watch"),
                || panic!("unexpected capture"),
            )?;
            assert_eq!(out["reason"], "queue_unknown");
            assert_eq!(out["queue_idle"], false);
            assert_eq!(mock.calls.borrow().len(), 1);
            assert!(
                !request_stop(
                    &mock,
                    Some("ch2"),
                    Duration::ZERO,
                    Duration::ZERO,
                    true,
                    true,
                    None,
                )?
                .0
            );
        }
        Ok(())
    }

    #[test]
    fn unscoped_stop_and_status_reject_conflicting_idle_without_extra_stops() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        for (lane, expected) in [
            (Value::Null, "idle"),
            (json!({"isRunning":false,"hasAbnormal":false}), "idle"),
            (json!({"isRunning":true,"hasAbnormal":false}), "unknown"),
            (json!({"isRunning":false,"hasAbnormal":true}), "abnormal"),
            (json!({"isRunning":false}), "unknown"),
            (
                json!({"isRunning":false,"hasAbnormal":false,"channelId":"ch1"}),
                "unknown",
            ),
        ] {
            let mut status = status_json(false);
            status["channels"][1]["queue"] = lane;
            let mock = MockYomori::new(vec![status]);
            let reply = manual_stop(&mock, None, Duration::ZERO, false, false)?;
            assert_eq!(reply["channel_id"], Value::Null);
            assert_eq!(reply["queue_idle"], expected == "idle");
            assert_eq!(
                reply["reason"],
                if expected == "idle" {
                    "stopped"
                } else {
                    "stop_requested"
                }
            );
            assert_eq!(reply["queue"]["state"], expected);
            assert_eq!(reply["queue"]["is_running"], false);
            assert_eq!(reply["queue"]["has_abnormal"], false);
            let readback = status_with_backend(&mock, tmp.path(), &json!({}), false)?;
            assert_eq!(readback["queue_idle"], reply["queue_idle"]);
            assert_eq!(readback["queue"], reply["queue"]);
            let scoped =
                status_with_backend(&mock, tmp.path(), &json!({"channel_id":"ch1"}), false)?;
            assert_eq!(scoped["queue_idle"], true);
            let calls = mock.calls.borrow();
            assert_eq!(calls[0].1, json!({"action":"stop"}));
            assert_eq!(
                calls
                    .iter()
                    .filter(|(name, _)| name == "yomori_tasks")
                    .count(),
                1
            );
        }
        Ok(())
    }

    #[test]
    fn manual_stop_preserves_the_explicit_channel_and_script_only_scope() -> Result<()> {
        let mut status = status_json(false);
        status["channels"][1]["queue"] = status_json(true)["queue"].clone();
        let mock = MockYomori::new(vec![status]);
        let reply = manual_stop(&mock, Some("ch1"), Duration::ZERO, true, true)?;
        assert_eq!(reply["channel_id"], "ch1");
        assert_eq!(reply["reason"], "stopped");
        assert_eq!(reply["stop_script_only_applied"], true);
        let calls = mock.calls.borrow();
        assert_eq!(calls.len(), 2);
        assert_eq!(
            calls[0].1,
            json!({"action":"stop","channel":"ch1","stop_script_only":true})
        );
        assert_eq!(calls[1].0, "yomori_status");
        Ok(())
    }

    #[test]
    fn idle_and_other_channels_do_not_prove_completion() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let mut other = status_json(true);
        other["queue"]["channelId"] = json!("ch1");
        let mut ambiguous = status_json(true);
        ambiguous["queue"]["channelId"] = Value::Null;
        assert_eq!(
            monitored_state(&ambiguous, Some("ch2")),
            QueueState::Unknown
        );
        ambiguous["channels"].as_array_mut().unwrap().remove(0);
        assert_eq!(
            monitored_state(&ambiguous, Some("ch2")),
            QueueState::Running
        );
        let mut conflict = status_json(false);
        conflict["channels"][1]["queue"] = status_json(true)["queue"].clone();
        for (status, phase, reason, idle) in [
            (status_json(false), Phase::Waiting, "idle", true),
            (
                status_json(false),
                Phase::Starting,
                "start_unconfirmed",
                false,
            ),
            (other, Phase::SeenRunning, "queue_unknown", false),
            (conflict, Phase::SeenRunning, "queue_unknown", false),
        ] {
            let mock = MockYomori::new(vec![status]);
            let mut cfg = monitor_config(Duration::ZERO, false);
            cfg.phase = phase;
            let out = monitor_queue(
                &mock,
                tmp.path(),
                "ch2",
                cfg,
                || panic!("unexpected watch"),
                || panic!("unexpected capture"),
            )?;
            assert_eq!(out["reason"], reason);
            assert_eq!(out["queue_idle"], idle);
            if reason == "queue_unknown" {
                assert_eq!(out["queue"]["state"], "unknown");
            }
            assert_eq!(mock.calls.borrow().len(), 1);
        }
        Ok(())
    }

    fn monitor_config(timeout: Duration, initially_running: bool) -> MonitorConfig {
        MonitorConfig {
            timeout,
            poll: Duration::from_millis(5),
            start_grace: Duration::from_millis(50),
            stop_wait: Duration::from_secs(1),
            stop_on_timeout: true,
            stop_script_only: false,
            supports_stop_script_only: true,
            stop_on_watch_match: true,
            watch_stop_script_only: false,
            stop_on_watch_error: false,
            stall_timeout: None,
            stop_on_stall: false,
            stall_threshold: 0.003,
            stall_sample_interval: Duration::ZERO,
            tasks: TaskScope::default(),
            phase: if initially_running {
                Phase::SeenRunning
            } else {
                Phase::Starting
            },
        }
    }

    #[test]
    fn stop_during_start_requires_evidence_of_our_task() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        std::fs::write(tmp.path().join("STOP"), b"1")?;
        let mut running = status_json(true);
        running["queue"]["currentTaskId"] = json!("ours");
        let mut other = running.clone();
        other["queue"]["currentTaskId"] = json!("other");
        for (snapshot, reason, stopped) in [
            (status_json(false), "stopped_by_user", false),
            (other, "queue_unknown", false),
            (running, "stopped_by_user", true),
        ] {
            let mock = MockYomori::new(vec![snapshot, status_json(false)]);
            let mut cfg = monitor_config(Duration::from_secs(1), false);
            cfg.tasks = TaskScope::pinned("ours".into());
            let out = monitor_queue(
                &mock,
                tmp.path(),
                "ch2",
                cfg,
                || panic!("unexpected watch"),
                || panic!("unexpected capture"),
            )?;
            assert_eq!(out["reason"], reason);
            assert_eq!(out["stopped"], stopped);
            assert_eq!(out["queue_idle"], stopped);
            assert_eq!(
                mock.calls
                    .borrow()
                    .iter()
                    .filter(|(_, a)| a["action"] == "stop")
                    .count(),
                usize::from(stopped)
            );
        }
        Ok(())
    }

    #[test]
    fn assist_lost_watch_stops_only_the_same_script() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let mut running = status_json(true);
        running["queue"]["currentTaskId"] = json!("helper");
        let mock = MockYomori::new(vec![running.clone(), running, status_json(false)]);
        let mut cfg = monitor_config(Duration::from_secs(1), false);
        cfg.stop_on_watch_error = true;
        cfg.tasks = TaskScope::pinned("helper".into());
        let out = monitor_queue(
            &mock,
            tmp.path(),
            "ch2",
            cfg,
            || bail!("capture failed"),
            || Ok(None),
        )?;
        assert_eq!(out["reason"], "watch_unavailable");
        assert_eq!(out["stop_script_only_applied"], true);
        assert!(
            mock.calls
                .borrow()
                .iter()
                .any(|(name, args)| name == "yomori_tasks"
                    && args["action"] == "stop"
                    && args["stop_script_only"] == true)
        );
        Ok(())
    }

    #[test]
    fn task_replacement_cannot_complete_or_stop_another_run() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let running = |id: &str| {
            let mut s = status_json(true);
            s["queue"]["currentTaskId"] = json!(id);
            s
        };
        for (start, trigger_stop) in [(false, false), (false, true), (true, false)] {
            let mut cfg = monitor_config(Duration::from_secs(1), !start);
            let mut samples = vec![running("b"), status_json(false)];
            if start {
                cfg.tasks = TaskScope::dispatched(vec!["a".into()]);
            } else {
                samples.insert(0, running("a"));
            }
            let mock = MockYomori::new(samples);
            let mut watches = 0;
            let out = monitor_queue(
                &mock,
                tmp.path(),
                "ch2",
                cfg,
                || {
                    watches += 1;
                    Ok(trigger_stop.then(|| WatchHit {
                        matched: "hit".into(),
                        transport: "d3d11",
                    }))
                },
                || Ok(None),
            )?;
            assert_eq!(out["reason"], "queue_unknown");
            assert_eq!(out["queue"]["state"], "unknown");
            assert_eq!(out["queue_idle"], false);
            assert_eq!(watches, if start { 0 } else { 1 });
            assert!(
                mock.calls
                    .borrow()
                    .iter()
                    .all(|(tool, _)| tool == "yomori_status")
            );
        }
        let mock = MockYomori::new(vec![running("a"), running("b"), status_json(false)]);
        let mut cfg = monitor_config(Duration::from_secs(1), false);
        cfg.tasks = TaskScope::dispatched(vec!["a".into(), "b".into()]);
        let out = monitor_queue(&mock, tmp.path(), "ch2", cfg, || Ok(None), || Ok(None))?;
        assert_eq!(out["reason"], "completed");
        Ok(())
    }

    #[test]
    fn monitor_completes_stops_on_watch_and_stops_on_timeout() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let base_cfg = monitor_config;

        // 1. Completes cleanly when queue transitions true -> false
        let m1 = MockYomori::new(vec![status_json(true), status_json(false)]);
        let r1 = monitor_queue(
            &m1,
            tmp.path(),
            "ch2",
            base_cfg(Duration::from_secs(5), false),
            || Ok(None),
            || Ok(None),
        )?;
        assert_eq!(r1["reason"], "completed");
        assert_eq!(r1["queue_idle"], true);

        // 2. stop_watch hit issues yomori_tasks stop (with stop_script_only when set) and confirms idle
        let m2 = MockYomori::new(vec![
            status_json(true),
            status_json(true),
            status_json(false),
        ]);
        let mut cfg2 = base_cfg(Duration::from_secs(5), false);
        cfg2.watch_stop_script_only = true;
        let r2 = monitor_queue(
            &m2,
            tmp.path(),
            "ch2",
            cfg2,
            || {
                Ok(Some(WatchHit {
                    matched: "victory_banner".into(),
                    transport: "d3d11",
                }))
            },
            || Ok(None),
        )?;
        assert_eq!(r2["reason"], "stop_watch_matched");
        assert_eq!(r2["matched"], "victory_banner");
        assert_eq!(r2["transport"], "d3d11");
        assert_eq!(r2["stop_script_only_applied"], true);
        assert_eq!(r2["queue_idle"], true);
        assert!(m2.calls.borrow().iter().any(|(t, a)| {
            t == "yomori_tasks" && a["action"] == "stop" && a["stop_script_only"] == true
        }));

        // 2b. stop_watch with stop_on_match=false returns stop_watch_alert WITHOUT killing script
        let m2b = MockYomori::new(vec![status_json(true)]);
        let mut cfg2b = base_cfg(Duration::from_secs(5), true);
        cfg2b.stop_on_watch_match = false;
        let r2b = monitor_queue(
            &m2b,
            tmp.path(),
            "ch2",
            cfg2b,
            || {
                Ok(Some(WatchHit {
                    matched: "ocr::login:点击登录".into(),
                    transport: "d3d11",
                }))
            },
            || Ok(None),
        )?;
        assert_eq!(r2b["reason"], "stop_watch_alert");
        assert_eq!(r2b["stopped"], false);
        assert!(
            !m2b.calls
                .borrow()
                .iter()
                .any(|(t, a)| t == "yomori_tasks" && a["action"] == "stop")
        );

        // 2c. Screen stall detector triggers screen_stalled without killing when stop_on_stall=false
        let static_frame = image::RgbImage::from_pixel(32, 18, image::Rgb([80, 90, 100]));
        let m_stall = MockYomori::new(vec![status_json(true)]);
        let mut cfg_stall = base_cfg(Duration::from_secs(5), true);
        cfg_stall.stall_timeout = Some(Duration::from_millis(10));
        cfg_stall.stop_on_stall = false;
        let r_stall = monitor_queue(
            &m_stall,
            tmp.path(),
            "ch2",
            cfg_stall,
            || Ok(None),
            || {
                thread::sleep(Duration::from_millis(8));
                Ok(Some(static_frame.clone()))
            },
        )?;
        assert_eq!(r_stall["reason"], "screen_stalled");
        assert_eq!(r_stall["stopped"], false);
        assert!(
            !m_stall
                .calls
                .borrow()
                .iter()
                .any(|(t, a)| t == "yomori_tasks" && a["action"] == "stop")
        );

        // 2d. status includes active_windows (excluding shell) and input_locked
        let st = status_with_backend(&m2, tmp.path(), &json!({"channel": "Gamer2"}), true)?;
        assert_eq!(st["input_locked"], true);
        assert_eq!(st["active_windows"].as_array().unwrap().len(), 1);
        assert_eq!(
            st["active_windows"][0]["process_exe"],
            "Client-Win64-Shipping.exe"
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
            "ch2",
            base_cfg(Duration::from_millis(10), true),
            || {
                thread::sleep(Duration::from_millis(15));
                Ok(None)
            },
            || Ok(None),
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
            "ch2",
            base_cfg(Duration::from_secs(5), true),
            || Ok(None),
            || Ok(None),
        )?;
        assert_eq!(r4["reason"], "stopped_by_user");
        assert_eq!(r4["queue_idle"], true);

        // 5. recent_log_tail supports Yomori's camelCase recentLogs and redacts host paths
        let logs = recent_log_tail(&json!({
            "recentLogs": [
                "[21:35:49] running D:\\Games\\Secret\\tool.exe ok",
                "[21:36:49] step 2",
                "[21:37:49] step 3",
                "[21:38:49] step 4 C:/Users/alice/app.bat done"
            ]
        }));
        assert_eq!(
            logs,
            vec![
                "[21:36:49] step 2",
                "[21:37:49] step 3",
                "[21:38:49] step 4 <host_path> done"
            ]
        );
        Ok(())
    }
}
