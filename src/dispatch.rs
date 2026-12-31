//! Local single-writer coordination. Holding a lock alone never grants control.
use anyhow::{Result, ensure};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    path::{Path, PathBuf},
};

fn channel_lock_key(channel_id: &str) -> String {
    if !channel_id.is_empty()
        && channel_id.len() <= 64
        && channel_id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        channel_id.to_owned()
    } else {
        let hex = format!("{:x}", Sha256::digest(channel_id.as_bytes()));
        format!("ch_{}", &hex[..16])
    }
}

pub(crate) fn patrol_path(root: &Path, ch: &str) -> PathBuf {
    root.join("runs/patrol")
        .join(format!("{:x}.json", Sha256::digest(ch.as_bytes())))
}

pub(crate) fn input_pending_path(root: &Path, channel_id: Option<&str>) -> PathBuf {
    let dir = root.join("runs/rust-daily");
    match channel_id.filter(|s| !s.is_empty()) {
        Some(ch) => dir.join(format!("input.{}.pending", channel_lock_key(ch))),
        None => dir.join("input.pending"),
    }
}

// Only store caller-selected metadata, never a command payload. Publish after
// syncing so a crash cannot leave an empty marker that looks like legacy input.
pub(crate) fn record_pending(path: &Path, mut record: serde_json::Value) -> Result<()> {
    record["created_at"] = serde_json::json!(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_secs()
    );
    if record["format"] == 2 {
        record["operation_id"] = serde_json::json!(uuid::Uuid::new_v4().simple().to_string());
    }
    let mut file = tempfile::NamedTempFile::new_in(
        path.parent()
            .ok_or_else(|| anyhow::anyhow!("missing marker directory"))?,
    )?;
    serde_json::to_writer(&mut file, &record)?;
    file.as_file().sync_all()?;
    file.persist_noclobber(path)?;
    Ok(())
}

pub(crate) fn list_input_pending_paths(root: &Path) -> Result<Vec<PathBuf>> {
    let dir = root.join("runs/rust-daily");
    let mut paths = Vec::new();
    if dir.try_exists()? {
        for entry in fs::read_dir(&dir)? {
            let entry = entry?;
            let name = entry.file_name();
            if let Some(s) = name.to_str()
                && s.starts_with("input.")
                && s.ends_with(".pending")
            {
                paths.push(entry.path());
            }
        }
    }
    paths.sort();
    Ok(paths)
}

pub(crate) fn has_any_input_pending(root: &Path) -> Result<bool> {
    Ok(!list_input_pending_paths(root)?.is_empty())
}

pub(crate) fn dispatch_lock_for(root: &Path, channel_id: Option<&str>) -> Result<File> {
    let dir = root.join("runs/rust-daily");
    fs::create_dir_all(&dir)?;
    let filename = match channel_id.filter(|s| !s.is_empty()) {
        Some(ch) => format!("dispatch.{}.lock", channel_lock_key(ch)),
        None => "dispatch.lock".to_owned(),
    };
    let lock = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(dir.join(filename))?;
    lock.try_lock()?;
    Ok(lock)
}

pub(crate) const UPDATE_PENDING: &str = "runs/rust-daily/update-pending.json";

pub(crate) fn require_update_settled(root: &Path) -> Result<()> {
    ensure!(
        !root.join(UPDATE_PENDING).try_exists()?,
        "pending daily update; use daily_update status"
    );
    Ok(())
}

pub(crate) fn require_daily_settled(root: &Path) -> Result<()> {
    ensure!(
        !root.join("runs/rust-daily/pending.json").try_exists()?
            && !root.join("runs/daily/pending-scope.json").try_exists()?,
        "unresolved operation"
    );
    Ok(())
}

pub(crate) fn dispatch_guard_for(root: &Path, channel_id: Option<&str>) -> Result<(File, PathBuf)> {
    let lock = dispatch_lock_for(root, channel_id)?;
    let guard = input_pending_path(root, channel_id);
    ensure!(
        !input_pending_path(root, None).try_exists()? && !guard.try_exists()?,
        "unresolved operation"
    );
    require_daily_settled(root)?;
    Ok((lock, guard))
}

pub(crate) fn direct_guard(
    root: &Path,
    channel_id: &str,
    force: bool,
    check: impl FnOnce() -> Result<()>,
) -> Result<(File, PathBuf)> {
    let lock = dispatch_lock_for(root, Some(channel_id))?;
    check()?;
    ensure!(!root.join("STOP").try_exists()?, "stopped");
    require_daily_settled(root)?;
    require_update_settled(root)?;
    let scoped = input_pending_path(root, Some(channel_id));
    ensure!(
        !scoped.try_exists()? && !input_pending_path(root, None).try_exists()?,
        "input.pending exists; use admin_state input_status, not force (requested={force})"
    );
    Ok((lock, scoped))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn publish_never_clobbers_an_existing_outcome() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("input.a.pending");
        let record = serde_json::json!({"kind":"lease","format":2,"channel_id":"a"});
        record_pending(&path, record.clone())?;
        let bytes = fs::read(&path)?;
        let saved: serde_json::Value = serde_json::from_slice(&bytes)?;
        assert_eq!(saved["kind"], "lease");
        assert!(saved["created_at"].is_u64() && saved["operation_id"].is_string());
        assert!(record_pending(&path, record).is_err());
        assert_eq!(fs::read(&path)?, bytes);
        Ok(())
    }

    #[test]
    fn dispatch_requires_idle_and_no_pending() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let (lock, pending) = dispatch_guard_for(root, None).unwrap();
        assert!(dispatch_guard_for(root, None).is_err());
        drop(lock);
        fs::write(&pending, []).unwrap();
        assert!(dispatch_guard_for(root, None).is_err());
        fs::remove_file(pending).unwrap();
        assert!(dispatch_guard_for(root, None).is_ok());
    }

    #[test]
    fn dispatch_lock_is_isolated_per_channel() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let (lock_a, pending_a) = dispatch_guard_for(root, Some("ch_a"))?;
        assert!(dispatch_guard_for(root, Some("ch_a")).is_err());
        let (lock_b, pending_b) = dispatch_guard_for(root, Some("ch_b"))?;
        assert_ne!(pending_a, pending_b);
        drop((lock_a, lock_b));
        fs::write(&pending_a, [])?;
        assert!(dispatch_guard_for(root, Some("ch_a")).is_err());
        assert!(dispatch_guard_for(root, Some("ch_b")).is_ok());
        assert!(has_any_input_pending(root)?);
        fs::remove_file(&pending_a)?;
        assert!(!has_any_input_pending(root)?);
        fs::write(input_pending_path(root, None), [])?;
        assert!(dispatch_guard_for(root, Some("ch_b")).is_err());
        assert!(dispatch_lock_for(root, None).is_ok());
        Ok(())
    }

    #[test]
    fn direct_check_holds_lock_and_preserves_markers_on_failure() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let ch = "one";
        let (lock, path) = dispatch_guard_for(root, Some(ch))?;
        assert!(direct_guard(root, ch, true, || panic!("lock busy")).is_err());
        drop(lock);
        fs::write(&path, [])?;
        assert!(direct_guard(root, ch, false, || Ok(())).is_err());
        assert!(
            direct_guard(root, ch, true, || {
                assert!(dispatch_lock_for(root, Some(ch)).is_err());
                anyhow::bail!("no control")
            })
            .is_err()
        );
        for marker in [
            "STOP",
            "runs/rust-daily/pending.json",
            UPDATE_PENDING,
            "runs/daily/pending-scope.json",
        ] {
            let file = root.join(marker);
            fs::create_dir_all(file.parent().unwrap())?;
            fs::write(&file, [])?;
            assert!(direct_guard(root, ch, true, || Ok(())).is_err());
            fs::remove_file(file)?;
            assert!(path.try_exists()?);
        }
        let other = input_pending_path(root, Some("two"));
        fs::write(&other, [])?;
        assert!(direct_guard(root, ch, true, || Ok(())).is_err());
        assert!(path.try_exists()? && other.try_exists()?);
        Ok(())
    }
}
