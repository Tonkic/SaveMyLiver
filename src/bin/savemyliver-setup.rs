//! Windows EXE bootstrapper for the user-level SaveMyLiver installer.
//! The actual policy, hash checks, rollback and PI merge remain in tools/install-windows.ps1.

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    use std::{env, process::Command};

    let exe = match env::current_exe() {
        Ok(path) => path,
        Err(error) => {
            eprintln!("SaveMyLiver Setup: cannot locate the executable: {error}");
            return std::process::ExitCode::from(1);
        }
    };
    let root = match exe.parent() {
        Some(path) => path,
        None => {
            eprintln!("SaveMyLiver Setup: missing package directory");
            return std::process::ExitCode::from(1);
        }
    };
    let script = root.join("tools").join("install-windows.ps1");
    if !script.is_file() {
        eprintln!(
            "SaveMyLiver Setup: missing installer script: {}",
            script.display()
        );
        return std::process::ExitCode::from(1);
    }

    let mut command = Command::new("powershell.exe");
    command
        .arg("-NoProfile")
        .arg("-ExecutionPolicy")
        .arg("Bypass")
        .arg("-File")
        .arg(&script)
        .args(env::args_os().skip(1))
        .current_dir(root);
    match command.status() {
        Ok(status) => std::process::ExitCode::from(status.code().unwrap_or(1) as u8),
        Err(error) => {
            eprintln!("SaveMyLiver Setup: cannot start Windows PowerShell: {error}");
            std::process::ExitCode::from(1)
        }
    }
}

#[cfg(not(windows))]
fn main() {
    eprintln!("SaveMyLiver Setup requires Windows");
    std::process::exit(1);
}
