//! Scoped Yomori run evidence. An observation is not an input lease.
use super::{Backend, receipts::request_id};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};

pub(crate) fn batch_id(s: &str) -> bool {
    s.len() == 12
        && s.bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

pub(crate) fn snapshot(api: &impl Backend, ch: &str, args: &Value, wait: bool) -> Result<Value> {
    let mut req = json!({"channel":ch,"detail":args["detail"]==true});
    let batch = args.get("batch_id");
    let run = args.get("run_id");
    if let Some(b) = batch {
        ensure!(b.as_str().is_some_and(batch_id), "invalid batch_id");
        req["batch_id"] = b.clone();
    }
    if let Some(r) = run {
        ensure!(r.as_str().is_some_and(request_id), "invalid Yomori run_id");
        req["run_id"] = r.clone();
    }
    let after = args
        .get("after_seq")
        .map_or(Some(0), Value::as_i64)
        .filter(|n| *n >= 0)
        .context("invalid after_seq")?;
    req["after_seq"] = json!(after);
    let name = if wait {
        ensure!(
            batch.is_some() || run.is_some(),
            "wait_events requires batch_id or run_id"
        );
        let ms = args
            .get("timeout_ms")
            .map_or(Some(5000), Value::as_u64)
            .filter(|n| (1..=15000).contains(n))
            .context("timeout_ms must be 1..15000")?;
        req["action"] = json!("wait");
        req["timeout_ms"] = json!(ms);
        "yomori_tasks"
    } else {
        req["view"] = json!("run");
        "yomori_status"
    };
    let r = api.call(name, req)?;
    ensure!(
        r["channelId"] == ch
            && r["batchId"].as_str().is_some_and(batch_id)
            && batch.is_none_or(|v| v == &r["batchId"])
            && run.is_none_or(|v| v == &r["runId"])
            && r["state"].is_string()
            && r["terminal"].is_boolean()
            && r["gap"].is_boolean()
            && r["next_seq"].is_u64()
            && r["error"].is_null()
            && r["success"] != false
            && r["ok"] != false,
        "invalid or mismatched run evidence"
    );
    Ok(r)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Binding {
    pub channel: String,
    pub batch: String,
    pub run: String,
    pub task: String,
}
impl Binding {
    pub fn parse(ch: &str, args: &Value) -> Result<Self> {
        let field = |k: &str| {
            args[k]
                .as_str()
                .filter(|s| !s.is_empty())
                .with_context(|| format!("missing {k}"))
        };
        let batch = field("batch_id")?;
        let run = field("run_id")?;
        let task = field("task")?;
        ensure!(
            batch_id(batch)
                && request_id(run)
                && task.len() <= 128
                && task
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')),
            "invalid transfer identity"
        );
        Ok(Self {
            channel: ch.into(),
            batch: batch.into(),
            run: run.into(),
            task: task.into(),
        })
    }
    pub fn verify(&self, api: &impl Backend, begin: bool) -> Result<Value> {
        // Query latest, not a selected past attempt from the same batch.
        let r = snapshot(api, &self.channel, &json!({}), false)?;
        let state = if begin { "running" } else { "handoff" };
        ensure!(
            r["batchId"] == self.batch
                && r["currentTaskId"] == self.task
                && r["currentRunId"] == self.run
                && r["runId"] == self.run
                && r["kind"] == "script"
                && r["terminal"] == false
                && r["gap"] == false
                && r["state"] == state
                && r["taskState"] == state
                && if begin {
                    r["inputOwner"] == "script" && r["scriptExited"] != true
                } else {
                    r["inputOwner"] == "handoff"
                        && r["scriptExited"] == true
                        && r["inputReleased"] == true
                },
            "not the current script, incomplete evidence or input release unconfirmed"
        );
        Ok(r)
    }
}

// A short-lived local admission record, never a second scheduler. The controller
// enforces the real transfer and its deadline. Do not share across MCP clients.
struct Grant {
    binding: Binding,
    until: Instant,
    accepted: bool,
}
fn grants() -> &'static Mutex<HashMap<String, Grant>> {
    static MAP: OnceLock<Mutex<HashMap<String, Grant>>> = OnceLock::new();
    MAP.get_or_init(Mutex::default)
}
impl Binding {
    pub fn reserve(&self, begin: bool) -> Result<()> {
        let mut map = grants()
            .lock()
            .map_err(|_| anyhow::anyhow!("transfer registry unavailable"))?;
        if begin {
            map.retain(|_, g| g.until > Instant::now());
            ensure!(
                map.get(&self.channel).is_none_or(|g| g.binding != *self),
                "transfer already requested; inspect run"
            );
            map.insert(
                self.channel.clone(),
                Grant {
                    binding: self.clone(),
                    until: Instant::now() + Duration::from_secs(120),
                    accepted: false,
                },
            );
        } else {
            let grant = map.get_mut(&self.channel).context("no local handoff")?;
            ensure!(
                grant.binding == *self && grant.accepted && grant.until > Instant::now(),
                "handoff expired or already decided"
            );
            grant.accepted = false;
        }
        Ok(())
    }
    pub fn accept(&self) -> Result<()> {
        let mut map = grants()
            .lock()
            .map_err(|_| anyhow::anyhow!("transfer registry unavailable"))?;
        let g = map
            .get_mut(&self.channel)
            .context("missing local transfer")?;
        ensure!(
            g.binding == *self && g.until > Instant::now(),
            "transfer expired"
        );
        g.accepted = true;
        Ok(())
    }
    pub fn verify_input(&self, api: &impl Backend) -> Result<()> {
        let r = self.verify(api, false)?;
        ensure!(r["gameAlive"] == true, "game presence unconfirmed");
        let map = grants()
            .lock()
            .map_err(|_| anyhow::anyhow!("transfer registry unavailable"))?;
        ensure!(
            map.get(&self.channel).is_some_and(|g| g.binding == *self
                && g.accepted
                && g.until > Instant::now() + Duration::from_secs(3)),
            "no active local transfer"
        );
        Ok(())
    }
}

pub(crate) fn check_busy(status: &Value, b: &Binding) -> Result<()> {
    use crate::queue::{QueueState, channel_queue, queue_state};
    let q = &status["queue"];
    ensure!(
        status["controlAllowed"] == true
            && queue_state(q) == QueueState::Running
            && channel_queue(status, &b.channel).is_none_or(|s| s == QueueState::Running)
            && (q["channelId"].is_null() || q["channelId"] == "" || q["channelId"] == b.channel)
            && (q["currentTaskId"].is_null()
                || q["currentTaskId"] == ""
                || q["currentTaskId"] == b.task)
            && status["channels"].as_array().is_some_and(|rows| rows
                .iter()
                .filter(|r| r["id"] == b.channel)
                .all(|r| {
                    let id = &r["queue"]["currentTaskId"];
                    id.is_null() || id == "" || id.as_str() == Some(b.task.as_str())
                })),
        "queue stopped, ambiguous or changed during transfer"
    );
    Ok(())
}
