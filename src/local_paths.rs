//! Shared machine-state paths. No dependency on packages or the controller.
use anyhow::{Context, Result, ensure};
use std::{
    env, fs,
    path::{Path, PathBuf},
};

pub(crate) mod access;

pub(crate) fn atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    use std::io::Write;
    let mut f = tempfile::NamedTempFile::new_in(path.parent().context("missing directory")?)?;
    f.write_all(bytes)?;
    f.as_file().sync_all()?;
    f.persist(path)?;
    Ok(())
}

pub(crate) fn hash(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    format!("{:x}", Sha256::digest(bytes))
}

pub(crate) fn validate_exe_name(exe: &str) -> Result<()> {
    ensure!(
        exe.to_ascii_lowercase().ends_with(".exe") && !exe.contains(['/', ':', '\\']),
        "process_exe must be a plain .exe filename"
    );
    Ok(())
}

pub(crate) fn home() -> Result<PathBuf> {
    let path = if let Some(p) = env::var_os("SML_HOME") {
        PathBuf::from(p)
    } else if cfg!(windows) {
        PathBuf::from(env::var_os("LOCALAPPDATA").context("missing local data directory")?)
            .join("SaveMyLiver")
    } else {
        env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .or_else(|| env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
            .context("missing user home")?
            .join("savemyliver")
    };
    validate_home(&path)?;
    Ok(path)
}

pub(crate) fn validate_home(path: &Path) -> Result<()> {
    ensure!(
        path.is_absolute()
            && !path
                .components()
                .any(|c| matches!(c, std::path::Component::ParentDir)),
        "SML_HOME must be absolute and normalized"
    );
    let existing = path
        .ancestors()
        .find(|p| p.exists())
        .context("missing volume")?
        .canonicalize()?;
    for dir in existing.ancestors() {
        ensure!(
            !(dir.join(".git").try_exists()?
                || (dir.join("Cargo.toml").is_file() && dir.join("event_packs").is_dir())),
            "keep user data outside source repositories"
        );
    }
    let packs = env::var_os("SML_PACKS")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("event_packs"));
    if let Ok(root) = packs.canonicalize() {
        ensure!(
            !existing.starts_with(root),
            "keep user data outside event packs"
        );
    }
    for sub in ["local", "runs", "runs/rust-daily"] {
        let p = path.join(sub);
        if p.try_exists()? {
            ensure!(plain(&p)?.is_dir(), "unexpected data link");
        }
    }
    Ok(())
}

pub(crate) fn plain(path: &Path) -> Result<fs::Metadata> {
    let m = fs::symlink_metadata(path)?;
    ensure!(!m.is_symlink(), "links are not supported");
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        ensure!(m.file_attributes() & 0x400 == 0, "no reparse points");
    }
    Ok(m)
}
