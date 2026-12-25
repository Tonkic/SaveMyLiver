//! Bounded local JSON Lines. No write locks held across tool execution.
use crate::local_paths::plain;
use anyhow::{Result, ensure};
use serde_json::Value;
use std::{
    fs::{self, File},
    io::{BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

const DAYS: u64 = 14;
const LIMIT: u64 = 2 * 1024 * 1024;
const LINE: usize = 16 * 1024;

fn today() -> Result<u64> {
    Ok(SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs() / 86400)
}

fn directory(root: &Path, create: bool) -> Result<PathBuf> {
    let mut dir = root.to_owned();
    for part in ["runs", "journal"] {
        dir.push(part);
        if create {
            fs::create_dir_all(&dir)?;
        }
        if dir.try_exists()? {
            ensure!(plain(&dir)?.is_dir(), "invalid journal folder");
        }
    }
    Ok(dir)
}

fn check(path: &Path) -> Result<bool> {
    if !path.try_exists()? {
        ensure!(fs::symlink_metadata(path).is_err(), "dangling link");
        return Ok(false);
    }
    ensure!(plain(path)?.is_file(), "invalid journal file");
    Ok(true)
}

fn expire(dir: &Path, day: u64) -> Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        let Some(date) = name
            .strip_suffix(".old.jsonl")
            .or_else(|| name.strip_suffix(".jsonl"))
        else {
            continue;
        };
        if let Ok(n) = date.parse::<u64>()
            && n.to_string() == date
            && day.saturating_sub(n) >= DAYS
            && check(&entry.path())?
        {
            fs::remove_file(entry.path())?;
        }
    }
    Ok(())
}

pub(super) fn append(root: &Path, row: &Value) -> Result<()> {
    let mut bytes = serde_json::to_vec(row)?;
    ensure!(bytes.len() < LINE, "oversized record");
    bytes.push(b'\n');
    let dir = directory(root, true)?;
    let lock_path = dir.join("write.lock");
    check(&lock_path)?;
    let lock = File::options()
        .write(true)
        .create(true)
        .truncate(false)
        .open(lock_path)?;
    lock.try_lock()?;
    let day = today()?;
    let path = dir.join(format!("{day}.jsonl"));
    if !check(&path)? {
        expire(&dir, day)?;
    } else if plain(&path)?.len() + bytes.len() as u64 > LIMIT {
        let old = dir.join(format!("{day}.old.jsonl"));
        if check(&old)? {
            fs::remove_file(&old)?;
        }
        fs::rename(&path, old)?;
    }
    File::options()
        .append(true)
        .create(true)
        .open(path)?
        .write_all(&bytes)?;
    Ok(())
}

pub(super) fn visit(root: &Path, mut visit: impl FnMut(Value)) -> Result<()> {
    let dir = directory(root, false)?;
    let end = today()?;
    for day in end.saturating_sub(DAYS - 1)..=end {
        for suffix in ["old.jsonl", "jsonl"] {
            let path = dir.join(format!("{day}.{suffix}"));
            if !check(&path)? {
                continue;
            }
            let file = File::open(path)?.take(LIMIT);
            for line in BufReader::new(file).split(b'\n') {
                let line = line?;
                if line.len() < LINE
                    && let Ok(row) = serde_json::from_slice::<Value>(&line)
                    && row["schema"] == 1
                {
                    visit(row);
                }
            }
        }
    }
    Ok(())
}

#[test]
fn rotates_and_expires_only_owned_segments() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let dir = directory(tmp.path(), true)?;
    let day = today()?;
    fs::write(dir.join("0.jsonl"), b"old")?;
    fs::write(dir.join("other.jsonl"), b"keep")?;
    let record = serde_json::json!({"schema":1});
    append(tmp.path(), &record)?;
    assert!(!dir.join("0.jsonl").exists());
    assert!(dir.join("other.jsonl").exists());
    let current = dir.join(format!("{day}.jsonl"));
    File::options().write(true).open(current)?.set_len(LIMIT)?;
    append(tmp.path(), &record)?;
    assert!(dir.join(format!("{day}.old.jsonl")).exists());
    let mut count = 0;
    visit(tmp.path(), |_| count += 1)?;
    assert_eq!(count, 2);
    Ok(())
}
