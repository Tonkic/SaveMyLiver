//! Machine settings are independent of activity packs, proposals and transport.
use super::{atomic, home, plain};
use anyhow::{Result, ensure};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
};

pub(crate) fn folder() -> Result<PathBuf> {
    folder_in(&home()?)
}
fn folder_in(root: &Path) -> Result<PathBuf> {
    let d = root.join("local");
    fs::create_dir_all(&d)?;
    ensure!(plain(&d)?.is_dir(), "invalid settings folder");
    Ok(d)
}
pub(crate) fn enabled() -> Result<bool> {
    enabled_in(&home()?)
}
pub(crate) fn agent_only_in(root: &Path) -> Result<bool> {
    Ok(is_full_access_in(root)? && enabled_in(root)?)
}
fn enabled_in(root: &Path) -> Result<bool> {
    let p = folder_in(root)?.join("compatibility.json");
    if !p.try_exists()? {
        return Ok(true);
    }
    let m = plain(&p)?;
    ensure!(m.is_file() && m.len() < 64, "invalid setting");
    Ok(serde_json::from_slice(&fs::read(p)?)?)
}
pub(crate) fn configure(on: bool) -> Result<Value> {
    atomic(
        &folder()?.join("compatibility.json"),
        &serde_json::to_vec(&on)?,
    )?;
    Ok(json!({"compatibility":on}))
}
pub(crate) fn access_mode() -> Result<&'static str> {
    access_mode_in(&home()?)
}
pub(crate) fn access_mode_in(root: &Path) -> Result<&'static str> {
    let dir = root.join("local");
    if !dir.try_exists()? {
        return Ok("standard");
    }
    ensure!(plain(&dir)?.is_dir(), "invalid settings folder");
    let p = dir.join("access_mode.json");
    if p.try_exists()? {
        let m = plain(&p)?;
        ensure!(m.is_file() && m.len() < 64, "invalid access mode setting");
        let mode: String = serde_json::from_slice(&fs::read(p)?)?;
        ensure!(
            matches!(mode.as_str(), "standard" | "full"),
            "invalid access mode"
        );
        return Ok(if mode == "full" { "full" } else { "standard" });
    }
    Ok(if full_access_enabled_in(&dir)? {
        "full"
    } else {
        "standard"
    })
}
pub(crate) fn is_full_access() -> Result<bool> {
    Ok(access_mode()? == "full")
}
pub(crate) fn is_full_access_in(root: &Path) -> Result<bool> {
    Ok(access_mode_in(root)? == "full")
}
pub(crate) fn require_full_access() -> Result<()> {
    ensure!(
        is_full_access()?,
        "full access mode required; enable it in Settings or run `savemyliver access-mode full`"
    );
    Ok(())
}
pub(crate) fn configure_access_mode(mode: &str) -> Result<Value> {
    configure_access_mode_in(&home()?, mode)
}
pub(crate) fn configure_access_mode_in(root: &Path, mode: &str) -> Result<Value> {
    ensure!(
        matches!(mode, "standard" | "full"),
        "access mode must be standard or full"
    );
    atomic(
        &folder_in(root)?.join("access_mode.json"),
        &serde_json::to_vec(mode)?,
    )?;
    Ok(json!({"access_mode":mode,"full_access":mode == "full"}))
}
fn full_access_enabled_in(dir: &Path) -> Result<bool> {
    let p = dir.join("full_access.json");
    if !p.try_exists()? {
        return Ok(false);
    }
    let m = plain(&p)?;
    ensure!(m.is_file() && m.len() < 64, "invalid full access setting");
    Ok(serde_json::from_slice(&fs::read(p)?)?)
}

#[test]
fn explicit_mode_overrides_legacy_and_invalid_values_fail_closed() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    assert!(!is_full_access_in(root)?);
    let local = folder_in(root)?;
    fs::write(local.join("full_access.json"), b"true")?;
    assert!(agent_only_in(root)?);
    configure_access_mode_in(root, "standard")?;
    assert!(!agent_only_in(root)?);
    fs::write(local.join("access_mode.json"), b"\"other\"")?;
    assert!(is_full_access_in(root).is_err());
    Ok(())
}
