//! A read-only observer, not a second scheduler. Only the existing script dispatcher
//! can return control to a task. Keep one unresolved run per isolated channel.
mod policy;
use super::{ResolvedTask, channel_input_locked, queue_policy::Lane, require_idle};
use crate::{
    dispatch, packs, plugins,
    queue::{self, Access, QueueState, channel_queue, queue_state},
    repair, window,
    yomori::{Backend, Local},
};
use anyhow::{Context, Result, bail, ensure};
use policy::{Activity, Decision, Observation, Progress};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    fs::{self, File},
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const INTERVAL: u64 = 10;
const LIMIT: u64 = 65536;

fn now() -> Result<u64> {
    Ok(SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs())
}

#[derive(Clone, Serialize, Deserialize)]
struct Run {
    channel_id: String,
    task: String,
    run_id: String,
    #[serde(flatten)]
    progress: Progress,
    attempts: u8,
    reason: Option<String>,
    offset: Option<u64>,
    recovery: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    failure_class: Option<super::diagnosis::Failure>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    batch_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    controller_run_id: Option<String>,
}

impl Run {
    fn new(ch: &str, task: &str, time: u64) -> Self {
        Self {
            channel_id: ch.into(),
            task: task.into(),
            run_id: uuid::Uuid::new_v4().to_string(),
            progress: Progress::new(time),
            attempts: 0,
            reason: None,
            offset: None,
            recovery: None,
            failure_class: None,
            batch_id: None,
            controller_run_id: None,
        }
    }

    fn observe(&mut self, time: u64, observation: Observation) {
        if self.reason.is_none() {
            self.reason = match self.progress.observe(time, observation) {
                Decision::Observe => None,
                Decision::VerifyEnd => Some("ended_unverified".into()),
                Decision::Block(reason) => Some(reason.into()),
            };
        }
    }

    fn summary(&self, time: u64) -> Value {
        let stale = self.reason.is_none() && self.progress.stale(time);
        json!({"channel_id":self.channel_id,"task":self.task,"run_id":self.run_id,
            "batch_id":self.batch_id,"controller_run_id":self.controller_run_id,
            "failure_class":self.failure_class, "rewards_verified":false,
            "started":self.progress.started,"last_progress":self.progress.last_progress,"checked":self.progress.checked,
            "attempts":self.attempts,"log_enabled":self.offset.is_some(),"seen_running":self.progress.seen_running,
            "reason":if stale { Some("observer_stale") } else { self.reason.as_deref() },
            "handoff":self.reason.is_some() || stale,"input_released":null})
    }
}

fn folder(root: &Path) -> PathBuf {
    root.join("runs/patrol")
}
fn state(root: &Path, ch: &str) -> PathBuf {
    crate::dispatch::patrol_path(root, ch)
}
fn lock(root: &Path, ch: &str, kind: &str) -> Result<File> {
    fs::create_dir_all(folder(root))?;
    let file = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(state(root, ch).with_extension(kind))?;
    file.try_lock().context("patrol busy")?;
    Ok(file)
}
fn load(root: &Path, ch: &str) -> Result<Option<Run>> {
    let path = state(root, ch);
    if !path.try_exists()? {
        return Ok(None);
    }
    let run: Run = serde_json::from_slice(&fs::read(path)?)?;
    ensure!(run.channel_id == ch, "patrol identity mismatch");
    Ok(Some(run))
}
fn save(root: &Path, run: &Run) -> Result<()> {
    plugins::atomic(&state(root, &run.channel_id), &serde_json::to_vec(run)?)
}
fn memory(root: &Path, ch: &str, task: &str) -> PathBuf {
    folder(root).join(format!(
        "{}.verified",
        plugins::hash(format!("{ch}:{task}").as_bytes())
    ))
}

// Only a locally provided mapping may select a file. MCP never accepts a file path,
// patterns or raw log query. Do not return paths, substrings or log lines to callers.
fn log_file(root: &Path, run: &Run) -> Result<Option<File>> {
    Ok(mapped_log(root, &run.channel_id, &run.task)?.map(|(file, _)| file))
}

pub(super) fn mapped_log(root: &Path, ch: &str, task: &str) -> Result<Option<(File, String)>> {
    let path = root.join("local/patrol.json");
    if !path.try_exists()? {
        return Ok(None);
    }
    let meta = packs::plain(&path)?;
    ensure!(
        meta.is_file() && meta.len() <= 262144,
        "invalid local patrol mapping"
    );
    let map: Value = serde_json::from_slice(&fs::read(path)?)?;
    let entry = &map[ch][task];
    if entry.is_null() {
        return Ok(None);
    }
    let path = Path::new(entry.as_str().context("invalid patrol log mapping")?);
    ensure!(
        path.is_absolute()
            && !path.to_string_lossy().starts_with(r"\\")
            && !path.to_string_lossy().starts_with("//")
            && !path
                .components()
                .any(|c| matches!(c, std::path::Component::ParentDir))
            && path
                .extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("log"))
            && packs::plain(path)?.is_file(),
        "invalid patrol log file"
    );
    for dir in path.ancestors().skip(1) {
        ensure!(packs::plain(dir)?.is_dir(), "unsafe log directory");
    }
    Ok(Some((
        File::open(path)?,
        plugins::hash(path.as_os_str().as_encoded_bytes()),
    )))
}

fn scan(run: &mut Run, mut file: File) -> Result<(bool, Vec<String>)> {
    let offset = run.offset.context("log mapping changed")?;
    let length = file.metadata()?.len();
    ensure!(length >= offset && length - offset <= LIMIT, "log gap");
    file.seek(SeekFrom::Start(offset))?;
    let mut bytes = Vec::new();
    file.take(length - offset).read_to_end(&mut bytes)?;
    let mut progress = vec![];
    let mut failure = false;
    let mut consumed = 0;
    for line in bytes.split_inclusive(|b| *b == b'\n') {
        if !line.ends_with(b"\n") {
            break;
        }
        consumed += line.len() as u64;
        let text = std::str::from_utf8(line)?.to_ascii_lowercase();
        if let Some(class) = super::diagnosis::classify(&text) {
            run.failure_class = run.failure_class.max(Some(class));
            failure = true;
        }
        // Use only the milestone suffix, never timestamp/PID, as a progress key.
        for prefix in [
            "任务完成：",
            "任务完成:",
            "完成任务：",
            "task completed:",
            "step completed:",
            "progress:",
        ] {
            if let Some((_, suffix)) = text.split_once(prefix) {
                let key = suffix.split_whitespace().next().unwrap_or("");
                if !key.is_empty() {
                    progress.push(plugins::hash(key.as_bytes()));
                }
                break;
            }
        }
    }
    run.offset = Some(offset + consumed);
    Ok((failure, progress))
}

// Missing ownership is not evidence that a conflicting task belongs elsewhere.
fn other_owner(q: &Value, ch: &str) -> bool {
    q["channelId"]
        .as_str()
        .is_some_and(|id| queue::token(id) && id != ch)
}

// An explicit task ID on this lane wins over a running badge or missing local ID.
fn task_conflict(status: &Value, ch: &str, task: &str) -> bool {
    let conflicts = |q: &Value| {
        let id = &q["currentTaskId"];
        !id.is_null() && id != "" && id != task
    };
    let global = &status["queue"];
    (!other_owner(global, ch) && conflicts(global))
        || status["channels"].as_array().is_some_and(|rows| {
            rows.iter()
                .any(|row| row["id"] == ch && conflicts(&row["queue"]))
        })
}

// The viewer's inputLocked flag can be true on an idle, controllable session.
// Keep it as diagnostic data, never use it as an ownership or release receipt.
fn with_tasks(mut status: Value, list: &Value, ch: &str, task: &str) -> Result<Value> {
    let rows = list["tasks"].as_array().context("missing task list")?;
    let lane: Vec<_> = rows.iter().filter(|r| r["channelId"] == ch).collect();
    let mut selected = lane.iter().filter(|r| r["taskId"] == task);
    let row = selected.next().context("unknown task ID on channel")?;
    ensure!(selected.next().is_none(), "ambiguous task ID");
    let idle = lane
        .iter()
        .all(|r| r["badge"] == "空闲" && r.get("isRunning").is_none_or(|v| v == false));
    let consistent =
        list["isRunning"].is_boolean() && list["isRunning"] == status["queue"]["isRunning"];
    status["patrolIdle"] = json!(idle && consistent);
    if status["queue"]["isRunning"] == true && list["isRunning"] == true {
        let q = &mut status["queue"];
        if (q["channelId"].is_null() || q["channelId"] == "")
            && let Some(name) = list["currentTask"]
                .as_str()
                .filter(|s| !matches!(*s, "" | "-" | "－"))
            && q["currentTask"] == name
            && (q["currentTaskId"].is_null() || q["currentTaskId"] == "")
        {
            let mut matches = rows.iter().filter(|r| r["name"] == name);
            if let Some(owner) = matches.next()
                && matches.next().is_none()
            {
                q["channelId"] = owner["channelId"].clone();
                q["currentTaskId"] = owner["taskId"].clone();
            }
        }
        status["patrolActive"] = json!(row["isRunning"] == true || row["badge"] == "运行中");
        // A legacy task ID without a channel is evidence only if globally unique.
        // This hint is for observation only, never for dispatch or release.
        status["patrolUniqueId"] = json!(rows.iter().filter(|r| r["taskId"] == task).count() == 1);
    }
    status["patrolUncertain"] = json!(
        !consistent || (list["isRunning"] == false && !idle) || task_conflict(&status, ch, task)
    );
    Ok(status)
}

pub(super) fn snapshot(api: &impl Backend, ch: &str, task: &str) -> Result<Value> {
    let list = api.call("yomori_tasks", json!({"action":"list"}))?;
    let status = api.call("yomori_status", json!({"log_lines":0}))?;
    with_tasks(status, &list, ch, task)
}

// Only for observation. Do not use run evidence to infer idle or grant input.
fn bind_observation(status: &mut Value, run: &mut Run, r: &Value) -> Result<()> {
    let batch = r["batchId"]
        .as_str()
        .filter(|s| crate::yomori::runs::batch_id(s))
        .context("missing batch")?;
    ensure!(
        r["channelId"] == run.channel_id
            && r["gap"] == false
            && run.batch_id.as_deref().is_none_or(|old| old == batch),
        "run changed or missing events"
    );
    if r["kind"] == "finish" {
        let prior = run
            .controller_run_id
            .as_deref()
            .context("unobserved script before finish")?;
        let mut tasks = r["tasks"]
            .as_array()
            .context("missing finish evidence")?
            .iter()
            .filter(|item| item["taskId"] == run.task);
        let item = tasks.next().context("missing original task")?;
        ensure!(
            tasks.next().is_none()
                && item["runId"] == prior
                && item["kind"] == "script"
                && item["state"] == "ended"
                && r["terminal"] == true
                && r["state"] == "ended"
                && r["taskState"] == "ended"
                && queue_state(&status["queue"]) == QueueState::Idle,
            "finish did not confirm original script end"
        );
        return Ok(());
    }
    if matches!(r["state"].as_str(), Some("accepted" | "starting"))
        && r["currentRunId"].is_null()
        && run.controller_run_id.is_none()
    {
        status["patrolActive"] = json!(false);
        return Ok(());
    }
    let id = r["currentRunId"]
        .as_str()
        .filter(|s| crate::yomori::receipts::request_id(s))
        .context("missing run")?;
    ensure!(
        r["runId"] == id
            && r["currentTaskId"] == run.task
            && r["kind"] == "script"
            && run.controller_run_id.as_deref().is_none_or(|old| old == id),
        "current task or attempt changed"
    );
    run.batch_id = Some(batch.into());
    run.controller_run_id = Some(id.into());
    if r["state"] == "running"
        && r["taskState"] == "running"
        && r["terminal"] == false
        && r["inputOwner"] == "script"
    {
        ensure!(
            queue_state(&status["queue"]) == QueueState::Running
                && !task_conflict(status, &run.channel_id, &run.task),
            "conflicting running task"
        );
        status["patrolActive"] = json!(true);
        if r["progressConfidence"] == "observed"
            && let Some(at) = r["lastProgressAt"]
                .as_str()
                .filter(|s| !s.is_empty() && s.len() <= 64)
        {
            status["runProgress"] = json!(format!("run:{at}"));
        }
    } else {
        ensure!(
            r["terminal"] == true
                && r["state"] == "ended"
                && r["taskState"] == "ended"
                && queue_state(&status["queue"]) == QueueState::Idle,
            "inspect controller outcome"
        );
    }
    Ok(())
}

fn observation(api: &Local, run: &mut Run) -> Result<Value> {
    let mut status = snapshot(api, &run.channel_id, &run.task)?;
    if run.batch_id.is_some()
        || api.protocol()?.run_status && queue_state(&status["queue"]) == QueueState::Running
    {
        let r =
            crate::yomori::runs::snapshot(api, &run.channel_id, &json!({"detail":true}), false)?;
        bind_observation(&mut status, run, &r)?;
    }
    Ok(status)
}

#[test]
fn run_progress_is_not_a_heartbeat_or_replacement_attempt() -> Result<()> {
    let mut run = Run::new("one", "task", 1);
    let mut status = json!({"queue":{"isRunning":true,"hasAbnormal":false}});
    let id = "a".repeat(32);
    let mut r = json!({"batchId":"012345abcdef","channelId":"one","currentRunId":id,"runId":id,"currentTaskId":"task","kind":"script","state":"running","taskState":"running","terminal":false,"gap":false,"inputOwner":"script","elapsedMs":1000});
    bind_observation(&mut status, &mut run, &r)?;
    assert!(status["runProgress"].is_null());
    r["progressConfidence"] = json!("observed");
    r["lastProgressAt"] = json!("2026-01-01T00:00:00Z");
    bind_observation(&mut status, &mut run, &r)?;
    assert!(status["runProgress"].is_string());
    r["runId"] = json!("b".repeat(32));
    r["currentRunId"] = r["runId"].clone();
    assert!(bind_observation(&mut status, &mut run, &r).is_err());
    status["queue"]["isRunning"] = json!(false);
    let mut finish = json!({"channelId":"one","batchId":"012345abcdef","kind":"finish","state":"ended","taskState":"ended","terminal":true,"gap":false,
        "tasks":[{"runId":id,"kind":"script","taskId":"task","state":"ended"}]});
    bind_observation(&mut status, &mut run, &finish)?;
    finish["tasks"][0]["state"] = json!("failed");
    assert!(bind_observation(&mut status, &mut run, &finish).is_err());
    Ok(())
}

#[cfg(test)]
#[test]
fn conflicting_task_id_blocks_progress_even_with_running_badge() -> Result<()> {
    let root = tempfile::tempdir()?;
    let list =
        json!({"isRunning":true,"tasks":[{"taskId":"t","channelId":"one","badge":"运行中"}]});
    let mut status = json!({"queue":{"channelId":"one","isRunning":true,"hasAbnormal":false,"currentTaskId":"other"},
        "channels":[{"id":"one","state":"Connected","agentOnline":true,"mcpReady":true}]});
    let mut missing_id = status.clone();
    missing_id["channels"][0]["queue"] =
        json!({"isRunning":true,"hasAbnormal":false,"progress":"1 / 2"});
    let idle_list =
        json!({"isRunning":false,"tasks":[{"taskId":"t","channelId":"one","badge":"空闲"}]});
    let mut legacy = missing_id.clone();
    legacy["queue"].as_object_mut().unwrap().remove("channelId");
    for owner in [None, Some(""), Some("two")] {
        if let Some(id) = owner {
            legacy["queue"]["channelId"] = json!(id);
        }
        let snapshot = with_tasks(legacy.clone(), &list, "one", "t")?;
        let mut run = Run::new("one", "t", 0);
        sample(root.path(), &mut run, &snapshot, 10)?;
        if owner == Some("two") {
            assert!(run.progress.seen_running);
            assert!(run.reason.is_none());
        } else {
            assert!(!run.progress.seen_running);
            assert_eq!(run.reason.as_deref(), Some("observation_gap"));
        }
    }
    let combined = with_tasks(missing_id.clone(), &idle_list, "one", "t")?;
    assert_eq!(combined["patrolUncertain"], true);
    for snapshot in [missing_id, combined] {
        let mut run = Run::new("one", "t", 0);
        sample(root.path(), &mut run, &snapshot, 10)?;
        assert_eq!(run.reason.as_deref(), Some("observation_gap"));
        assert!(!run.progress.seen_running);
        assert_eq!(run.progress.last_progress, 0);
    }
    for local in [false, true] {
        if local {
            status["channels"][0]["queue"] = status["queue"].clone();
            status["queue"]["currentTaskId"] = json!("t");
        }
        let snapshot = with_tasks(status.clone(), &list, "one", "t")?;
        let mut run = Run::new("one", "t", 0);
        sample(root.path(), &mut run, &snapshot, 10)?;
        assert_eq!(run.reason.as_deref(), Some("observation_gap"));
        assert!(!run.progress.seen_running);
    }
    Ok(())
}

fn sample(root: &Path, run: &mut Run, status: &Value, time: u64) -> Result<()> {
    let global = &status["queue"];
    let channel = status["channels"]
        .as_array()
        .context("missing channels")?
        .iter()
        .find(|c| c["id"] == run.channel_id)
        .context("missing channel")?;
    let (failed, mut progress) = match log_file(root, run)? {
        Some(file) => scan(run, file)?,
        None => {
            ensure!(run.offset.is_none(), "log removed");
            (false, vec![])
        }
    };
    // A present but malformed lane must not be replaced by a global idle sample.
    let local = !channel["queue"].is_null();
    let q = if local { &channel["queue"] } else { global };
    let owner = q["channelId"].as_str().filter(|s| !s.is_empty());
    let scoped = (local
        || owner == Some(run.channel_id.as_str())
        || (owner.is_none() && status["patrolUniqueId"] == true && q["currentTaskId"] == run.task))
        && q["currentTaskId"]
            .as_str()
            .is_none_or(|id| id.is_empty() || id == run.task);
    let global_state = queue_state(global);
    let other = other_owner(global, &run.channel_id);
    let state = match channel_queue(status, &run.channel_id) {
        None if other && global_state == QueueState::Idle => QueueState::Unknown,
        None => global_state,
        Some(_) if !other && global_state == QueueState::Abnormal => QueueState::Abnormal,
        Some(QueueState::Abnormal) => QueueState::Abnormal,
        Some(lane) if !other && lane != global_state => QueueState::Unknown,
        Some(lane) => lane,
    };
    let activity = match state {
        _ if status["patrolUncertain"] == true
            || task_conflict(status, &run.channel_id, &run.task) =>
        {
            Activity::Unknown
        }
        QueueState::Idle if status["patrolActive"] == true => Activity::Unknown,
        QueueState::Unknown | QueueState::Abnormal => Activity::Unknown,
        QueueState::Idle => Activity::Idle,
        QueueState::Running if scoped || status["patrolActive"] == true => Activity::Running,
        QueueState::Running => Activity::Other {
            idle_confirmed: status["patrolIdle"] == true,
        },
    };
    if let Some(marker) = status["runProgress"].as_str()
        && activity == Activity::Running
    {
        progress.push(marker.to_owned());
    } else if run.controller_run_id.is_none()
        && scoped
        && state == QueueState::Running
        && let Some(n) = q["progress"]
            .as_str()
            .and_then(|s| s.split('/').next())
            .and_then(|s| s.trim().parse::<u32>().ok())
    {
        progress.push(format!("queue:{n}"));
    }
    let failure = if failed {
        Some("script_error")
    } else if channel["state"] != "Connected"
        || channel["agentOnline"] != true
        || channel["mcpReady"] != true
    {
        Some("channel_offline")
    } else if state == QueueState::Abnormal && (local || !other) {
        Some("queue_abnormal")
    } else {
        None
    };
    run.observe(
        time,
        Observation {
            activity,
            failure,
            markers: progress,
        },
    );
    Ok(())
}

pub(crate) fn worker(ch: &str) -> Result<()> {
    ensure!(queue::token(ch), "invalid channel");
    let root = packs::home()?;
    let _worker = lock(&root, ch, "worker")?;
    let api = Local::new()?;
    loop {
        let Some(mut run) = load(&root, ch)? else {
            return Ok(());
        };
        if run.reason.is_some() {
            return Ok(());
        }
        let time = now()?;
        let previous = (run.progress.last_progress, run.progress.seen_running);
        if root.join("STOP").try_exists()? {
            run.reason = Some("stopped".into());
        } else {
            match observation(&api, &mut run) {
                Ok(status) => {
                    if sample(&root, &mut run, &status, time).is_err() {
                        run.reason = Some("observation_gap".into());
                    }
                }
                Err(_) => run.reason = Some("controller_unavailable".into()),
            }
        }
        {
            let Ok(_guard) = lock(&root, ch, "update") else {
                thread::sleep(Duration::from_secs(1));
                continue;
            };
            if load(&root, ch)?.is_none_or(|r| r.run_id != run.run_id || r.reason.is_some()) {
                continue;
            }
            save(&root, &run)?;
        }
        if run.reason.is_some()
            || previous != (run.progress.last_progress, run.progress.seen_running)
        {
            crate::journal::patrol(&root, &run.summary(time), time);
        }
        if run.reason.is_some() {
            return Ok(());
        }
        thread::sleep(Duration::from_secs(INTERVAL));
    }
}

#[cfg(windows)]
fn isolate_handle(handle: windows::Win32::Foundation::HANDLE) -> Result<()> {
    use windows::Win32::Foundation::{
        GetHandleInformation, HANDLE_FLAG_INHERIT, HANDLE_FLAGS, SetHandleInformation,
    };
    let mut flags = 0;
    // SAFETY: the handle is borrowed for these calls only; no ownership transfer.
    unsafe {
        GetHandleInformation(handle, &mut flags)?;
        if flags & HANDLE_FLAG_INHERIT.0 != 0 {
            SetHandleInformation(handle, HANDLE_FLAG_INHERIT.0, HANDLE_FLAGS(0))?;
        }
    }
    Ok(())
}

fn launch(ch: &str) -> Result<()> {
    let mut cmd = Command::new(std::env::current_exe()?);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        use windows::Win32::System::Console::{
            GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE,
        };
        // Stdio::null redirects the child's stdio but Windows can also copy the
        // caller's original inheritable pipes, keeping CLI/MCP readers open.
        for id in [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
            // SAFETY: borrow the current process's standard handles without closing them.
            if let Ok(handle) = unsafe { GetStdHandle(id) }
                && !handle.is_invalid()
            {
                isolate_handle(handle)?;
            }
        }
        cmd.creation_flags(0x08000000);
    }
    let mut child = cmd
        .arg("patrol-worker")
        .arg(ch)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

pub(crate) fn summaries(root: &Path) -> Result<Vec<Value>> {
    let mut result = vec![];
    if folder(root).try_exists()? {
        for entry in fs::read_dir(folder(root))? {
            let path = entry?.path();
            if path.extension().is_some_and(|ext| ext == "json") {
                let run: Run = serde_json::from_slice(&fs::read(path)?)?;
                let time = now()?;
                let mut summary = run.summary(time);
                if run.reason.as_deref() == Some("dispatch_unconfirmed")
                    && time.saturating_sub(run.progress.started) < 20
                {
                    summary["handoff"] = json!(false);
                    summary["reason"] = json!("dispatch_pending");
                }
                result.push(summary);
            }
        }
    }
    Ok(result)
}

fn baseline(root: &Path, run: &mut Run) -> Result<()> {
    if let Some(log) = log_file(root, run)? {
        run.offset = Some(log.metadata()?.len());
    }
    Ok(())
}

fn lane_evidence(status: &Value, ch: &str) -> Lane {
    let q = &status["queue"];
    Lane {
        queue: queue_state(q),
        control: status["controlAllowed"] == true,
        idle_confirmed: status["patrolIdle"] == true
            && status["patrolUncertain"] != true
            && channel_queue(status, ch).is_none_or(|state| state == QueueState::Idle),
        input_known: channel_input_locked(status, Some(ch)).is_some(),
        other_owner: other_owner(q, ch),
    }
}

fn release(status: &Value, ch: &str, args: &Value) -> Result<()> {
    ensure!(
        lane_evidence(status, ch).can_recover(args["confirm_released"] == true),
        "verify script exit, idle queue and released input before recovery"
    );
    Ok(())
}

fn candidate(root: &Path, ch: &str, task: &str, args: &Value) -> Result<Run> {
    let mut run = Run::new(ch, task, now()?);
    if let Some(old) = load(root, ch)? {
        ensure!(
            args["resume_run"] == old.run_id && old.task == task,
            "unresolved patrol or retry limit; inspect script_patrol status"
        );
        let rule = &args["pre_check"]["require"];
        ensure!(
            queue::digest(&rule["sha256"])
                && rule["region"].is_array()
                && rule["process_exe"].as_str().is_some_and(|s| !s.is_empty())
                && rule.as_object().is_some_and(|o| o
                    .keys()
                    .all(|k| matches!(k.as_str(), "region" | "sha256" | "process_exe"))),
            "recovery requires one exact process_exe/region/sha256 check"
        );
        run.attempts = policy::next_attempt(old.attempts, old.reason.is_some())
            .context("unresolved patrol or retry limit; inspect script_patrol status")?;
        run.recovery = Some(
            json!({"from":old.reason,"region":rule["region"],"sha256":rule["sha256"],"process_hash":plugins::hash(rule["process_exe"].as_str().unwrap().as_bytes())}),
        );
    } else {
        ensure!(args.get("resume_run").is_none(), "no blocked run");
    }
    baseline(root, &mut run).context("check local patrol log configuration")?;
    Ok(run)
}

// Submission is not proof of execution. Keep patrol persistence and ordinary
// queue monitoring separate, but interpret explicit controller refusals alike.
pub(super) fn submit_start(api: &impl Backend, req: Value) -> Result<Value> {
    let reply = api
        .call("yomori_tasks", req)
        .context("dispatch unconfirmed; check script_run status")?;
    use crate::bridges::yomori::{SubmitReceipt, parse_submit_receipt};
    match parse_submit_receipt(&reply) {
        SubmitReceipt::Rejected { .. } => anyhow::bail!("start rejected; verify queue and release"),
        SubmitReceipt::Submitted { .. } => Ok(reply),
        // Legacy controllers can acknowledge without a batch ID. Preserve the
        // response for queue monitoring, but never invent a batch or run ID.
        SubmitReceipt::Unknown { .. } if reply["started"] == true => Ok(reply),
        SubmitReceipt::Unknown { .. } => {
            anyhow::bail!("dispatch unconfirmed; check script_run status")
        }
    }
}

// Called under the channel dispatch lock, after the real two-frame pre_check.
pub(super) fn dispatch(
    api: &impl Backend,
    root: &Path,
    ch: &str,
    tasks: &[ResolvedTask],
    args: &Value,
    req: Value,
) -> Result<Value> {
    ensure!(!root.join("STOP").try_exists()?, "stopped");
    super::claims::require_settled(root)?;
    super::daily_update::require_settled(root)?;
    if args["patrol"] != true {
        ensure!(
            load(root, ch)?.is_none(),
            "unresolved patrol; inspect script_patrol status"
        );
        // Preparing a channel and checking the screen can outlive the initial snapshot.
        require_idle(
            &api.call("yomori_status", json!({"log_lines":0}))?,
            Some(ch),
        )?;
        ensure!(!root.join("STOP").try_exists()?, "stopped");
        return submit_start(api, req);
    }
    ensure!(
        tasks.len() == 1 && args["task"] == tasks[0].task_id && args["channel_id"] == ch,
        "exact task and channel IDs required"
    );
    let _guard = lock(root, ch, "update")?;
    let mut run = candidate(root, ch, &tasks[0].task_id, args)?;
    let status = snapshot(api, ch, &run.task)?;
    check_lane(&status, ch)?;
    if run.attempts > 0 {
        release(&status, ch, args)?;
    }
    ensure!(!root.join("STOP").try_exists()?, "stopped");
    run.reason = Some("dispatch_unconfirmed".into());
    save(root, &run)?;
    let receipt = submit_start(api, req)?;
    if !receipt["batchId"].is_null() {
        run.batch_id = Some(
            receipt["batchId"]
                .as_str()
                .filter(|s| crate::yomori::runs::batch_id(s))
                .context("invalid start batch; inspect controller")?
                .to_owned(),
        );
    }
    run.reason = None;
    save(root, &run).context("dispatched; patrol write failed; check script_run status")?;
    drop(_guard);
    launch(ch).context("dispatched; restart observer only")?;
    Ok(run.summary(run.progress.started))
}

pub(super) fn check_lane(status: &Value, ch: &str) -> Result<()> {
    ensure!(
        lane_evidence(status, ch).can_dispatch(),
        "control unavailable, channel not idle or queue ownership unclear"
    );
    Ok(())
}

pub(crate) fn guard_raw(root: &Path, api: &impl Backend, args: &Value) -> Result<()> {
    super::daily_update::require_settled(root)?;
    super::claims::require_settled(root)?;
    if !summaries(root)?.is_empty() {
        let status = api.call("yomori_status", json!({"log_lines":0}))?;
        let ch = super::resolve_optional_channel(&status, args)?
            .context("unresolved patrol; specify channel")?;
        ensure!(
            load(root, &ch)?.is_none(),
            "unresolved patrol; use script_patrol"
        );
    }
    Ok(())
}

// Observing or closing a patrol never dispatches or resolves a game input.
fn observer_lock(root: &Path, ch: &str) -> Result<File> {
    let lock = dispatch::dispatch_lock_for(root, Some(ch))?;
    ensure!(!root.join("STOP").try_exists()?, "stopped");
    dispatch::require_update_settled(root)?;
    Ok(lock)
}

fn input_pending(root: &Path, ch: &str) -> Result<bool> {
    Ok(dispatch::input_pending_path(root, None).try_exists()?
        || dispatch::input_pending_path(root, Some(ch)).try_exists()?)
}

pub(crate) fn run(args: &Value) -> Result<Value> {
    let root = packs::home()?;
    let action = args["action"].as_str().context("action required")?;
    if matches!(action, "status" | "wait") {
        let limit = args
            .get("timeout_secs")
            .map_or(Some(600), Value::as_u64)
            .filter(|s| (1..=3600).contains(s))
            .context("invalid timeout")?;
        let start = Instant::now();
        loop {
            let mut rows = summaries(&root)?;
            rows.retain(|r| {
                args.get("channel_id")
                    .is_none_or(|ch| ch == &r["channel_id"])
            });
            let handoff = rows.iter().any(|r| r["handoff"] == true);
            let timeout = start.elapsed().as_secs() >= limit;
            if action == "status"
                || rows.is_empty()
                || handoff
                || timeout
                || root.join("STOP").try_exists()?
            {
                return Ok(
                    json!({"runs":rows,"handoff":handoff,"timeout":timeout,"stop":root.join("STOP").try_exists()?}),
                );
            }
            thread::sleep(Duration::from_secs(1));
        }
    }
    let ch = queue::id(&args["channel_id"])?;
    let task = queue::id(&args["task"])?;
    if action == "check" {
        let api = Local::new()?;
        let _guard = observer_lock(&root, ch)?;
        dispatch::require_daily_settled(&root)?;
        let status = snapshot(&api, ch, task)?;
        check_lane(&status, ch)?;
        window::channel_ready(&api, ch, Access::PatrolPreflight)?;
        let input = input_pending(&root, ch)?;
        let pending = load(&root, ch)?.is_some() || input;
        let resource = super::claims::preflight(&root, ch, &[task], None)?;
        return Ok(
            json!({"channel_id":ch,"task":task,"unresolved":pending,"input_pending":input,"queue_check_ok":!pending && resource["guard_ok"]==true,"resource_guard":resource,"input_locked":channel_input_locked(&status,Some(ch)),"dispatched":false}),
        );
    }
    if action == "experience" {
        let path = memory(&root, ch, task);
        return if path.try_exists()? {
            Ok(serde_json::from_slice(&fs::read(path)?)?)
        } else {
            Ok(json!({"verified":false}))
        };
    }
    ensure!(
        repair::is_full_access_in(&root)? && args["confirm_input"] == true,
        "full access and confirm_input required"
    );
    if matches!(action, "start" | "resume") {
        let mut request = args.clone();
        request["action"] = json!("start");
        request["wait"] = json!(false);
        request["patrol"] = json!(true);
        request["auto_connect"] = json!(false);
        if action == "resume" {
            request["resume_run"] = json!(queue::id(&args["run_id"])?);
        } else {
            ensure!(args.get("run_id").is_none(), "use resume for blocked tasks");
        }
        return super::run(&request);
    }
    let _dispatch = observer_lock(&root, ch)?;
    let _guard = lock(&root, ch, "update")?;
    if action == "attach" {
        let api = Local::new()?;
        let mut run = candidate(&root, ch, task, args)?;
        let status = observation(&api, &mut run)?;
        ensure!(
            !api.protocol()?.run_status || run.controller_run_id.is_some(),
            "no confirmed current instance"
        );
        ensure!(
            queue_state(&status["queue"]) == QueueState::Running
                && status["patrolUncertain"] != true
                && channel_queue(&status, ch).is_none_or(|state| state == QueueState::Running)
                && !root.join("STOP").try_exists()?,
            "no running queue or STOP set"
        );
        ensure!(
            status["patrolActive"] == true
                || (status["queue"]["channelId"] == ch && status["queue"]["currentTaskId"] == task),
            "cannot verify running task on this channel"
        );
        run.observe(
            run.progress.started,
            Observation {
                activity: Activity::Running,
                failure: None,
                markers: vec![],
            },
        );
        save(&root, &run)?;
        drop(_guard);
        launch(ch)?;
        return Ok(run.summary(run.progress.started));
    }
    let mut run = load(&root, ch)?.context("unknown patrol")?;
    ensure!(
        run.task == task && args["run_id"] == run.run_id,
        "stale patrol identity"
    );
    match action {
        "reconnect" => {
            ensure!(
                run.reason.is_none() && !root.join("STOP").try_exists()?,
                "already blocked or stopped"
            );
            let worker = lock(&root, ch, "worker")?;
            drop(worker);
            drop(_guard);
            launch(ch)?;
            Ok(json!({"observer_requested":true}))
        }
        "block" => {
            if run.reason.is_none() {
                run.reason = Some("manual_handoff".into());
                save(&root, &run)?;
            }
            Ok(run.summary(now()?))
        }
        "resolve" => {
            let api = Local::new()?;
            let status = snapshot(&api, ch, task)?;
            release(&status, ch, args)?;
            ensure!(
                run.reason.is_some() && args["confirm_resolved"] == true,
                "verify resolution first"
            );
            let verified = run.reason.as_deref() == Some("ended_unverified")
                && !input_pending(&root, ch)?
                && run.recovery.is_some()
                && args["verified_success"] == true;
            if verified {
                let entry = json!({"verified":true,"time":now()?,"check":run.recovery,"attempts":run.attempts});
                plugins::atomic(&memory(&root, ch, task), &serde_json::to_vec(&entry)?)?;
            }
            fs::remove_file(state(&root, ch))?;
            Ok(json!({"resolved":true,"experience_saved":verified}))
        }
        _ => bail!("unsupported patrol action"),
    }
}

// Logging is opt-in. Hosts without an event bridge can hold a single wait request.
#[derive(Default)]
pub(crate) struct Notifier(Option<std::sync::mpsc::Sender<bool>>);

impl Notifier {
    pub(crate) fn level(&mut self, level: &Value) {
        use std::io::Write;
        use std::sync::mpsc::{self, RecvTimeoutError};
        let tx=self.0.get_or_insert_with(||{
            let (tx,rx)=mpsc::channel::<bool>();
            thread::spawn(move ||{
                let mut enabled=false;
                let mut seen=Vec::new();
                loop {
                    match rx.recv_timeout(Duration::from_secs(2)) {
                        Ok(on)=>{enabled=on; continue;},
                        Err(RecvTimeoutError::Disconnected)=>break,
                        Err(RecvTimeoutError::Timeout)=>{}
                    }
                    if !enabled {continue;}
                    let Ok(rows)=packs::home().and_then(|root|summaries(&root)) else {continue;};
                    let mut next=vec![];
                    for row in rows.into_iter().filter(|r|r["handoff"]==true) {
                        let key=(row["run_id"].clone(),row["reason"].clone());
                        if !seen.contains(&key) {
                            let msg=json!({"jsonrpc":"2.0","method":"notifications/message","params":{"level":"warning","logger":"script_patrol","data":row}});
                            let mut stdout=std::io::stdout().lock();
                            if writeln!(stdout,"{msg}").and_then(|()|stdout.flush()).is_err(){return;}
                        }
                        next.push(key);
                    }
                    seen=next;
                }
            });
            tx
        });
        let _ = tx.send(matches!(
            level.as_str(),
            Some("warning" | "notice" | "info" | "debug")
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[cfg(windows)]
    #[test]
    fn worker_does_not_inherit_the_host_output_pipe() -> Result<()> {
        use std::os::windows::io::AsRawHandle;
        use windows::Win32::Foundation::{
            GetHandleInformation, HANDLE, HANDLE_FLAG_INHERIT, SetHandleInformation,
        };
        let (mut reader, mut writer) = std::io::pipe()?;
        let handle = HANDLE(writer.as_raw_handle());
        let mut flags = 0;
        // SAFETY: writer owns the handle until after both queries.
        unsafe {
            SetHandleInformation(handle, HANDLE_FLAG_INHERIT.0, HANDLE_FLAG_INHERIT)?;
            isolate_handle(handle)?;
            GetHandleInformation(handle, &mut flags)?;
        }
        assert_eq!(flags & HANDLE_FLAG_INHERIT.0, 0);
        writer.write_all(b"ok")?;
        drop(writer);
        let mut text = String::new();
        reader.read_to_string(&mut text)?;
        assert_eq!(text, "ok");
        Ok(())
    }

    #[test]
    fn legacy_queue_requires_unique_identity_and_consistent_idle_rows() -> Result<()> {
        let status = json!({"controlAllowed":true,"queue":{"isRunning":true,"currentTask":"daily","hasAbnormal":false},"channels":[{"id":"two","inputLocked":true}]});
        let mut list = json!({"isRunning":true,"currentTask":"daily","tasks":[{"channelId":"one","taskId":"x","badge":"运行中","name":"daily"},{"channelId":"two","taskId":"y","badge":"空闲","name":"other"}]});
        check_lane(&with_tasks(status.clone(), &list, "two", "y")?, "two")?;
        list["tasks"][1]["name"] = json!("daily");
        assert!(check_lane(&with_tasks(status.clone(), &list, "two", "y")?, "two").is_err());
        list["isRunning"] = json!(false);
        assert_eq!(with_tasks(status, &list, "two", "y")?["patrolIdle"], false);
        Ok(())
    }

    #[test]
    fn log_tail_is_incremental_and_repeated_steps_are_not_progress() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("task.log");
        let mut f = File::create(&path)?;
        writeln!(f, "[fatal] old")?;
        let mut run = Run::new("a", "t", 0);
        run.offset = Some(f.metadata()?.len());
        writeln!(f, "10:00 task completed: step1")?;
        write!(f, "10:01 task comp")?;
        let (failed, p) = scan(&mut run, File::open(&path)?)?;
        assert!(!failed);
        run.observe(
            10,
            Observation {
                activity: Activity::Running,
                failure: None,
                markers: p,
            },
        );
        writeln!(f, "leted: step1")?;
        let (_, p) = scan(&mut run, File::open(&path)?)?;
        assert_eq!(p.len(), 1);
        run.observe(
            610,
            Observation {
                activity: Activity::Running,
                failure: None,
                markers: p,
            },
        );
        assert_eq!(run.reason.as_deref(), Some("no_progress"));
        writeln!(f, "private stuff exception stopped")?;
        assert!(scan(&mut run, File::open(&path)?)?.0);
        assert!(!serde_json::to_string(&run)?.contains("private"));
        f.set_len(0)?;
        assert!(scan(&mut run, File::open(&path)?).is_err());
        Ok(())
    }

    #[test]
    fn observer_locks_do_not_grant_input_or_clear_pending() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path();
        let path = dispatch::input_pending_path(root, Some("a"));
        fs::create_dir_all(path.parent().unwrap())?;
        fs::write(&path, b"unconfirmed")?;
        let guard = observer_lock(root, "a")?;
        assert!(input_pending(root, "a")? && !input_pending(root, "b")?);
        assert!(observer_lock(root, "a").is_err());
        drop(guard);
        assert!(dispatch::dispatch_guard_for(root, Some("a")).is_err());
        fs::write(root.join("STOP"), [])?;
        assert!(observer_lock(root, "a").is_err());
        assert_eq!(fs::read(path)?, b"unconfirmed");
        Ok(())
    }

    #[test]
    fn blockers_survive_reopen_and_retries_are_bound() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        let _guard = lock(root, "one", "update")?;
        let mut old = Run::new("one", "t", 1);
        old.observe(
            2,
            Observation {
                activity: Activity::Running,
                failure: Some("script_error"),
                markers: vec![],
            },
        );
        save(root, &old)?;
        assert!(candidate(root, "one", "t", &json!({})).is_err());
        assert!(candidate(root, "two", "t", &json!({})).is_ok());
        let args = json!({"resume_run":old.run_id,"pre_check":{"require":{"region":[1,1,10,10],"sha256":"a".repeat(64),"process_exe":"test.exe"}}});
        assert!(candidate(root, "one", "u", &args).is_err());
        let retry = candidate(root, "one", "t", &args)?;
        assert_eq!(retry.attempts, 1);
        assert_ne!(retry.run_id, old.run_id);
        old.attempts = 2;
        save(root, &old)?;
        assert!(candidate(root, "one", "t", &args).is_err());
        Ok(())
    }

    #[test]
    fn missing_flags_block_patrol_dispatch_recovery_and_completion() -> Result<()> {
        let root = tempfile::tempdir()?;
        let status = json!({"controlAllowed":true,"patrolIdle":true,"channels":[{"id":"one",
            "inputLocked":false,"state":"Connected","agentOnline":true,"mcpReady":true}]});
        for q in [
            json!({"isRunning":false}),
            json!({"hasAbnormal":false}),
            json!({"isRunning":false,"hasAbnormal":"false"}),
            json!({"isRunning":false,"hasAbnormal":false,"channelId":"bad/id"}),
            json!({"isRunning":true,"hasAbnormal":false,"channelId":" "}),
            json!({"isRunning":false,"hasAbnormal":false,"currentTaskId":"bad/id"}),
            json!({"isRunning":false,"hasAbnormal":false,"channelId":123}),
        ] {
            let mut s = status.clone();
            s["queue"] = q;
            assert_eq!(queue_state(&s["queue"]), QueueState::Unknown);
            assert!(check_lane(&s, "one").is_err());
            assert!(release(&s, "one", &json!({"confirm_released":true})).is_err());
            let mut run = Run::new("one", "t", 0);
            run.progress.seen_running = true;
            sample(root.path(), &mut run, &s, 10)?;
            assert_eq!(run.reason.as_deref(), Some("observation_gap"));
        }
        let mut s = status;
        s["queue"] = json!({"isRunning":false,"hasAbnormal":false});
        for local in [
            json!({}),
            json!({"isRunning":true,"hasAbnormal":false}),
            json!({"isRunning":false,"hasAbnormal":true}),
        ] {
            s["channels"][0]["queue"] = local;
            assert!(check_lane(&s, "one").is_err());
            assert!(release(&s, "one", &json!({"confirm_released":true})).is_err());
        }
        Ok(())
    }

    #[test]
    fn global_fault_cannot_be_hidden_by_an_idle_lane() -> Result<()> {
        let root = tempfile::tempdir()?;
        let mut status = json!({"queue":{"channelId":"one","isRunning":false,"hasAbnormal":true},
            "channels":[{"id":"one","state":"Connected","agentOnline":true,"mcpReady":true,
            "queue":{"isRunning":false,"hasAbnormal":false}}]});
        for (abnormal, expected) in [
            (json!(true), "queue_abnormal"),
            (Value::Null, "observation_gap"),
        ] {
            status["queue"]["hasAbnormal"] = abnormal;
            let mut run = Run::new("one", "t", 0);
            run.progress.seen_running = true;
            sample(root.path(), &mut run, &status, 10)?;
            assert_eq!(run.reason.as_deref(), Some(expected));
        }
        Ok(())
    }

    #[test]
    fn another_channel_cannot_prove_progress_or_release() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut status = json!({"controlAllowed":true,"queue":{"channelId":"other","isRunning":true,"progress":"4 / 5","hasAbnormal":false},"channels":[{"id":"local","inputLocked":false,"state":"Connected","agentOnline":true,"mcpReady":true}]});
        status["patrolIdle"] = json!(true);
        status["queue"]["currentTaskId"] = json!("t");
        let mut run = Run::new("local", "t", 0);
        sample(dir.path(), &mut run, &status, 600)?;
        assert_eq!(run.reason.as_deref(), Some("no_progress"));
        check_lane(&status, "local")?;
        let args = json!({"confirm_released":true});
        assert!(release(&status, "local", &args).is_err());
        let mut other_idle = status.clone();
        other_idle["queue"]["isRunning"] = json!(false);
        assert!(check_lane(&other_idle, "local").is_err());
        assert!(release(&other_idle, "local", &args).is_err());
        let mut observed = Run::new("local", "t", 0);
        observed.progress.seen_running = true;
        sample(dir.path(), &mut observed, &other_idle, 10)?;
        assert_eq!(observed.reason.as_deref(), Some("observation_gap"));
        status["queue"]["currentTaskId"] = Value::Null;
        status["queue"]["channelId"] = Value::Null;
        assert!(check_lane(&status, "local").is_err());
        status["queue"]["isRunning"] = json!(false);
        release(&status, "local", &args)?;
        status["channels"][0]["inputLocked"] = json!(true);
        release(&status, "local", &args)?;
        status["patrolIdle"] = json!(false);
        assert!(release(&status, "local", &args).is_err());
        status["patrolIdle"] = json!(true);
        status["channels"][0]["inputLocked"] = Value::Null;
        assert!(release(&status, "local", &args).is_err());
        Ok(())
    }

    #[test]
    fn ambiguous_progress_and_inconsistent_idle_do_not_confirm_activity() -> Result<()> {
        let root = tempfile::tempdir()?;
        let mut status = json!({"queue":{"isRunning":true,"currentTaskId":"t","progress":"2 / 4","hasAbnormal":false},
            "channels":[{"id":"one","state":"Connected","agentOnline":true,"mcpReady":true}]});
        let mut list = json!({"isRunning":true,"tasks":[{"taskId":"t","channelId":"one","badge":"空闲"},
            {"taskId":"t","channelId":"two","badge":"运行中"}]});
        let mut run = Run::new("one", "t", 0);
        sample(
            root.path(),
            &mut run,
            &with_tasks(status.clone(), &list, "one", "t")?,
            10,
        )?;
        assert!(!run.progress.seen_running);
        assert_eq!(run.progress.last_progress, 0);
        list["tasks"][1]["taskId"] = json!("another");
        list["tasks"][0]["badge"] = json!("运行中");
        sample(
            root.path(),
            &mut run,
            &with_tasks(status.clone(), &list, "one", "t")?,
            20,
        )?;
        assert!(run.progress.seen_running);
        assert_eq!(run.progress.last_progress, 20);
        status["queue"]["isRunning"] = json!(false);
        sample(
            root.path(),
            &mut run,
            &with_tasks(status, &list, "one", "t")?,
            30,
        )?;
        assert_eq!(run.reason.as_deref(), Some("observation_gap"));
        Ok(())
    }

    #[test]
    fn legacy_patrol_state_stays_flat_and_blocked() -> Result<()> {
        let old = json!({"channel_id":"one","task":"t","run_id":"r","started":1,
            "last_progress":2,"checked":3,"attempts":1,"seen_running":true,
            "reason":"script_error","offset":null,"milestones":["queue:1"],"recovery":null});
        let mut run: Run = serde_json::from_value(old.clone())?;
        run.observe(
            4,
            Observation {
                activity: Activity::Idle,
                failure: None,
                markers: vec![],
            },
        );
        assert_eq!(serde_json::to_value(&run)?, old);
        assert!(run.summary(4)["input_released"].is_null());
        Ok(())
    }
}
