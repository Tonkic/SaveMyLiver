//! Read existing local settings on demand. Neither file selects a live target,
//! authorizes a task, or causes a connection. Never rewrite one from the other.
use crate::local_paths;
use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use std::{
    fs::{File, Metadata},
    io::{self, Read},
    num::NonZeroU16,
    path::Path,
};

// `try_exists` follows links and would treat a dangling link as a missing file.
fn optional_plain(path: &Path) -> Result<Option<Metadata>> {
    match local_paths::plain(path) {
        Ok(meta) => Ok(Some(meta)),
        Err(e)
            if e.downcast_ref::<io::Error>()
                .is_some_and(|err| err.kind() == io::ErrorKind::NotFound) =>
        {
            Ok(None)
        }
        Err(e) => Err(e),
    }
}

fn read_local(root: &Path, name: &str, max: u64) -> Result<Option<Vec<u8>>> {
    let local = root.join("local");
    for dir in [root, local.as_path()] {
        let Some(meta) = optional_plain(dir)? else {
            return Ok(None);
        };
        ensure!(meta.is_dir(), "本机设置目录无效");
    }
    let path = local.join(name);
    let Some(meta) = optional_plain(&path)? else {
        return Ok(None);
    };
    ensure!(
        meta.is_file() && (1..=max).contains(&meta.len()),
        "{name} 文件无效"
    );
    let mut bytes = Vec::new();
    File::open(path)?.take(max + 1).read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 == meta.len(),
        "读取期间 {name} 大小发生变化"
    );
    Ok(Some(bytes))
}

/// Windows home page only. Explicit legacy channels always remain Yomori.
#[cfg(any(windows, test))]
pub(crate) fn home_backend(root: &Path) -> Result<crate::backend::BackendKind> {
    use crate::backend::BackendKind;
    let Some(bytes) = read_local(root, "desktop_session.json", 63)? else {
        return Ok(BackendKind::Native);
    };
    match serde_json::from_slice::<String>(&bytes).as_deref() {
        Ok("native") => Ok(BackendKind::Native),
        Ok("yomori") => Ok(BackendKind::Yomori),
        _ => anyhow::bail!("desktop_session.json 仅支持 native 或 yomori"),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Backends {
    format: u8,
    automas_port: NonZeroU16,
}

/// Only for explicit AUTO-MAS queries. Absence disables the bridge; never
/// substitute a request port, a Yomori port or another provider on error.
pub(crate) fn automas_port(root: &Path) -> Result<Option<u16>> {
    let Some(bytes) = read_local(root, "backends.json", 4096)? else {
        return Ok(None);
    };
    // Serde also accepts positional arrays for structs. Require an object and
    // deserialize directly so duplicate keys cannot collapse into a map.
    ensure!(
        bytes.trim_ascii_start().starts_with(b"{"),
        "backends.json 必须是对象"
    );
    let config: Backends = serde_json::from_slice(&bytes)
        .ok()
        .context("backends.json 仅支持 format: 1 和整数 automas_port（1–65535）")?;
    ensure!(config.format == 1, "不支持的 backends.json 格式版本");
    Ok(Some(config.automas_port.get()))
}

#[cfg(test)]
mod tests;
