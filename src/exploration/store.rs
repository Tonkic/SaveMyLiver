//! Per-task single writer. A segment becomes visible only after the manifest commit.
use super::*;
use crate::local_paths::{plain, validate_home};
use std::{io::Write, sync::mpsc};

pub fn root() -> Result<PathBuf> {
    let p = crate::local_paths::home()?.join("explorations");
    validate_home(&p)?;
    fs::create_dir_all(&p)?;
    ensure!(plain(&p)?.is_dir(), "invalid exploration root");
    Ok(p)
}
pub fn directory(base: &Path, id: &str) -> Result<PathBuf> {
    ensure!(
        uuid::Uuid::parse_str(id)?.to_string() == id,
        "invalid exploration ID"
    );
    let dir = base.join(id);
    ensure!(plain(&dir)?.is_dir(), "invalid exploration folder");
    Ok(dir)
}
pub fn lock(dir: &Path, key: &str) -> Result<File> {
    // The parent lock protects only opening a writer or detaching a task. It is
    // never held across a round or an input/observation request.
    let _namespace = if key == "writer"
        && dir
            .file_name()
            .and_then(|s| s.to_str())
            .is_some_and(|id| uuid::Uuid::parse_str(id).is_ok())
    {
        Some(lock_file(
            dir.parent().context("missing exploration root")?,
            "namespace",
        )?)
    } else {
        None
    };
    lock_file(dir, key)
}
fn lock_file(dir: &Path, key: &str) -> Result<File> {
    let p = dir.join(format!("{key}.lock"));
    if fs::symlink_metadata(&p).is_ok() {
        ensure!(plain(&p)?.is_file(), "invalid lock");
    }
    let f = File::options()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(p)?;
    f.try_lock().context("exploration busy")?;
    Ok(f)
}
pub fn load(dir: &Path) -> Result<Value> {
    let p = dir.join("task.json");
    let m = plain(&p)?;
    ensure!(
        m.is_file() && m.len() <= 4 << 20,
        "invalid exploration index"
    );
    let task: Value = serde_json::from_slice(&fs::read(p)?)?;
    ensure!(
        task["schema"] == 1
            && task["exploration_id"].as_str() == dir.file_name().and_then(|s| s.to_str())
            && task["rounds"].is_array(),
        "invalid exploration manifest"
    );
    Ok(task)
}
pub fn used(dir: &Path) -> Result<u64> {
    let mut n = 0u64;
    for e in fs::read_dir(dir)? {
        let p = e?.path();
        let m = plain(&p)?;
        ensure!(m.is_file(), "unexpected entry");
        n = n.saturating_add(m.len());
    }
    Ok(n)
}
pub fn save(dir: &Path, task: &Value) -> Result<()> {
    let b = serde_json::to_vec(task)?;
    ensure!(b.len() <= 4 << 20, "exploration index full");
    let p = dir.join("task.json");
    let old = if p.try_exists()? { plain(&p)?.len() } else { 0 };
    ensure!(
        used(dir)?.saturating_sub(old) + b.len() as u64 <= capacity(task)?,
        "exploration quota exceeded"
    );
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    tmp.write_all(&b)?;
    tmp.as_file().sync_all()?;
    tmp.persist(p)?;
    Ok(())
}
pub fn capacity(task: &Value) -> Result<u64> {
    Ok(number(task, "capacity_mib", 64, 1, 128)? << 20)
}
pub fn read(dir: &Path, pin: &Value) -> Result<Vec<u8>> {
    ensure!(crate::queue::digest(pin), "invalid segment digest");
    let p = dir.join(pin.as_str().unwrap());
    let m = plain(&p)?;
    ensure!(m.is_file() && m.len() <= 9 << 20, "invalid segment");
    let b = fs::read(p)?;
    ensure!(pin == &ev::hash(&b), "changed segment");
    Ok(b)
}
pub fn persist(dir: &Path, tmp: tempfile::NamedTempFile) -> Result<String> {
    tmp.as_file().sync_all()?;
    let pin = ev::hash(&fs::read(tmp.path())?);
    let path = dir.join(&pin);
    if path.try_exists()? {
        read(dir, &json!(pin))?;
    } else {
        tmp.persist_noclobber(path)?;
    }
    Ok(pin)
}
pub type Writer = (mpsc::SyncSender<Value>, mpsc::Receiver<Result<String>>);
pub fn writer(dir: &Path, task: &Value) -> Result<Writer> {
    let budget = capacity(task)?
        .saturating_sub(used(dir)? + 4096)
        .min(8 << 20);
    ensure!(budget >= 8192, "exploration quota exhausted");
    let (tx, rx) = mpsc::sync_channel::<Value>(64);
    let (done, result) = mpsc::channel();
    let dir = dir.to_owned();
    let mut tmp = tempfile::NamedTempFile::new_in(&dir)?;
    std::thread::Builder::new()
        .name("exploration-writer".into())
        .spawn(move || {
            let write = || -> Result<String> {
                let mut bytes = 0;
                for row in rx {
                    let b = serde_json::to_vec(&row)?;
                    bytes += b.len() as u64 + 1;
                    ensure!(bytes <= budget, "segment full");
                    tmp.write_all(&b)?;
                    tmp.write_all(b"\n")?;
                }
                persist(&dir, tmp)
            };
            let _ = done.send(write());
        })?;
    Ok((tx, result))
}
pub fn delete(dir: &Path) -> Result<()> {
    let base = dir.parent().context("missing exploration root")?;
    let namespace = lock_file(base, "namespace")?;
    let guard = lock_file(dir, "writer")?;
    load(dir)?;
    used(dir)?;
    let tomb = dir.with_file_name(format!(".delete-{}", uuid::Uuid::new_v4()));
    // Windows cannot rename a directory containing an open lock handle.
    // The namespace lock keeps a new writer out until the old path is gone.
    drop(guard);
    fs::rename(dir, &tomb).context("cannot detach exploration for deletion")?;
    drop(namespace);
    fs::remove_dir_all(tomb).context("cannot remove detached exploration")?;
    Ok(())
}
pub fn list(base: &Path) -> Result<Vec<Value>> {
    let mut items = Vec::new();
    let now_secs = now()?;
    for e in fs::read_dir(base)? {
        let e = e?;
        let Some(id) = e.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        if id.starts_with(".delete-")
            && uuid::Uuid::parse_str(&id[8..]).is_ok()
            && plain(&e.path())?.is_dir()
        {
            used(&e.path())?;
            fs::remove_dir_all(e.path())?;
            continue;
        }
        if uuid::Uuid::parse_str(&id).is_err() {
            continue;
        }
        let dir = directory(base, &id)?;
        let Ok(task) = load(&dir) else { continue };
        if task["expires"]
            .as_u64()
            .is_some_and(|expiry| expiry <= now_secs)
        {
            if let Err(error) = delete(&dir)
                && !matches!(
                    error.downcast_ref::<std::fs::TryLockError>(),
                    Some(std::fs::TryLockError::WouldBlock)
                )
            {
                return Err(error.context("expired exploration cleanup failed"));
            }
            continue;
        }
        items.push(status(&task, &dir));
    }
    items.sort_by_key(|i| std::cmp::Reverse(i["created"].as_u64()));
    Ok(items)
}
