//! Local, non-executable UI notes. Never use these as input bindings.
use crate::{event, packs, plugins};
use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{collections::BTreeMap, fs, path::PathBuf};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Guide {
    game_name: String,
    source: String,
    screens: BTreeMap<String, String>,
    keys: BTreeMap<String, String>,
}
fn validate(v: &Value) -> Result<String> {
    let g: Guide = serde_json::from_value(v.clone())?;
    event::validate_schedule(Some(&g.game_name), None)?;
    let text = |s: &str| {
        !s.trim().is_empty() && s.chars().count() <= 512 && !s.chars().any(char::is_control)
    };
    ensure!(
        text(&g.source) && (1..=128).contains(&(g.screens.len() + g.keys.len())),
        "invalid source or empty guide"
    );
    for (k, v) in g.screens.iter().chain(&g.keys) {
        ensure!(
            text(k) && k.chars().count() <= 48 && text(v),
            "invalid guide entry"
        );
    }
    Ok(g.game_name)
}
fn path() -> Result<PathBuf> {
    let dir = packs::home()?.join("local");
    fs::create_dir_all(&dir)?;
    ensure!(packs::plain(&dir)?.is_dir(), "invalid local directory");
    Ok(dir.join("game-guides.json"))
}
fn load() -> Result<BTreeMap<String, Value>> {
    let p = path()?;
    if !p.try_exists()? {
        return Ok(BTreeMap::new());
    }
    let m = packs::plain(&p)?;
    ensure!(m.is_file() && m.len() <= 1048576, "invalid game guides");
    let notes: BTreeMap<String, Value> = serde_json::from_slice(&fs::read(p)?)?;
    for (name, v) in &notes {
        ensure!(&validate(v)? == name, "guide name mismatch");
    }
    Ok(notes)
}
pub fn get(name: &str) -> Result<Value> {
    Ok(load()?.remove(name).unwrap_or(Value::Null))
}
#[cfg(windows)]
pub fn list() -> Result<Vec<Value>> {
    Ok(load()?.into_values().collect())
}
pub fn save(args: &Value) -> Result<Value> {
    let v = &args["guide"];
    let game = validate(v)?;
    let p = path()?;
    let lock = fs::File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(p.with_extension("lock"))?;
    lock.try_lock()?;
    let mut notes = load()?;
    let full = crate::repair::is_full_access().unwrap_or(false);
    if let Some(existing) = notes.get(&game) {
        ensure!(
            (full && args.get("previous").is_none()) || args["previous"] == *existing,
            "guide changed; read game_guide and provide previous"
        );
    } else {
        ensure!(args.get("previous").is_none(), "guide no longer exists");
    }
    notes.insert(game.clone(), v.clone());
    let data = serde_json::to_vec_pretty(&notes)?;
    ensure!(data.len() <= 1048576, "game guides full");
    plugins::atomic(&p, &data)?;
    Ok(json!({"game_name":game,"local_only":true,"input_authorized":false}))
}
pub fn read(args: &Value) -> Result<Value> {
    if let Some(game) = args.get("game_name") {
        return Ok(
            json!({"guide":get(game.as_str().context("missing game name")?)?,"input_authorized":false}),
        );
    }
    Ok(json!({"games":load()?.keys().collect::<Vec<_>>()}))
}
