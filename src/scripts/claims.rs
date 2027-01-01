//! A single reviewed reward selection, not a second daily scheduler.
//! Never re-enter ordinary start with a caller-controlled lock exception.
use super::*;
use crate::{
    plugins,
    system_resources::Guard,
    yomori::runs::{self, Binding},
};
mod observer;
mod store;
#[cfg(test)]
mod tests;
const PENDING: &str = "runs/reward-recovery.pending.json";

pub(super) fn pending(root: &Path) -> Result<bool> {
    root.join(PENDING).try_exists().map_err(Into::into)
}
pub(super) fn require_settled(root: &Path) -> Result<()> {
    ensure!(
        !pending(root)?,
        "reward recovery pending; inspect original run, do not restart"
    );
    Ok(())
}

pub(super) fn preflight(
    root: &Path,
    ch: &str,
    tasks: &[&str],
    raw: Option<&Value>,
) -> Result<Value> {
    require_settled(root)?;
    let mut guard = Guard::parse(raw)?;
    let recipes = store::recipes(root)?;
    let mut reviewed = false;
    for r in recipes.as_object().context("invalid recipes")?.values() {
        if r["channel_id"] == ch && tasks.iter().any(|id| r["task_id"] == *id) {
            reviewed = true;
            guard = guard.raised(Guard::parse(r.get("resource_guard"))?);
        }
    }
    // Existing offline backends do not have Windows memory counters. An explicit
    // limit or local recovery policy always fails closed on missing data.
    if raw.is_none() && !reviewed && (!cfg!(windows) || cfg!(test)) {
        return Ok(json!({"guard_ok":true,"available":false,"reason":"not_applicable"}));
    }
    Ok(guard.check())
}

fn reviewed(root: &Path, a: &Value) -> Result<Value> {
    let digest = a["task_digest"].as_str().context("missing task digest")?;
    let recipes = store::recipes(root)?;
    let r = &recipes[digest];
    ensure!(
        queue::digest(&a["task_digest"])
            && r["channel_id"] == a["channel_id"]
            && r["task_id"] == a["task"]
            && r["post_check"].is_null(),
        "missing or changed local recipe; verify reward screen separately"
    );
    observer::validate(r)?;
    Ok(r.clone())
}

fn source(r: &Value, b: &Binding) -> Result<()> {
    ensure!(
        r["channelId"] == b.channel
            && r["batchId"] == b.batch
            && r["runId"] == b.run
            && r["currentRunId"] == b.run
            && r["currentTaskId"] == b.task
            && r["kind"] == "script"
            && r["terminal"] == true
            && r["gap"] == false
            && r["scriptExited"] == true
            && r["inputReleased"] == true
            && matches!(
                r["inputOwner"].as_str(),
                Some("unknown" | "none" | "released")
            )
            && matches!(r["state"].as_str(), Some("stopped" | "failed"))
            && r["taskState"] == r["state"],
        "latest failed instance, script exit and input release required"
    );
    Ok(())
}

fn ready(root: &Path, api: &impl Backend, channel: &str) -> Result<Vec<String>> {
    dispatch::require_update_settled(root)?;
    dispatch::require_daily_settled(root)?;
    ensure!(
        !dispatch::has_any_input_pending(root)? && patrol::summaries(root)?.is_empty(),
        "pending input or patrol"
    );
    let s = api.call("yomori_status", json!({"log_lines":0}))?;
    frames::check_gpu_channel(&s, channel)?;
    daily_update::channels(&s, channel)
}

fn check_task(api: &impl Backend, args: &Value, ch: &str) -> Result<()> {
    let list = api.call("yomori_tasks", json!({"action":"list"}))?;
    let rows = assist::inventory(&list)?;
    let task = assist::verify(rows, args, ch)?;
    ensure!(
        task.enabled
            && list["isRunning"] == false
            && rows.iter().any(|row| row["taskId"] == task.task_id
                && row["badge"] == "空闲"
                && row["isRunning"] != true),
        "task disabled or not idle"
    );
    Ok(())
}

fn finished(r: &Value, task: &str) -> Result<()> {
    let scripts: Vec<_> = r["tasks"]
        .as_array()
        .context("missing claim details")?
        .iter()
        .filter(|t| t["kind"] != "finish")
        .collect();
    ensure!(
        r["terminal"] == true
            && r["gap"] == false
            && matches!(r["state"].as_str(), Some("ended" | "stopped" | "failed"))
            && matches!(
                r["inputOwner"].as_str(),
                Some("unknown" | "none" | "released")
            )
            && (r["inputReleased"] == true
                || (r.get("inputReleased").is_none()
                    && r["state"] == "ended"
                    && r["kind"] == "finish"
                    && r["taskState"] == "ended"))
            && scripts.len() == 1
            && scripts[0]["taskId"] == task
            && scripts[0]["kind"] == "script"
            && scripts[0]["runId"]
                .as_str()
                .is_some_and(crate::yomori::receipts::request_id)
            && scripts[0]["scriptExited"] == true
            && matches!(
                scripts[0]["state"].as_str(),
                Some("ended" | "failed" | "stopped" | "skipped")
            ),
        "claim termination not confirmed; keep backup"
    );
    Ok(())
}

fn receipt(root: &Path, b: &Binding) -> std::path::PathBuf {
    root.join("runs/rust-daily").join(format!(
        "reward-{}.once",
        plugins::hash(format!("{}:{}", b.channel, b.batch).as_bytes())
    ))
}

// Only a known terminal claim can restore after submission. No timeout,
// disconnect, missing response or idle snapshot changes this to a new start.
fn settle(
    root: &Path,
    api: &impl Backend,
    b: &Binding,
    r: &Value,
    record: &Value,
) -> Result<Value> {
    let mut result =
        json!({"started":false,"restored":false,"rewards_verified":false,"pending":true});
    match record["phase"].as_str() {
        Some("prepared") => (),
        Some("submitted") => {
            let batch = record["claim_batch"]
                .as_str()
                .filter(|s| runs::batch_id(s))
                .context("missing recovery batch")?;
            let view = runs::snapshot(
                api,
                &b.channel,
                &json!({"batch_id":batch,"detail":true}),
                false,
            )?;
            result["claim_batch"] = json!(batch);
            if view["terminal"] != true {
                result["next"] = json!("wait_events");
                return Ok(result);
            }
            finished(&view, &b.task)?;
            result["claim_state"] = view["state"].clone();
        }
        _ => bail!("unconfirmed submission; preserve backup and inspect controller, never replay"),
    }
    ready(root, api, &b.channel)?;
    store::restore(root, r, record)?;
    result["restored"] = json!(true);
    result["pending"] = json!(false);
    result["next"] = json!("verify_claimed_tiers_in_game");
    Ok(result)
}

pub(super) fn run(root: &Path, api: &Local, a: &Value) -> Result<Value> {
    // Always acquire the global lock before any channel locks, as for daily updates.
    let ch = queue::id(&a["channel_id"])?;
    ensure!(
        ch != "local"
            && a["action"] == "recover_rewards"
            && a["confirm_input"] == true
            && access::is_full_access_in(root)?,
        "full access and explicit reward recovery confirmation required"
    );
    let b = Binding::parse(ch, a)?;
    let recipe = reviewed(root, a)?;
    let id = store::pin(a, &recipe);
    let _global = dispatch::dispatch_guard_for(root, None)?;
    let (channels, _locks) = lock_channels(root, api, ch)?;
    if pending(root)? {
        let record = store::load(root)?;
        ensure!(
            record["source"] == id,
            "pending recovery belongs to another request"
        );
        return settle(root, api, &b, &recipe, &record);
    }
    ensure!(!root.join("STOP").try_exists()?, "stopped");
    let once = receipt(root, &b);
    ensure!(
        !once.try_exists()? && !claim_marker(root, &b.channel, &b.batch).try_exists()?,
        "reward recovery already attempted for this batch"
    );
    let mut original = runs::snapshot(api, ch, &json!({"detail":true}), false)?;
    source(&original, &b)?;
    diagnosis::annotate(root, &mut original);
    let signal = &original["diagnosis"][&b.task];
    ensure!(
        signal["log_gap"] != true && signal["failure_class"] != "sensitive",
        "review interrupted or sensitive task; no automatic claim"
    );
    let guard = preflight(root, ch, &[&b.task], a.get("resource_guard"))?;
    if guard["guard_ok"] != true {
        return Ok(
            json!({"started":false,"reason":"resource_guard_rejected","resource_guard":guard,"rewards_verified":false}),
        );
    }
    check_task(api, a, ch)?;
    window::channel_ready(
        api,
        ch,
        Access::Input {
            allow_parallel: false,
        },
    )?;
    let mut state = store::reserve(root, &recipe, &id)?;
    let check = (|| -> Result<()> {
        ensure!(
            ready(root, api, ch)? == channels && reviewed(root, a)? == recipe,
            "review changed"
        );
        source(&runs::snapshot(api, ch, &json!({}), false)?, &b)?;
        check_task(api, a, ch)?;
        store::verify_config(&recipe, &state)?;
        ensure!(
            preflight_memory(&recipe, a)?["guard_ok"] == true
                && access::is_full_access_in(root)?
                && !root.join("STOP").try_exists()?,
            "preflight changed"
        );
        dispatch::record_pending(
            &once,
            json!({"source":plugins::hash(id.to_string().as_bytes())}),
        )?;
        Ok(())
    })();
    if let Err(e) = check {
        settle(root, api, &b, &recipe, &state)?;
        return Err(e);
    }
    let logs = diagnosis::baseline(root, ch, &[&b.task]);
    store::advance(root, &mut state, "sending", None)?;
    if root.join("STOP").try_exists()? {
        store::advance(root, &mut state, "prepared", None)?;
        return settle(root, api, &b, &recipe, &state);
    }
    let reply =
        submission::submit_start(api, json!({"action":"start","channel":ch,"tasks":[b.task]}))
            .context("claim dispatch uncertain; do not resend")?;
    let batch = reply["batchId"]
        .as_str()
        .filter(|s| runs::batch_id(s) && *s != b.batch)
        .context("unknown claim batch; do not resend")?;
    ensure!(
        reply["started"] == true && reply["channels"] == json!([ch]),
        "claim receipt mismatch; do not resend"
    );
    dispatch::record_pending(&claim_marker(root, ch, batch), json!({"claim":true}))?;
    store::advance(root, &mut state, "submitted", Some(batch))?;
    diagnosis::save(root, ch, &reply, logs);
    let watching = observer::start(root, api.port, a, &state);
    Ok(
        json!({"action":"recover_rewards","started":true,"pending":true,"claim_batch":batch,"restored":false,"rewards_verified":false,"resource_guard":guard,"observer_started":watching,"next":"observe_rewards_then_check_pending"}),
    )
}

fn preflight_memory(recipe: &Value, a: &Value) -> Result<Value> {
    Ok(Guard::parse(a.get("resource_guard"))?
        .raised(Guard::parse(recipe.get("resource_guard"))?)
        .check())
}

type Locks = (Vec<String>, Vec<std::fs::File>);
fn lock_channels(root: &Path, api: &impl Backend, ch: &str) -> Result<Locks> {
    let channels = ready(root, api, ch)?;
    let locks = channels
        .iter()
        .map(|c| dispatch::dispatch_guard_for(root, Some(c)).map(|pair| pair.0))
        .collect::<Result<Vec<_>>>()?;
    ensure!(
        channels == ready(root, api, ch)?,
        "channel inventory changed"
    );
    Ok((channels, locks))
}

fn claim_marker(root: &Path, ch: &str, batch: &str) -> std::path::PathBuf {
    root.join("runs/rust-daily").join(format!(
        "claim-{}.once",
        plugins::hash(format!("{ch}:{batch}").as_bytes())
    ))
}

pub(super) fn annotate(root: &Path, view: &mut Value) {
    let (Some(ch), Some(batch)) = (view["channelId"].as_str(), view["batchId"].as_str()) else {
        return;
    };
    let file = claim_marker(root, ch, batch);
    if !packs::plain(&file).is_ok_and(|m| m.is_file() && m.len() <= 1024) {
        return;
    }
    let Some(m) = std::fs::read(file)
        .ok()
        .and_then(|v| serde_json::from_slice::<Value>(&v).ok())
    else {
        return;
    };
    let hit = m["batch"] == batch
        && m["matched"] == true
        && m["frames"] == 2
        && m["run"].is_string()
        && (view["runId"] == m["run"]
            || view["tasks"].as_array().is_some_and(|rows| {
                rows.iter()
                    .any(|t| t["kind"] == "script" && t["runId"] == m["run"])
            }));
    view["reward_screen_match"] = if hit {
        json!({"frames":2,"transport":"d3d11","run_id":m["run"]})
    } else {
        Value::Null
    };
    view["reward_recovery_pending"] = json!(pending(root).unwrap_or(true));
}
