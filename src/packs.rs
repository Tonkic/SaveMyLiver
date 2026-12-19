//! Shared packages contain data only. Machine state never defaults to the checkout.
use crate::{event, queue};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    env, fs,
    path::{Path, PathBuf},
};

pub fn home() -> Result<PathBuf> {
    let path = if let Some(p) = env::var_os("SML_HOME") {
        PathBuf::from(p)
    } else if cfg!(windows) {
        PathBuf::from(env::var_os("LOCALAPPDATA").context("missing local data directory")?)
            .join("SaveMyLiver")
    } else {
        env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .or_else(|| env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
            .context("missing user home")?
            .join("savemyliver")
    };
    validate_home(&path)?;
    Ok(path)
}

pub fn validate_home(path: &Path) -> Result<()> {
    ensure!(
        path.is_absolute()
            && !path
                .components()
                .any(|c| matches!(c, std::path::Component::ParentDir)),
        "SML_HOME must be absolute and normalized"
    );
    let existing = path
        .ancestors()
        .find(|p| p.exists())
        .context("missing volume")?
        .canonicalize()?;
    for dir in existing.ancestors() {
        ensure!(
            !(dir.join(".git").try_exists()?
                || (dir.join("Cargo.toml").is_file() && dir.join("event_packs").is_dir())),
            "keep user data outside source repositories"
        );
    }
    let packs = env::var_os("SML_PACKS")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("event_packs"));
    if let Ok(root) = packs.canonicalize() {
        ensure!(
            !existing.starts_with(root),
            "keep user data outside event packs"
        );
    }
    for sub in ["local", "runs", "runs/rust-daily"] {
        let p = path.join(sub);
        if p.try_exists()? {
            ensure!(plain(&p)?.is_dir(), "unexpected data link");
        }
    }
    Ok(())
}

fn plain(path: &Path) -> Result<fs::Metadata> {
    let m = fs::symlink_metadata(path)?;
    ensure!(!m.is_symlink(), "links are not supported");
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        ensure!(m.file_attributes() & 0x400 == 0, "no reparse points");
    }
    Ok(m)
}
pub fn read_graph(root: &Path, name: &str) -> Result<(Value, event::Graph, String)> {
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
    let graph: Value = serde_json::from_slice(&fs::read(file)?)?;
    let (parsed, digest) = event::validate(&graph)?;
    Ok((graph, parsed, digest))
}
pub fn load(root: &Path, name: &str) -> Result<Value> {
    Ok(crate::modules::Program::resolve(root, name)?.info())
}
pub fn directory() -> PathBuf {
    env::var_os("SML_PACKS")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("event_packs"))
}
pub fn call(name: &str, args: &Value) -> Result<Value> {
    let root = directory();
    if name == "event_catalog" {
        ensure!(plain(&root)?.is_dir(), "invalid pack root");
        let mut packs = vec![];
        for item in fs::read_dir(&root)? {
            let entry = item?;
            let id = entry
                .file_name()
                .into_string()
                .map_err(|_| anyhow::anyhow!("invalid pack name"))?;
            let mut info = load(&root, &id)?;
            info.as_object_mut().unwrap().remove("graph");
            packs.push(info);
        }
        packs.sort_by(|a, b| a["pack"].as_str().cmp(&b["pack"].as_str()));
        return Ok(json!({"packs":packs}));
    }
    let program = crate::modules::Program::resolve(&root, queue::id(&args["pack"])?)?;
    if name == "event_context" {
        return Ok(program.info());
    }
    event::simulate(&program, &args["frames"])
}
