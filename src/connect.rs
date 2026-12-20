//! Universal stdio MCP configuration and optional host registration.
use crate::{packs, plugins};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
};

const PI_EXPOSURE: &str = "direct";

fn user_home() -> Result<PathBuf> {
    let profile = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
        .context("missing profile")?;
    let home = PathBuf::from(profile);
    ensure!(
        home.is_absolute() && packs::plain(&home)?.is_dir(),
        "invalid profile"
    );
    Ok(home)
}

fn server_entry(include_pi_exposure: bool) -> Result<Value> {
    let exe = std::env::current_exe()?;
    let cwd = exe.parent().context("missing program directory")?;
    let mut entry = json!({
        "command": exe,
        "args": ["mcp"],
        "cwd": cwd
    });
    if include_pi_exposure {
        entry["exposure"] = json!(PI_EXPOSURE);
    }
    Ok(entry)
}

pub fn mcp_config(format: Option<&str>) -> Result<Value> {
    let exe = std::env::current_exe()?;
    let standard = json!({
        "mcpServers": {
            "savemyliver": server_entry(false)?
        }
    });
    let pi = json!({
        "mcpServers": {
            "savemyliver": server_entry(true)?
        }
    });
    let codex_toml = format!(
        "[mcp_servers.savemyliver]\ncommand = {:?}\nargs = [\"mcp\"]\n",
        exe.display().to_string()
    );
    let claude_cli = format!("claude mcp add savemyliver -- \"{}\" mcp", exe.display());
    match format.unwrap_or("standard") {
        "standard" | "cursor" | "antigravity" => Ok(standard),
        "pi" => Ok(pi),
        "codex" => Ok(json!({
            "format": "codex",
            "toml": codex_toml,
            "mcpServers": standard["mcpServers"]
        })),
        "claude" => Ok(json!({
            "format": "claude",
            "cli": claude_cli,
            "project_mcp_json": standard
        })),
        "all" => Ok(json!({
            "command": exe,
            "args": ["mcp"],
            "standard": standard,
            "pi": pi,
            "claude_cli": claude_cli,
            "codex_toml": codex_toml
        })),
        other => bail!(
            "unsupported format `{other}`; use standard, pi, claude, codex, cursor, antigravity, or all"
        ),
    }
}

#[cfg(any(windows, test))]
pub fn setup(project: &Path) -> Result<Value> {
    setup_with_host(project, None)
}

pub fn setup_with_host(project: &Path, host: Option<&str>) -> Result<Value> {
    ensure!(packs::plain(project)?.is_dir(), "choose a project folder");
    match host.unwrap_or("auto") {
        "pi" => {
            let dir = project.join(".pi");
            if !dir.try_exists()? {
                fs::create_dir(&dir)?;
            }
            ensure!(packs::plain(&dir)?.is_dir(), "linked config refused");
            register_file(&dir.join("mcp.json"), true)
        }
        "standard" => register_file(&project.join(".mcp.json"), false),
        "auto" => {
            let mut results = vec![register_file(&project.join(".mcp.json"), false)?];
            let pi_dir = project.join(".pi");
            if pi_dir.try_exists()? && packs::plain(&pi_dir)?.is_dir() {
                results.push(register_file(&pi_dir.join("mcp.json"), true)?);
            }
            Ok(json!({
                "path": results[0]["path"],
                "changed": results.iter().any(|r| r["changed"] == true),
                "registered": results
            }))
        }
        other => bail!("unsupported setup host `{other}`; use auto, standard, or pi"),
    }
}

pub fn install_target(target: Option<&str>) -> Result<Value> {
    let home = user_home()?;
    match target.unwrap_or("auto") {
        "auto" => {
            let mut registered = vec![];
            let pi_dir = home.join(".pi").join("agent");
            if pi_dir.try_exists()? && packs::plain(&pi_dir)?.is_dir() {
                registered.push(register_file(&pi_dir.join("mcp.json"), true)?);
            }
            let cursor_dir = home.join(".cursor");
            if cursor_dir.try_exists()? && packs::plain(&cursor_dir)?.is_dir() {
                registered.push(register_file(&cursor_dir.join("mcp.json"), false)?);
            }
            let claude_cfg = home.join(".claude.json");
            if claude_cfg.try_exists()? && packs::plain(&claude_cfg)?.is_file() {
                registered.push(register_file(&claude_cfg, false)?);
            }
            let agy_cfg = home
                .join(".gemini")
                .join("antigravity")
                .join("mcp_config.json");
            if agy_cfg.try_exists()? && packs::plain(&agy_cfg)?.is_file() {
                registered.push(register_file(&agy_cfg, false)?);
            }
            Ok(json!({
                "mode": "auto",
                "registered": registered,
                "changed": registered.iter().any(|r| r["changed"] == true),
                "standard_config": mcp_config(Some("standard"))?,
                "note": "Any MCP-compatible AI Agent can run `savemyliver mcp` over stdio directly; use `savemyliver mcp-config all` for host snippets or `savemyliver install <target|path.json>` to register a specific host."
            }))
        }
        "pi" => {
            let mut dir = home;
            for part in [".pi", "agent"] {
                dir.push(part);
                if !dir.try_exists()? {
                    fs::create_dir(&dir)?;
                }
                ensure!(packs::plain(&dir)?.is_dir(), "linked config refused");
            }
            register_file(&dir.join("mcp.json"), true)
        }
        "cursor" => {
            let dir = home.join(".cursor");
            if !dir.try_exists()? {
                fs::create_dir(&dir)?;
            }
            ensure!(packs::plain(&dir)?.is_dir(), "linked config refused");
            register_file(&dir.join("mcp.json"), false)
        }
        "antigravity" => {
            let mut dir = home;
            for part in [".gemini", "antigravity"] {
                dir.push(part);
                if !dir.try_exists()? {
                    fs::create_dir(&dir)?;
                }
                ensure!(packs::plain(&dir)?.is_dir(), "linked config refused");
            }
            register_file(&dir.join("mcp_config.json"), false)
        }
        "claude" => register_file(&home.join(".claude.json"), false),
        custom => {
            let path = Path::new(custom);
            ensure!(
                path.extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("json")),
                "target must be auto, pi, cursor, claude, antigravity, or a .json config file path"
            );
            if let Some(parent) = path.parent()
                && !parent.as_os_str().is_empty()
            {
                if !parent.try_exists()? {
                    fs::create_dir_all(parent)?;
                }
                ensure!(packs::plain(parent)?.is_dir(), "linked config refused");
            }
            register_file(path, false)
        }
    }
}

fn register_file(path: &Path, include_pi_exposure: bool) -> Result<Value> {
    let old = if path.try_exists()? {
        let m = packs::plain(path)?;
        ensure!(
            m.is_file() && m.len() < 1_048_576,
            "invalid MCP configuration"
        );
        Some(fs::read(path)?)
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
    let mut config = table
        .get("savemyliver")
        .cloned()
        .unwrap_or_else(|| json!({}));
    ensure!(
        config.is_object()
            && config.get("url").is_none()
            && config.get("type").is_none_or(|v| v == "stdio"),
        "conflicting MCP service"
    );
    config["command"] = json!(exe);
    config["args"] = json!(["mcp"]);
    config["cwd"] = json!(exe.parent().context("missing program directory")?);
    // Only migrate SML's legacy default. Never unhide a user's tools.
    if include_pi_exposure && config.get("exposure").is_none_or(|value| value == "eager") {
        config["exposure"] = json!(PI_EXPOSURE);
    }
    if table.get("savemyliver") == Some(&config) {
        return Ok(json!({"path":path,"changed":false}));
    }
    table.insert("savemyliver".into(), config);
    let mut backup = None;
    if let Some(bytes) = old {
        let dir = path.parent().context("missing config directory")?;
        let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("mcp");
        let p = dir.join(format!("{stem}-{}.bak", uuid::Uuid::new_v4()));
        plugins::atomic(&p, &bytes)?;
        backup = Some(p);
        ensure!(fs::read(path)? == bytes, "configuration changed");
    }
    plugins::atomic(path, &serde_json::to_vec_pretty(&cfg)?)?;
    Ok(json!({"path":path,"changed":true,"backup":backup,"restart_host":true}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn standard_mcp_config_and_custom_file_merge() -> Result<()> {
        let std_cfg = mcp_config(Some("standard"))?;
        assert_eq!(std_cfg["mcpServers"]["savemyliver"]["args"], json!(["mcp"]));
        assert!(
            std_cfg["mcpServers"]["savemyliver"]
                .get("exposure")
                .is_none()
        );

        let pi_cfg = mcp_config(Some("pi"))?;
        assert_eq!(pi_cfg["mcpServers"]["savemyliver"]["exposure"], "direct");
        for host in ["cursor", "antigravity"] {
            assert_eq!(mcp_config(Some(host))?, std_cfg);
        }
        assert_eq!(mcp_config(Some("claude"))?["project_mcp_json"], std_cfg);
        assert_eq!(
            mcp_config(Some("codex"))?["mcpServers"],
            std_cfg["mcpServers"]
        );

        let dir = tempfile::tempdir()?;
        let cfg_path = dir.path().join("custom-mcp.json");
        fs::write(&cfg_path, r#"{"mcpServers":{"other":{"command":"x"}}}"#)?;
        let out = register_file(&cfg_path, false)?;
        assert_eq!(out["changed"], true);
        let merged: Value = serde_json::from_slice(&fs::read(&cfg_path)?)?;
        assert_eq!(merged["mcpServers"]["other"]["command"], "x");
        assert_eq!(merged["mcpServers"]["savemyliver"]["args"], json!(["mcp"]));
        Ok(())
    }

    #[test]
    fn pi_migrates_only_legacy_exposure_and_keeps_registration_idempotent() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("mcp.json");
        for exposure in ["eager", "direct", "hidden", "deferred", "codemode"] {
            let original = json!({"mcpServers": {
                "savemyliver": {"exposure": exposure, "timeout": 3700, "toolExposure": {"game_input": "hidden"}},
                "other": {"command": "untouched"}
            }});
            let bytes = serde_json::to_vec(&original)?;
            fs::write(&path, &bytes)?;
            let result = register_file(&path, true)?;
            assert_eq!(fs::read(result["backup"].as_str().unwrap())?, bytes);
            let saved: Value = serde_json::from_slice(&fs::read(&path)?)?;
            let entry = &saved["mcpServers"]["savemyliver"];
            assert_eq!(
                entry["exposure"],
                if exposure == "eager" {
                    "direct"
                } else {
                    exposure
                }
            );
            assert_eq!(entry["timeout"], 3700);
            assert_eq!(entry["toolExposure"]["game_input"], "hidden");
            assert_eq!(
                saved["mcpServers"]["other"],
                original["mcpServers"]["other"]
            );
            assert_eq!(register_file(&path, true)?["changed"], false);
        }
        let new_path = dir.path().join("new.json");
        register_file(&new_path, true)?;
        let saved: Value = serde_json::from_slice(&fs::read(new_path)?)?;
        assert_eq!(saved, mcp_config(Some("pi"))?);
        Ok(())
    }

    #[test]
    fn setup_writes_standard_project_mcp_json() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let out = setup(dir.path())?;
        assert_eq!(out["changed"], true);
        assert!(dir.path().join(".mcp.json").is_file());
        assert!(!dir.path().join(".pi/mcp.json").exists());
        Ok(())
    }
}
