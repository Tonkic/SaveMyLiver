//! All execution goes through the existing window loop, never through plugin installation.
use super::*;
use crate::modules::Program;

const CONFLICTS: &[&str] = &[
    "alternatives",
    "candidate",
    "graph",
    "max_segments",
    "adaptive_contrast",
    "ignore_loop",
    "allow_busy_queue",
    "cache_frames",
];
fn required(name: &str) -> &'static [&'static str] {
    match name {
        "event_watch" | "event_execute" => &["exploration_id", "version_digest", "round_id"],
        _ => &["exploration_id", "version_digest"],
    }
}
pub(crate) fn schema(name: &str) -> Value {
    json!({"type":"object","additionalProperties":false,"required":required(name),
        "properties":{"exploration_id":{"type":"string"},"version_digest":{"type":"string","pattern":"^[0-9a-f]{64}$"},"round_id":{"type":"string"}},
        "description":format!("隔离实验版。以下顶层字段须省略，即使值为 false：{}。",CONFLICTS.join("、"))})
}
fn reference<'a>(name: &str, a: &'a Value) -> Result<(&'a str, &'a str)> {
    let e = &a["experiment"];
    ensure!(
        e.as_object().is_some_and(|o| o
            .keys()
            .all(|k| matches!(k.as_str(), "exploration_id" | "round_id" | "version_digest")))
            && CONFLICTS.iter().all(|k| a.get(*k).is_none()),
        "conflicting experiment options"
    );
    ensure!(
        required(name).iter().all(|k| queue::id(&e[*k]).is_ok())
            && queue::digest(&e["version_digest"])
            && e.get("round_id").is_none_or(|v| queue::id(v).is_ok()),
        "invalid experiment reference"
    );
    Ok((
        queue::id(&e["exploration_id"])?,
        queue::id(&e["version_digest"])?,
    ))
}
pub fn route(name: &str, a: &Value) -> Result<Option<Value>> {
    if a.get("experiment").is_none() {
        ensure!(
            a.get("trial_id").is_none() && a.get("watch_id").is_none(),
            "experiment required"
        );
        return Ok(None);
    }
    let (id, pin) = reference(name, a)?;
    let dir = store::directory(&store::root()?, id)?;
    let _guard = if name == "event_run"
        && !SESSION.with_borrow(|s| s.as_ref().is_some_and(|s| s.dir == dir))
    {
        Some(store::lock(&dir, "writer")?)
    } else {
        None
    };
    let mut t = store::load(&dir)?;
    ensure!(
        now()? < t["expires"].as_u64().context("invalid expiry")?,
        "expired experiment"
    );
    let b = versions::bundle(&dir, &t, &json!(pin))?;
    ensure!(a["pack"] == b.meta.id, "wrong experiment pack");
    let p = b.program()?;
    match name {
        "event_context" => {
            let mut info = p.info();
            let module = a["module"].as_str().unwrap_or(&p.name);
            info["graph"] = b.graphs.get(module).context("unknown module")?.clone();
            info["warnings"] = json!(crate::event::audit(&p.graphs[module]));
            info["version"] = t["versions"][pin].clone();
            Ok(Some(info))
        }
        "event_run" => {
            let result = crate::modules::simulate(&p, &a["frames"])?;
            ensure!(
                a.get("activity_id").is_none(),
                "simulate outside recorded calls"
            );
            t["simulated"][pin] = json!(matches!(
                result["reason"].as_str(),
                Some("confirmed" | "after_click_handoff" | "after_key_handoff")
            ));
            store::save(&dir, &t)?;
            Ok(Some(result))
        }
        "event_watch" | "event_execute" => {
            ensure!(
                a["digest"] == p.digest
                    && a["activity_id"]
                        .as_str()
                        .is_some_and(|s| s.starts_with("smlx-")),
                "explicit recorded activity and graph digest required"
            );
            if name == "event_execute" {
                let trial = queue::id(&a["trial_id"])?;
                ensure!(
                    uuid::Uuid::parse_str(trial)?.to_string() == trial,
                    "trial_id must be a canonical UUID"
                );
                if let Some(r) = t["rounds"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|r| r["trial_id"] == trial)
                {
                    ensure!(
                        r["parent_version"] == pin && r["round_id"] == a["experiment"]["round_id"],
                        "trial conflict"
                    );
                    return Ok(Some(
                        json!({"duplicate":true,"pending":r["pending"],"outcome":r["outcome"],"input_authorized":false}),
                    ));
                }
            }
            Ok(None)
        }
        _ => bail!("unsupported experiment route"),
    }
}
pub fn prepare(
    dir: &Path,
    t: &mut Value,
    i: usize,
    name: &str,
    a: &Value,
    remaining: u64,
) -> Result<Option<Program>> {
    if a.get("experiment").is_none() {
        if matches!(
            name,
            "game_input"
                | "game_align"
                | "game_navigate"
                | "event_execute"
                | "script_run"
                | "script_patrol"
        ) {
            t["rounds"][i]["watch"] = Value::Null;
        }
        return Ok(None);
    }
    let (id, pin) = reference(name, a)?;
    let p = versions::bundle(dir, t, &json!(pin))?.program()?;
    ensure!(
        id == t["exploration_id"]
            && t["simulated"][pin] == true
            && a["pack"] == p.name
            && a["digest"] == p.digest,
        "simulate the pinned version first"
    );
    let r = &mut t["rounds"][i];
    ensure!(
        a["experiment"]["round_id"] == r["round_id"]
            && r["parent_version"] == pin
            && r["trial_id"].is_null(),
        "trial scope changed"
    );
    if name == "event_execute" {
        let watch = &r["watch"];
        ensure!(
            watch["trial_id"] == a["trial_id"],
            "trial ID not issued for this watch"
        );
        ensure!(
            crate::local_paths::access::is_full_access()?
                && a["confirm_input"] == true
                && a["watch_id"].is_string()
                && a["watch_id"] == watch["id"]
                && watch["digest"] == p.digest
                && watch["at"]
                    .as_u64()
                    .and_then(|at| now().ok()?.checked_sub(at))
                    .is_some_and(|age| age <= 60)
                && p.graphs[&p.name].budget as u64 <= remaining,
            "trial needs fresh watch, budget, full access and consent"
        );
        let trial = queue::id(&a["trial_id"])?;
        ensure!(
            uuid::Uuid::parse_str(trial)?.to_string() == trial,
            "invalid trial"
        );
        r["trial_id"] = json!(trial);
        r["reserved"] = json!(p.graphs[&p.name].budget);
        r["entry"] = r["watch"]["node"].clone();
    } else {
        ensure!(name == "event_watch", "invalid trial tool");
        r["watch"] = Value::Null;
    }
    Ok(Some(p))
}
pub(super) fn proof(r: &Value) -> Value {
    json!({"round_id":r["round_id"],"trial_id":r["trial_id"],"version":r["parent_version"],"binding":r["binding"],"coverage":r["coverage"],"outcome":r["outcome"]})
}

pub fn complete(
    t: &mut Value,
    i: usize,
    reply: &mut Result<Value>,
    failed: bool,
    closed: bool,
    frames: &Value,
) {
    let goal = t["goal"].clone();
    let r = &mut t["rounds"][i];
    if r["trial_id"].is_null() {
        if let Ok(out) = reply
            && !failed
            && matches!(
                out["reason"].as_str(),
                Some("before_click" | "before_key" | "before_sequence")
            )
        {
            let id = uuid::Uuid::new_v4().to_string();
            let trial = uuid::Uuid::new_v4().to_string();
            r["watch"] = json!({"id":id,"trial_id":trial,"at":now().ok(),"node":out["node"],"digest":out["experiment_digest"]});
            out["watch_id"] = json!(id);
            out["trial_id"] = json!(trial);
        }
        return;
    }
    let out = reply.as_ref().ok().unwrap_or(&Value::Null);
    let call = r["calls"].as_array().unwrap().last().unwrap();
    let verified = !failed
        && closed
        && out["reason"] == "confirmed"
        && call["spent"].as_u64().is_some_and(|v| v > 0);
    let terminal = ev::stable(frames, 0);
    let matched = verified && terminal.is_some_and(|v| goal["sha256"] == v);
    let value = if matched {
        match goal["metric"].as_str() {
            Some("elapsed_ms") => out["elapsed_us"].as_u64().map(|v| v.div_ceil(1000)),
            Some("actions") => call["spent"].as_u64(),
            Some("rating") => rating::rank(&goal, frames),
            Some("stage_reached") => Some(1),
            _ => None,
        }
    } else {
        None
    };
    let achieved = value.is_some_and(|v| {
        goal["threshold"].as_u64().is_some_and(|max| v <= max)
            || goal["metric"] == "stage_reached"
            || (goal["metric"] == "rating" && v == 1)
    });
    let label = value
        .and_then(|n| n.checked_sub(1))
        .and_then(|n| goal["levels"].as_array()?.get(n as usize))
        .and_then(|v| v["label"].as_str());
    let outcome = json!({"trial_id":r["trial_id"],"version":r["parent_version"],"verified":verified,"value":value,"rating":label,"achieved":achieved,"terminal":out["graph_terminal"],"segment":call["segment"],"reason":call["reason"],"spent":call["spent"],"elapsed_us":out["elapsed_us"].as_u64()});
    r["outcome"] = outcome;
    r["coverage"] = json!({"trace":out["trace"],"edges":out["verified_edges"],"terminal":out["graph_terminal"],"verified":verified});
    r["progress"] = json!(verified);
    if value.is_some() {
        r["goal_met"] = json!(achieved);
    }
    if achieved {
        t["stopped"] = json!(true);
    }
}
