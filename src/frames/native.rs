//! One opt-in native child, one capture owner. No discovery or compatibility fallback.
use anyhow::Result;
use serde_json::Value;

#[cfg(windows)]
mod agent;
#[cfg(windows)]
pub(crate) use agent::AgentFrames;
#[cfg(any(windows, test))]
mod client;
#[cfg(windows)]
pub(crate) use client::{frame, targets};
#[cfg(test)]
mod tests;
#[cfg(any(windows, test))]
mod tools;

#[cfg(any(windows, test))]
fn capture_failure(error: anyhow::Error) -> crate::session_agent::Failure {
    use crate::session_agent::Failure;
    if error.is::<crate::native_capture::ReleaseUnconfirmed>() {
        Failure::Unknown
    } else {
        Failure::Unavailable
    }
}

#[cfg(not(windows))]
pub(crate) fn execute(_name: &str, _args: &Value) -> Result<Value> {
    anyhow::bail!("unsupported: native D3D11 capture requires Windows")
}

#[cfg(windows)]
pub(crate) fn execute(name: &str, args: &Value) -> Result<Value> {
    let (pin, exe) = client::address(args)?;
    let stop = crate::local_paths::home()?.join("STOP");
    let stopped = || match std::fs::symlink_metadata(&stop) {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.into()),
    };
    // Keep the first target throughout a sample series. Later reads explicitly
    // constrain the request to that target, even before checking the reply.
    let mut original = None;
    let mut output = tools::run(
        name,
        args,
        || {
            if let Some(target) = &original {
                client::next(&pin, exe, target)
            } else {
                let first = frame(&pin, exe)?;
                original = Some(serde_json::from_value(first.meta["target"].clone())?);
                Ok(first)
            }
        },
        stopped,
    )?;
    output["session"] = serde_json::json!(pin);
    output["process_exe"] = serde_json::json!(exe);
    Ok(output)
}
