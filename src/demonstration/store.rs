//! Read only content-addressed inbox files; persist only validated, normalized records.
use super::{Record, parse};
use crate::local_paths::{plain, validate_home};
use anyhow::{Result, ensure};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Read, Write},
    path::Path,
};

pub(super) const LIMIT: usize = 256 * 1024;

fn read(dir: &Path, id: &str) -> Result<Vec<u8>> {
    ensure!(plain(dir)?.is_dir(), "invalid demonstration directory");
    validate_home(dir)?;
    let path = dir.join(format!("{id}.json"));
    let meta = plain(&path)?;
    ensure!(
        meta.is_file() && meta.len() <= LIMIT as u64,
        "invalid demonstration file"
    );
    let mut bytes = Vec::new();
    fs::File::open(path)?
        .take(LIMIT as u64 + 1)
        .read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() <= LIMIT && format!("{:x}", Sha256::digest(&bytes)) == id,
        "demonstration file changed"
    );
    Ok(bytes)
}

pub(super) fn load(home: &Path, id: &str, import: bool) -> Result<(Record, String)> {
    let root = home.join("demonstrations");
    ensure!(plain(&root)?.is_dir(), "invalid demonstration root");
    let records = root.join("records");
    if !import {
        return Ok((parse(&read(&records, id)?)?, id.to_owned()));
    }
    let record = parse(&read(&root.join("inbox"), id)?)?;
    let bytes = serde_json::to_vec(&record)?;
    ensure!(bytes.len() <= LIMIT, "normalized demonstration too large");
    let normalized = format!("{:x}", Sha256::digest(&bytes));
    validate_home(&records)?;
    fs::create_dir_all(&records)?;
    ensure!(plain(&records)?.is_dir(), "invalid record directory");
    let dest = records.join(format!("{normalized}.json"));
    if !dest.try_exists()? {
        let mut tmp = tempfile::NamedTempFile::new_in(&records)?;
        tmp.write_all(&bytes)?;
        tmp.as_file().sync_all()?;
        if let Err(e) = tmp.persist_noclobber(&dest) {
            ensure!(
                e.error.kind() == std::io::ErrorKind::AlreadyExists,
                "cannot save demonstration"
            );
        }
    }
    ensure!(
        read(&records, &normalized)? == bytes,
        "conflicting demonstration"
    );
    Ok((record, normalized))
}
