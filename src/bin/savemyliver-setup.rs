//! The standalone installer carries the installer ZIP, its SHA-256 and a footer.
#[cfg(windows)]
fn launch() -> anyhow::Result<std::process::ExitCode> {
    use anyhow::{Context, ensure};
    use sha2::{Digest, Sha256};
    use std::{
        env,
        fs::File,
        io::{Cursor, Read, Seek, SeekFrom},
        path::PathBuf,
        process::Command,
    };
    let exe = env::current_exe()?;
    let mut file = File::open(&exe)?;
    file.seek(SeekFrom::End(-48))?;
    let mut footer = [0; 48];
    file.read_exact(&mut footer)?;
    let temp;
    let root = if &footer[40..] == b"SMLZIP01" {
        let len = u64::from_le_bytes(footer[..8].try_into()?);
        ensure!(
            (1..=256 * 1024 * 1024).contains(&len),
            "invalid package size"
        );
        file.seek(SeekFrom::End(-48 - len as i64))?;
        let mut bytes = vec![0; len as usize];
        file.read_exact(&mut bytes)?;
        ensure!(
            Sha256::digest(&bytes)[..] == footer[8..40],
            "installer checksum mismatch"
        );
        let mut zip = zip::ZipArchive::new(Cursor::new(bytes))?;
        temp = tempfile::tempdir()?;
        let root = temp.path();
        std::fs::create_dir(root.join("tools"))?;
        for name in [
            "installer-manifest.json",
            "tools/install-windows.ps1",
            "Uninstall-SaveMyLiver.cmd",
            "SaveMyLiver-windows-x64-portable.zip",
        ] {
            let expected = format!("SaveMyLiver-windows-x64-installer/{name}");
            let index = zip
                .file_names()
                .position(|path| path.replace('\\', "/") == expected)
                .context("missing installer component")?;
            let mut entry = zip.by_index(index)?;
            let mut output = File::create_new(root.join(name))?;
            std::io::copy(&mut entry, &mut output)?;
        }
        root
    } else {
        exe.parent().context("missing installer directory")?
    };
    let script = root.join("tools/install-windows.ps1");
    ensure!(script.is_file(), "missing installer payload");
    let shell = PathBuf::from(env::var_os("SystemRoot").context("missing Windows directory")?)
        .join("System32/WindowsPowerShell/v1.0/powershell.exe");
    let status = Command::new(shell)
        .env_remove("PSModulePath")
        .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
        .arg(script)
        .args(env::args_os().skip(1))
        .status()?;
    Ok(std::process::ExitCode::from(if status.success() {
        0
    } else {
        1
    }))
}

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    launch().unwrap_or_else(|e| {
        eprintln!("SaveMyLiver Setup: {e:#}");
        std::process::ExitCode::FAILURE
    })
}

#[cfg(not(windows))]
fn main() {
    eprintln!("SaveMyLiver Setup requires Windows");
    std::process::exit(1);
}
