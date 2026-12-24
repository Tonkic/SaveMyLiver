//! Local alias registration. Resolving an alias never connects or probes a window.
use crate::{frames::Transport, local_paths, queue};
use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use serde_json::{Map, Value};
use std::{fs, path::Path};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct StoredTarget {
    pub channel_id: String,
    pub process_exe: Option<String>,
    pub adapter_luid: Option<String>,
    pub size: Option<[u32; 2]>,
    #[serde(default)]
    pub transport: Transport,
    port: Option<u16>,
    #[serde(default)]
    pub approved: std::collections::HashMap<String, String>,
}

pub(crate) fn validate_exe_name(exe: &str) -> Result<()> {
    ensure!(
        exe.to_ascii_lowercase().ends_with(".exe") && !exe.contains(['/', ':', '\\']),
        "process_exe must be a plain .exe filename"
    );
    Ok(())
}

pub(crate) fn load_targets(root: &Path) -> Result<Map<String, Value>> {
    let path = root.join("local/targets.json");
    if !path.try_exists()? {
        return Ok(Map::new());
    }
    let meta = local_paths::plain(&path)?;
    ensure!(
        meta.is_file() && meta.len() < 1_048_576,
        "invalid targets file"
    );
    serde_json::from_slice(&fs::read(&path)?).with_context(|| format!("invalid {}", path.display()))
}

pub(crate) fn registered(root: &Path, port: u16, alias: &str) -> Result<Option<StoredTarget>> {
    let Some(entry) = load_targets(root)?.remove(alias) else {
        return Ok(None);
    };
    let stored: StoredTarget = serde_json::from_value(entry)?;
    ensure!(
        queue::token(alias)
            && stored.port.unwrap_or(port) == port
            && queue::token(&stored.channel_id),
        "invalid target"
    );
    if let Some(exe) = &stored.process_exe {
        validate_exe_name(exe)?;
    }
    if let Some(luid) = &stored.adapter_luid {
        ensure!(
            luid.parse::<i64>().is_ok_and(|v| v != 0),
            "invalid adapter_luid"
        );
    }
    if let Some(size) = stored.size {
        ensure!(
            size.iter().all(|n| (8..=8192).contains(n)),
            "invalid target size"
        );
    }
    Ok(Some(stored))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_targets_file_surfaces_invalid_json() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        assert!(registered(root, 1234, "demo")?.is_none());
        fs::create_dir_all(root.join("local"))?;
        let file = root.join("local/targets.json");
        for bad in [
            "{",
            "[]",
            r#"{"demo":null}"#,
            r#"{"demo":{"channel_id":"x","size":[1,2]}}"#,
        ] {
            fs::write(&file, bad)?;
            assert!(registered(root, 1234, "demo").is_err());
        }
        fs::write(
            &file,
            r#"{"demo":{"channel_id":"one","port":1234,"process_exe":"demo.exe"}}"#,
        )?;
        assert!(registered(root, 1235, "demo").is_err());
        assert_eq!(registered(root, 1234, "demo")?.unwrap().channel_id, "one");
        Ok(())
    }
}
