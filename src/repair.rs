//! Repair is a proposal. No MCP write can install a plugin or grant authorization.
use crate::{bundle::Bundle, monitor, packs, plugins, queue};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{fs, path::PathBuf};
fn folder() -> Result<PathBuf> {
    let d = packs::home()?.join("local");
    fs::create_dir_all(&d)?;
    ensure!(packs::plain(&d)?.is_dir(), "invalid settings folder");
    Ok(d)
}
pub fn enabled() -> Result<bool> {
    let p = folder()?.join("compatibility.json");
    if !p.try_exists()? {
        return Ok(true);
    }
    let m = packs::plain(&p)?;
    ensure!(m.is_file() && m.len() < 64, "invalid setting");
    Ok(serde_json::from_slice(&fs::read(p)?)?)
}
pub fn configure(on: bool) -> Result<Value> {
    plugins::atomic(
        &folder()?.join("compatibility.json"),
        &serde_json::to_vec(&on)?,
    )?;
    Ok(json!({"compatibility":on}))
}
fn candidates() -> Result<PathBuf> {
    let d = folder()?.join("repairs");
    fs::create_dir_all(&d)?;
    ensure!(packs::plain(&d)?.is_dir(), "invalid repair folder");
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
    let m = packs::plain(&p)?;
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
    let home = packs::home()?;
    for marker in [
        "STOP",
        "runs/rust-daily/input.pending",
        "runs/rust-daily/pending.json",
        "runs/daily/pending-scope.json",
    ] {
        ensure!(
            !home.join(marker).try_exists()?,
            "stopped or unresolved operation"
        );
    }
    Ok(())
}
pub fn stage(args: &Value) -> Result<Value> {
    check_ready()?;
    let target = queue::id(&args["target"])?;
    let run = monitor::latest(target)?;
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
    ensure!(
        old.digest != updated.digest
            && old.graphs[id].size == updated.graphs[id].size
            && updated.graphs[id].budget <= 32,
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
pub fn recoverable(e: &anyhow::Error) -> bool {
    matches!(
        e.to_string().as_str(),
        "unknown screen; handoff"
            | "ambiguous screen; handoff"
            | "transition timeout; handoff"
            | "ambiguous transition; handoff"
            | "unexpected state; handoff"
            | "repeated action; handoff"
            | "previous screen returned; handoff"
            | "unstable screen; handoff"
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
pub fn pending(run: &Value) -> Result<Option<String>> {
    let path = reference(run)?;
    if !path.try_exists()? {
        return Ok(None);
    }
    let m = packs::plain(&path)?;
    ensure!(m.is_file() && m.len() == 64, "invalid repair reference");
    let pin = fs::read_to_string(path)?;
    ensure!(queue::digest(&json!(pin)), "invalid repair reference");
    Ok(Some(pin))
}
