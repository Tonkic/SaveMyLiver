//! Opt-in local exploration. No model calls, installation, or automatic retries.
pub(crate) mod candidate;
mod compare;
mod policy;
mod rating;
mod store;
mod summary;
#[cfg(test)]
mod tests;
pub(crate) mod trial;
mod versions;
use crate::{exploration_evidence as ev, frames::Target, queue};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{
    cell::RefCell,
    fs::{self, File},
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
pub(crate) trait Source {
    fn target(&self, args: &Value) -> Result<(Target, Value)>;
    fn base(&self, id: &str) -> Result<crate::bundle::Bundle>;
}
pub(crate) trait Trial: Source {
    fn execute(&self, name: &str, args: &Value, program: crate::modules::Program) -> Result<Value>;
}

#[cfg(test)]
struct Offline;
#[cfg(test)]
impl Source for Offline {
    fn target(&self, _: &Value) -> Result<(Target, Value)> {
        panic!("offline exploration must not probe a window")
    }
    fn base(&self, _: &str) -> Result<crate::bundle::Bundle> {
        panic!("unexpected installed pack lookup")
    }
}
#[cfg(test)]
impl Trial for Offline {
    fn execute(&self, _: &str, _: &Value, _: crate::modules::Program) -> Result<Value> {
        panic!("no trial execution")
    }
}

struct Session {
    dir: PathBuf,
    activity: String,
    target: Target,
    generation: Value,
    start: Instant,
    deadline: Instant,
    _lane: File,
    _writer: File,
}
thread_local! {static SESSION:RefCell<Option<Session>>=const {RefCell::new(None)};}
fn now() -> Result<u64> {
    Ok(SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs())
}
fn number(a: &Value, k: &str, default: u64, min: u64, max: u64) -> Result<u64> {
    let n = a
        .get(k)
        .map_or(Some(default), Value::as_u64)
        .context("invalid number")?;
    ensure!((min..=max).contains(&n), "option outside limits");
    Ok(n)
}
fn bump(t: &mut Value) {
    t["revision"] = json!(t["revision"].as_u64().unwrap_or_default() + 1);
}
const ACTIONS: &[&str] = &[
    "help",
    "start",
    "list",
    "status",
    "begin_round",
    "end_round",
    "stop",
    "summary",
    "step",
    "annotate",
    "delete",
    "draft",
    "stage",
    "compare",
    "checkout",
    "promote",
    "versions",
];
pub fn properties() -> Value {
    let mut v = json!({"action":{"type":"string","enum":ACTIONS}});
    for (ty, keys) in [
        (
            "string",
            "target channel_id process_exe exploration_id round_id filter purpose risk draft_digest version_digest parent_version pack reason base_pack base_digest left right version",
        ),
        ("boolean", "confirm_record confirm_delete"),
        ("object", "scope goal limits graphs"),
        ("array", "regions range"),
        (
            "integer",
            "step_id radius offset limit related_step retention_days capacity_mib expected_revision",
        ),
    ] {
        for key in keys.split_whitespace() {
            v[key] = json!({"type":ty});
        }
    }
    v
}
fn status(t: &Value, dir: &Path) -> Value {
    let rounds = t["rounds"].as_array().unwrap();
    let last = rounds.last().unwrap_or(&Value::Null);
    let orphan = last["state"] == "open" && store::lock(dir, "writer").is_ok();
    json!({"exploration_id":t["exploration_id"],"scope":t["scope"],"created":t["created"],"goal":t["goal"],"limits":t["limits"],"spent":t["spent"],"expires":t["expires"],"revision":t["revision"],"rounds":rounds.len(),"round_id":last["round_id"],"activity_id":last["activity_id"],"state":if orphan {json!("incomplete")}else{last["state"].clone()},"steps":last["steps"],"dropped":last["dropped"],"pending":last["pending"],"stopped":t["stopped"]==true,"testing":t["testing"],"best_observed":t["best_observed"],"stable":t["stable"],"candidate":t["candidate"],"last_result":last["outcome"],"input_authorized":false})
}
fn begin(
    source: &impl Source,
    base: &Path,
    dir: PathBuf,
    mut t: Value,
    a: &Value,
    writer: File,
) -> Result<Value> {
    ensure!(
        SESSION.with_borrow(Option::is_none),
        "finish the active round first"
    );
    let (left, _) = policy::remaining(&t)?;
    let start = Instant::now();
    let rounds = t["rounds"].as_array().context("invalid rounds")?;
    ensure!(
        rounds.len() < number(&t["limits"], "rounds", 1, 1, 64)? as usize
            && rounds.last().is_none_or(|r| r["state"] == "sealed"),
        "round limit or unresolved round"
    );
    let (target, generation) = source.target(a)?;
    let game = target
        .process_exe
        .as_deref()
        .context("game window required")?
        .to_ascii_lowercase();
    let scope_key =
        ev::hash(format!("{}:{game}:{:?}", t["exploration_id"], target.size).as_bytes());
    if rounds.is_empty() {
        t["scope_key"] = json!(scope_key);
    } else {
        ensure!(
            t["scope_key"] == scope_key,
            "game or resolution changed; create a separate exploration"
        );
    }
    let lane = store::lock(base, &ev::hash(target.channel_id.as_bytes()))?;
    let regions: Vec<ev::Region> = serde_json::from_value(t["regions"].clone())?;
    ensure!(
        regions
            .iter()
            .all(|[x, y, w, h]| x.saturating_add(*w) <= target.size[0]
                && y.saturating_add(*h) <= target.size[1]),
        "region outside window"
    );
    let round = uuid::Uuid::new_v4().to_string();
    let activity = format!("smlx-{round}");
    let binding = ev::hash(format!("{round}:{}:{generation}", target.channel_id).as_bytes());
    if let Some(pin) = a.get("parent_version") {
        versions::bundle(&dir, &t, pin)?;
        t["testing"] = pin.clone();
    }
    let r = json!({"round_id":round,"parent_version":a["parent_version"],"activity_id":activity,"size":target.size,"binding":binding,"start":now()?,"state":"open","calls":[],"steps":0,"dropped":0,"pending":false,"goal_met":"unknown"});
    t["rounds"].as_array_mut().unwrap().push(r);
    bump(&mut t);
    store::save(&dir, &t)?;
    SESSION.with_borrow_mut(|s| {
        *s = Some(Session {
            dir: dir.clone(),
            activity,
            target,
            generation,
            start,
            deadline: start + Duration::from_secs(left),
            _lane: lane,
            _writer: writer,
        })
    });
    Ok(status(&t, &dir))
}
pub(crate) fn run(source: &impl Source, a: &Value) -> Result<Value> {
    let action = policy::validate(a)?;
    if action == "help" {
        return Ok(
            json!({"actions":ACTIONS,"input_authorized":false,"start":{"target":"demo","confirm_record":true,"risk":"no_cost","scope":{"game":"demo","rules":"v1","stage":"a","difficulty":"normal"},"goal":{"metric":"stage_reached","condition":"checkpoint"},"regions":[[40,40,80,24]],"limits":{"rounds":3,"seconds":300,"actions":32,"failures":2,"no_progress_rounds":2,"resource_units":0}},"hint":"Use returned activity_id only for this round; end_round then summary. No private regions or text."}),
        );
    }
    let base = store::root()?;
    if action == "list" {
        return summary::page(store::list(&base)?, a);
    }
    if action == "start" {
        let t = policy::new_task(a)?;
        let dir = base.join(queue::id(&t["exploration_id"])?);
        fs::create_dir(&dir)?;
        let writer = store::lock(&dir, "writer")?;
        let result = begin(source, &base, dir.clone(), t, a, writer);
        if result.is_err() {
            let _ = fs::remove_file(dir.join("writer.lock"));
            let _ = fs::remove_dir(dir);
        }
        return result;
    }
    let dir = store::directory(&base, queue::id(&a["exploration_id"])?)?;
    if action == "delete" {
        store::delete(&dir)?;
        return Ok(json!({"deleted":true}));
    }
    let mine = SESSION.with_borrow(|s| s.as_ref().is_some_and(|s| s.dir == dir));
    let write = !matches!(action, "status" | "step" | "summary");
    let guard = if write && !mine {
        Some(store::lock(&dir, "writer")?)
    } else {
        None
    };
    let mut t = store::load(&dir)?;
    if action == "status" {
        return Ok(status(&t, &dir));
    }
    if action == "begin_round" {
        return begin(
            source,
            &base,
            dir,
            t,
            a,
            guard.context("round already active")?,
        );
    }
    if action == "promote" {
        ensure!(!mine, "close the current round before promotion");
        let candidate = candidate::create(
            &dir,
            &t,
            &a["version_digest"],
            a["version"].as_str().unwrap_or("0.1.0"),
        )?;
        t["candidate"] = candidate.clone();
        bump(&mut t);
        store::save(&dir, &t)?;
        return Ok(candidate);
    }
    if matches!(
        action,
        "draft" | "stage" | "versions" | "compare" | "checkout"
    ) {
        return versions::run(source, &dir, &mut t, a);
    }
    let index = t["rounds"]
        .as_array()
        .unwrap()
        .iter()
        .position(|r| r["round_id"] == a["round_id"])
        .context("unknown round")?;
    if matches!(action, "end_round" | "stop") {
        let r = &mut t["rounds"][index];
        ensure!(
            r["state"] == "open" || r["state"] == "blocked",
            "round already closed"
        );
        let incomplete = !mine || r["pending"] == true || r["dropped"] != 0;
        let failed = r["state"] == "blocked" || incomplete;
        r["state"] = json!(if incomplete { "incomplete" } else { "sealed" });
        r["end"] = json!(now()?);
        let progress = r["progress"] == true;
        let progress = if r["trial_id"].is_string() {
            let best = t["best_observed"]["value"].as_u64();
            let result = &t["rounds"][index]["outcome"];
            result["verified"] == true
                && result["value"]
                    .as_u64()
                    .is_some_and(|v| best.is_none_or(|old| v < old))
        } else {
            progress
        };
        compare::update(&mut t, index);
        if !failed && action == "end_round" && t["rounds"][index]["goal_met"] == true {
            let pin = t["best_observed"]["version"].clone();
            t["candidate"]=candidate::create(&dir,&t,&pin,"0.1.0").unwrap_or_else(|_|json!({"review_required":true,"reason":"coverage_or_evidence_incomplete","installed":false}));
        }
        if failed {
            increment(&mut t, "failures", 1);
        } else {
            t["failures"] = json!(0);
        }
        if progress {
            t["stalled"] = json!(0);
        } else {
            increment(&mut t, "stalled", 1);
        }
        if action == "stop" || incomplete {
            t["stopped"] = json!(true);
        }
        bump(&mut t);
        let saved = store::save(&dir, &t);
        if mine {
            SESSION.with_borrow_mut(|s| {
                s.take();
            });
        }
        saved?;
        return Ok(status(&t, &dir));
    }
    ensure!(
        now()? < t["expires"].as_u64().context("invalid expiry")?,
        "exploration expired; list to clean up"
    );
    if action == "annotate" {
        let count = t["rounds"][index]["steps"]
            .as_u64()
            .context("invalid steps")?;
        let id = number(a, "step_id", 0, 1, count)?;
        if a.get("related_step").is_some() {
            number(a, "related_step", 0, 1, id - 1)?;
        }
        t["annotations"].as_array_mut().context("invalid annotations")?.push(json!({"round_id":a["round_id"],"step_id":id,"purpose":a["purpose"],"related_step":a["related_step"],"verified":false}));
        bump(&mut t);
        store::save(&dir, &t)?;
        return Ok(status(&t, &dir));
    }
    summary::review(&dir, &t, index, a)
}
fn increment(t: &mut Value, k: &str, n: u64) {
    t[k] = json!(t[k].as_u64().unwrap_or_default().saturating_add(n));
}
pub(crate) fn capture(
    provider: &impl Trial,
    name: &str,
    id: Option<&str>,
    args: Value,
    run: impl FnOnce(Value) -> Result<Value>,
) -> Result<Value> {
    let Some(id) = id.filter(|v| v.starts_with("smlx-")) else {
        return run(args);
    };
    SESSION.with_borrow(|session| {
        let s = session
            .as_ref()
            .filter(|s| s.activity == id)
            .context("inactive exploration; check exploration status and activity_id")?;
        record_call(provider, s, name, id, args, run)
    })
}
fn record_call(
    provider: &impl Trial,
    s: &Session,
    name: &str,
    id: &str,
    args: Value,
    run: impl FnOnce(Value) -> Result<Value>,
) -> Result<Value> {
    let mut t = store::load(&s.dir)?;
    let (left, remaining) = policy::remaining(&t)?;
    let i = t["rounds"]
        .as_array()
        .unwrap()
        .len()
        .checked_sub(1)
        .context("no round")?;
    let r = &mut t["rounds"][i];
    ensure!(
        r["state"] == "open"
            && r["activity_id"] == id
            && r["pending"] == false
            && Instant::now() < s.deadline,
        "exploration blocked"
    );
    let script = matches!(name, "script_run" | "script_patrol");
    let input = matches!(
        name,
        "event_execute" | "game_input" | "game_align" | "game_navigate"
    ) || script;
    if !policy::allowed(name, &args)
        || (script && (args["channel_id"] != s.target.channel_id || args.get("channel").is_some()))
        || (input && t["risk"] != "no_cost")
    {
        t["rounds"][i]["state"] = json!("blocked");
        t["rounds"][i]["reason"] = json!("outside_recording_scope");
        store::save(&s.dir, &t)?;
        bail!("outside authorized exploration scope; recording paused");
    }
    if input && t["rounds"][i]["trial_id"].is_string() {
        bail!("trial already attempted; verify release and end round");
    }
    if script {
        // Never turn a recording subscription into a general queue dispatcher.
        let is_status = matches!(args["action"].as_str(), Some("status" | "check"));
        let reviewed = name == "script_run"
            && queue::digest(&args["task_digest"])
            && args["confirm_input"] == true
            && args["pre_check"]["require"]["process_exe"].as_str()
                == s.target.process_exe.as_deref()
            && args["timeout_secs"]
                .as_u64()
                .is_some_and(|n| n > 0 && n <= left);
        ensure!(
            is_status || reviewed,
            "only a reviewed, bounded helper may be linked to an exploration"
        );
    }
    let mut args = args;
    let program = trial::prepare(&s.dir, &mut t, i, name, &args, remaining)?;
    let experiment = program.is_some();
    if experiment {
        args["reviewed_entry"] = t["rounds"][i]["entry"].clone();
    }
    if !script {
        args["auto_connect"] = json!(false);
        let verified = provider.target(&args).is_ok_and(|(target, generation)| {
            generation == s.generation
                && target.channel_id == s.target.channel_id
                && target.window_identity == s.target.window_identity
                && target.window_ref == s.target.window_ref
                && target.size == s.target.size
                && target.client_origin == s.target.client_origin
                && target.process_exe == s.target.process_exe
        });
        if !verified {
            t["rounds"][i]["state"] = json!("blocked");
            t["rounds"][i]["reason"] = json!("window_or_generation_changed");
            store::save(&s.dir, &t)?;
            bail!("exploration window or generation unavailable");
        }
    }
    let (tx, done) = store::writer(&s.dir, &t)?;
    let mut c = ev::Capture {
        regions: serde_json::from_value(t["regions"].clone())?,
        generation: s.generation.clone(),
        origin: s.target.client_origin,
        remaining,
        channel: s.target.channel_id.clone(),
        reference: s.target.window_ref.clone().context("missing reference")?,
        size: s.target.size,
        deadline: s.deadline.min(Instant::now() + Duration::from_secs(left)),
        tx,
        source: name.to_owned(),
        start: s.start,
        dropped: 0,
        count: 0,
        spent: 0,
        failed: false,
        frames: Default::default(),
        current: Value::Null,
        node: Value::Null,
        closed: json!("unknown"),
        deferred: Default::default(),
        context: json!({"round_id":t["rounds"][i]["round_id"],"trial_id":t["rounds"][i]["trial_id"],"version":t["rounds"][i]["parent_version"],"binding":t["rounds"][i]["binding"],"call":t["rounds"][i]["calls"].as_array().context("invalid calls")?.len()+1}),
    };
    t["rounds"][i]["pending"] = json!(true);
    store::save(&s.dir, &t)?;
    let before = s.start.elapsed().as_micros();
    let mut result = if let Some(program) = program {
        ev::install(c);
        let mut reply = provider.execute(name, &args, program);
        c = ev::take();
        if let Ok(v) = &mut reply {
            v["experiment_digest"] = args["digest"].clone();
        }
        reply
    } else if script {
        c.begin(json!({"kind":"script_boundary"}));
        c.spent = 1;
        run(args)
    } else {
        ev::install(c);
        let result = run(args);
        c = ev::take();
        result
    };
    if c.current.is_null() {
        let frames = std::mem::take(&mut c.frames);
        c.begin(json!({"kind":if input{"no_receipt"}else{"observe"}}));
        c.frames = frames;
    }
    let progress = c.current["released"] == true
        && ev::stable(&c.current["before"], 0)
            .zip(ev::stable(&json!(c.frames), 0))
            .is_some_and(|(a, b)| a != b);
    c.flush();
    drop(c.tx);
    let pin = done
        .recv_timeout(Duration::from_secs(2))
        .ok()
        .and_then(Result::ok);
    let out = result.as_ref().ok().unwrap_or(&Value::Null);
    let reason = if c.failed {
        "release_unknown"
    } else if pin.is_none() {
        "write_failure"
    } else if c.dropped > 0 {
        "evidence_gap"
    } else if Instant::now() >= c.deadline {
        "timeout"
    } else {
        summary::reason(&result)
    };
    let failed = c.failed
        || result.is_err()
        || out["handoff"] == true
        || out["matched"] == false
        || pin.is_none()
        || c.dropped > 0
        || Instant::now() >= c.deadline;
    let r = &mut t["rounds"][i];
    let first = r["steps"].as_u64().unwrap_or_default() + 1;
    let call = json!({"source":name,"segment":pin,"first":first,"count":c.count,"lost":c.dropped,"spent":c.spent,"closed":c.closed,"start_us":before,"end_us":s.start.elapsed().as_micros(),"reason":reason,"failed":failed,"run_id":out["run_id"].as_str().and_then(|id|uuid::Uuid::parse_str(id).ok()).map(|v|v.to_string()),"matched":out["matched"].as_bool(),"idle":out["queue_idle"].as_bool()});
    r["calls"]
        .as_array_mut()
        .context("invalid calls")?
        .push(call);
    r["pending"] = json!(pin.is_none());
    increment(r, "steps", c.count);
    increment(r, "dropped", c.dropped);
    if failed || script {
        r["state"] = json!("blocked");
        r["reason"] = json!(if c.failed { "release_unknown" } else { reason });
    } else if progress && c.closed == true {
        r["progress"] = json!(true);
    }
    if experiment {
        trial::complete(
            &mut t,
            i,
            &mut result,
            failed,
            c.closed == true,
            &json!(c.frames),
        );
    }
    if experiment && name == "event_execute" && !failed {
        let snapshot = trial::proof(&t["rounds"][i]);
        let proof = versions::put(&s.dir, &t, &snapshot)
            .context("trial receipt write failed; check trial state")?;
        t["rounds"][i]["proof"] = json!(proof);
    }
    increment(&mut t, "spent", c.spent);
    bump(&mut t);
    store::save(&s.dir, &t).context("evidence commit failed; check exploration status")?;
    ensure!(
        pin.is_some() && c.dropped == 0,
        "incomplete exploration evidence; review round summary"
    );
    result
}
