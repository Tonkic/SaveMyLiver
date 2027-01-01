//! Read only the desktop home preference. It never selects a live target.
#![cfg(any(windows, test))]

use crate::local_paths;
use anyhow::{Result, ensure};
use std::{
    fs::{File, Metadata},
    io::{self, Read},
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
pub(crate) fn home_backend(root: &Path) -> Result<crate::backend::BackendKind> {
    use crate::backend::BackendKind;
    let Some(bytes) = read_local(root, "desktop_session.json", 63)? else {
        return Ok(BackendKind::Native);
    };
    match serde_json::from_slice::<String>(&bytes).as_deref() {
        Ok("native") => Ok(BackendKind::Native),
        Ok("yomori") => Ok(BackendKind::Yomori),
        Ok("multi") => Ok(BackendKind::Multi),
        _ => anyhow::bail!("无法识别已保存的分身方式"),
    }
}

#[cfg(test)]
mod tests;
