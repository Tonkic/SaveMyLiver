//! Shared packages contain data only. Machine state never defaults to the checkout.
use crate::{event, modules, queue};
use anyhow::{Context, Result, ensure};
use serde_json::Value;
use std::{
    env, fs,
    path::{Path, PathBuf},
};

// Keep existing call sites stable; lower-level consumers use local_paths directly.
#[cfg(test)]
pub(crate) use crate::local_paths::validate_home;
pub(crate) use crate::local_paths::{home, plain};

pub(crate) fn read_graph_data(root: &Path, name: &str) -> Result<Value> {
    ensure!(
        queue::token(name) && name == name.to_ascii_lowercase(),
        "invalid pack id"
    );
    let dir = root.join(name);
    ensure!(
        plain(root)?.is_dir() && plain(&dir)?.is_dir(),
        "invalid pack directory"
    );
    let file = dir.join("graph.json");
    let meta = plain(&file)?;
    ensure!(
        meta.is_file() && meta.len() < 262144 && fs::read_dir(&dir)?.count() == 1,
        "a portable pack must contain only graph.json"
    );
    Ok(serde_json::from_slice(&fs::read(file)?)?)
}
#[cfg(test)]
pub fn load(root: &Path, name: &str) -> Result<modules::Program> {
    modules::Program::from_reader(name, |id| read_graph_data(root, id))
}
pub fn directory() -> PathBuf {
    env::var_os("SML_PACKS")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            let bundled = env::current_exe()
                .unwrap_or_default()
                .with_file_name("event_packs");
            if !bundled.exists() && Path::new("Cargo.toml").exists() {
                PathBuf::from("event_packs")
            } else {
                bundled
            }
        })
}
pub fn call(name: &str, args: &Value) -> Result<Value> {
    if name == "event_catalog" {
        return crate::plugins::list();
    }
    let id = queue::id(&args["pack"])?;
    let bundle = if let Some(pin) = args.get("candidate") {
        let b = crate::repair::candidate(pin)?;
        ensure!(b.meta.id == id, "wrong candidate");
        b
    } else {
        crate::plugins::get(id)?
    };
    let program = bundle.program()?;
    if name == "event_context" {
        let mut info = program.info();
        if let Some(game) = program.graphs[id].game_name.as_deref() {
            info["local_guide"] = crate::guides::get(game)?;
        }
        info["version"] = serde_json::json!(bundle.meta.version);
        let target_module = if let Some(module) = args.get("module") {
            let module = queue::id(module)?;
            info["graph"] = bundle
                .graphs
                .get(module)
                .context("module not in this plugin")?
                .clone();
            info["module"] = serde_json::json!(module);
            module
        } else {
            id
        };
        if let Some(graph) = program.graphs.get(target_module) {
            let warnings = event::audit(graph);
            if !warnings.is_empty() {
                info["warnings"] = serde_json::json!(warnings);
            }
        }
        return Ok(info);
    }
    modules::simulate(&program, &args["frames"])
}
