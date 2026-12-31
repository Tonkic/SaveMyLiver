//! One Windows file lock per installation. No request data or process IDs on disk.
use crate::local_paths;
use anyhow::{Context, Result, ensure};
use std::{
    env, fs,
    path::{Path, PathBuf},
};

pub(crate) fn install_dir() -> Result<PathBuf> {
    let root =
        PathBuf::from(env::var_os("LOCALAPPDATA").context("缺少本地目录")?).join("SaveMyLiver");
    let exe = root.join("savemyliver.exe");
    ensure!(
        root == local_paths::home()?
            && local_paths::plain(&root)?.is_dir()
            && local_paths::plain(&exe)?.is_file()
            && env::current_exe()?.canonicalize()? == exe.canonicalize()?
            && local_paths::plain(&root.join("unins000.exe"))?.is_file(),
        "仅默认目录的安装版支持自动安装"
    );
    Ok(root)
}

pub(crate) fn open(root: &Path, name: &str) -> Result<fs::File> {
    let dir = root.join("updates");
    fs::create_dir_all(&dir)?;
    anyhow::ensure!(local_paths::plain(&dir)?.is_dir(), "更新目录无效");
    let path = dir.join(name);
    if path.try_exists()? {
        anyhow::ensure!(local_paths::plain(&path)?.is_file(), "更新锁无效");
    }
    Ok(fs::OpenOptions::new()
        .read(true)
        .write(true)
        .truncate(false)
        .create(true)
        .open(path)?)
}

// Probe existing writers, not their on-disk history. Call again under the
// installation's exclusive activity lock before committing maintenance.
pub(crate) fn require_dispatch_idle(root: &Path) -> Result<()> {
    for (folder, prefix, suffix) in [
        ("runs/rust-daily", "dispatch.", ".lock"),
        ("runs/patrol", "", ".worker"),
    ] {
        let dir = root.join(folder);
        if !dir.try_exists()? {
            continue;
        }
        ensure!(local_paths::plain(&dir)?.is_dir(), "任务目录无效");
        for entry in fs::read_dir(dir)? {
            let path = entry?.path();
            let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            let name = name.to_ascii_lowercase();
            if !name.starts_with(prefix) || !name.ends_with(suffix) {
                continue;
            }
            ensure!(local_paths::plain(&path)?.is_file(), "任务锁无效");
            let lock = fs::OpenOptions::new().read(true).write(true).open(&path)?;
            lock.try_lock()
                .context("有操作或巡检正在进行，请等待结束")?;
        }
    }
    Ok(())
}

pub(crate) fn activity(command: &str) -> Result<Option<fs::File>> {
    // The manager arbitrates its own jobs. Its overlay is reaped before commit.
    if matches!(
        command,
        "" | "gui" | "pet-overlay" | "mcp" | "update-worker"
    ) {
        return Ok(None);
    }
    let Ok(root) = install_dir() else {
        return Ok(None);
    };
    let file = open(&root, "activity.lock")?;
    file.try_lock_shared().context("正在更新，未执行操作")?;
    Ok(Some(file))
}

// Only the installed manager participates. A second copy would otherwise keep
// the old EXE mapped after commit and cause repeated unsuccessful restarts.
pub(crate) fn manager(trial: bool) -> Result<Option<fs::File>> {
    let Ok(root) = install_dir() else {
        anyhow::ensure!(!trial, "试启动需要默认安装目录");
        return Ok(None);
    };
    let file = open(&root, "manager.lock")?;
    file.try_lock().context("管理器已打开")?;
    if !trial {
        open(&root, "activity.lock")?
            .try_lock_shared()
            .context("正在切换版本")?;
    }
    Ok(Some(file))
}

pub(crate) struct Session {
    requests: fs::File,
    drain: fs::File,
}

impl Session {
    pub(crate) fn installed() -> Result<Option<Self>> {
        let Ok(root) = install_dir() else {
            return Ok(None);
        };
        Ok(Some(Self {
            requests: open(&root, "activity.lock")?,
            drain: open(&root, "drain.lock")?,
        }))
    }

    pub(crate) fn request(&self) -> Result<()> {
        self.requests
            .try_lock_shared()
            .context("正在更新，未派发请求")
    }

    pub(crate) fn complete(&self) -> Result<()> {
        Ok(self.requests.unlock()?)
    }

    // A prepared but cancelled restart must not disconnect an idle host.
    pub(crate) fn draining(&self) -> Result<bool> {
        match self.drain.try_lock_shared() {
            Ok(()) => {
                self.drain.unlock()?;
                Ok(false)
            }
            Err(fs::TryLockError::WouldBlock) => Ok(true),
            Err(fs::TryLockError::Error(e)) => Err(e.into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_prevents_exclusive_handoff_until_flushed() -> Result<()> {
        let root = tempfile::tempdir()?;
        let session = Session {
            requests: open(root.path(), "activity.lock")?,
            drain: open(root.path(), "drain.lock")?,
        };
        let writer = open(root.path(), "activity.lock")?;
        let drain = open(root.path(), "drain.lock")?;
        session.request()?;
        assert!(writer.try_lock().is_err());
        session.complete()?;
        writer.try_lock()?;
        assert!(session.request().is_err());
        assert!(!session.draining()?);
        drain.try_lock()?;
        assert!(session.draining()?);
        drop((drain, writer));
        assert!(!session.draining()?);
        session.request()?;
        session.complete()
    }
}
