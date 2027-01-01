//! Activity repair proposals and the enriched handoff view.
use crate::local_paths::access::{enabled, is_full_access};
use crate::modules::activity::max_budget;
use crate::{
    bundle::Bundle,
    journal::live,
    local_paths::{self, access::folder},
    plugins, queue,
};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{fs, path::PathBuf};

pub(crate) fn latest(target: &str) -> Result<Value> {
    let mut run = live::read(target)?;
    if run["route"] == "slow" && run["state"] == "handoff" {
        attach_pending(&mut run)?;
    }
    Ok(run)
}
fn candidates() -> Result<PathBuf> {
    let d = folder()?.join("repairs");
    fs::create_dir_all(&d)?;
    ensure!(local_paths::plain(&d)?.is_dir(), "invalid repair folder");
    Ok(d)
}
pub fn candidate(pin: &Value) -> Result<Bundle> {
    Ok(checked_candidate(pin)?.0)
}
fn proposal_id(base: &str, bytes: &[u8]) -> String {
    plugins::hash(format!("{base}:{}", plugins::hash(bytes)).as_bytes())
}
pub fn checked_candidate(pin: &Value) -> Result<(Bundle, String)> {
    ensure!(queue::digest(pin), "invalid repair id");
    let hash = pin.as_str().unwrap();
    let p = candidates()?.join(format!("{hash}.smlpack"));
    let m = local_paths::plain(&p)?;
    ensure!(
        m.is_file() && m.len() <= crate::bundle::MAX as u64,
        "invalid proposal"
    );
    let data = fs::read(p)?;
    let bundle = Bundle::decode(&data)?;
    let base = plugins::get(&bundle.meta.id)?.program()?.digest;
    ensure!(
        proposal_id(&base, &data) == hash,
        "candidate or original changed"
    );
    Ok((bundle, base))
}
pub fn check_ready() -> Result<()> {
    ensure!(enabled()?, "slow repair is disabled");
    // Editing a candidate or checking a read-only preview grants no input.
    ensure!(!local_paths::home()?.join("STOP").try_exists()?, "stopped");
    Ok(())
}

pub fn stage(args: &Value) -> Result<Value> {
    check_ready()?;
    let target = queue::id(&args["target"])?;
    let _decision = live::decision_lock(target)?;
    let run = latest(target)?;
    ensure!(
        run["route"] == "slow" && run["id"] == args["run_id"] && run["digest"] == args["digest"],
        "stale or ineligible repair"
    );
    let id = queue::id(&run["pack"])?;
    let mut b = plugins::get(id)?;
    let old = b.program()?;
    ensure!(old.digest == run["digest"], "original changed");
    let version = args["version"]
        .as_str()
        .context("missing version")?
        .parse()?;
    ensure!(version > b.meta.version, "increment plugin version");
    b.meta.version = version;
    for (name, graph) in args["graphs"].as_object().context("expected graphs map")? {
        ensure!(b.graphs.contains_key(name), "unknown module");
        b.graphs.insert(name.clone(), graph.clone());
    }
    let updated = b.program()?;
    let budget_limit = max_budget(is_full_access()?);
    ensure!(
        old.digest != updated.digest
            && old.graphs[id].size == updated.graphs[id].size
            && updated.graphs[id].budget <= budget_limit,
        "unchanged or incompatible repair"
    );
    let bytes = b.encode()?;
    let pin = proposal_id(&old.digest, &bytes);
    let path = candidates()?.join(format!("{pin}.smlpack"));
    plugins::atomic(&path, &bytes)?;
    plugins::atomic(&reference(&run)?, pin.as_bytes())?;
    Ok(
        json!({"candidate":pin,"installed":false,"input_authorized":false,"version":b.meta.version,"watch":{"target":target,"pack":id,"digest":updated.digest,"candidate":pin}}),
    )
}

fn reference(run: &Value) -> Result<PathBuf> {
    let key = plugins::hash(&serde_json::to_vec(&(
        &run["target"],
        &run["id"],
        &run["digest"],
    ))?);
    Ok(candidates()?.join(format!("run-{key}.txt")))
}
fn attach_pending(run: &mut Value) -> Result<()> {
    let path = reference(run)?;
    if !path.try_exists()? {
        run["proposal"] = Value::Null;
        return Ok(());
    }
    let m = local_paths::plain(&path)?;
    ensure!(m.is_file() && m.len() == 64, "invalid repair reference");
    let pin = json!(fs::read_to_string(path)?);
    ensure!(queue::digest(&pin), "invalid repair reference");
    if checked_candidate(&pin)
        .is_ok_and(|(bundle, base)| run["pack"] == bundle.meta.id && run["digest"] == base)
    {
        run["proposal"] = pin;
    } else {
        run["proposal"] = Value::Null;
        run["proposal_unavailable"] = json!(true);
    }
    Ok(())
}
