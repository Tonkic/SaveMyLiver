//! Merge a project-local stdio registration without replacing other servers.
use crate::{packs, plugins};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{fs, path::Path};
pub fn setup(project: &Path) -> Result<Value> {
    ensure!(packs::plain(project)?.is_dir(), "choose a project folder");
    let dir = project.join(".pi");
    if !dir.try_exists()? {
        fs::create_dir(&dir)?;
    }
    ensure!(packs::plain(&dir)?.is_dir(), "linked config refused");
    let path = dir.join("mcp.json");
    let old = if path.try_exists()? {
        let m = packs::plain(&path)?;
        ensure!(
            m.is_file() && m.len() < 1048576,
            "invalid MCP configuration"
        );
        Some(fs::read(&path)?)
    } else {
        None
    };
    let mut cfg: Value = if let Some(bytes) = &old {
        serde_json::from_slice(bytes.strip_prefix(&[239, 187, 191]).unwrap_or(bytes))?
    } else {
        json!({})
    };
    let table = cfg
        .as_object_mut()
        .context("expected JSON object")?
        .entry("mcpServers")
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .context("invalid mcpServers")?;
    let exe = std::env::current_exe()?;
    let config = json!({"command":exe,"args":["mcp"],"exposure":"eager"});
    if table.get("savemyliver") == Some(&config) {
        return Ok(json!({"path":path,"changed":false}));
    }
    table.insert("savemyliver".into(), config);
    let mut backup = None;
    if let Some(bytes) = old {
        let p = dir.join(format!("mcp-{}.bak", uuid::Uuid::new_v4()));
        plugins::atomic(&p, &bytes)?;
        backup = Some(p);
        ensure!(fs::read(&path)? == bytes, "configuration changed");
    }
    plugins::atomic(&path, &serde_json::to_vec_pretty(&cfg)?)?;
    Ok(json!({"path":path,"changed":true,"backup":backup,"restart_host":true}))
}
