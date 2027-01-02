//! Bind an observation target, not an input permit. Only explicit preparation receives a connector.
mod controller;
mod probe;
#[cfg(test)]
mod tests;

use crate::{
    channel::selection::{bound_channel, desktop_size, select},
    frames::{Target, Transport},
    targets::{StoredTarget, validate_exe_name},
};
use anyhow::{Result, ensure};
pub(crate) use probe::identity;
use serde_json::{Value, json};
use std::path::Path;

pub(crate) trait Inventory {
    fn status(&self) -> Result<Value>;
    fn registration(&self, root: &Path, alias: &str) -> Result<Option<StoredTarget>>;
    fn supports_windows(&self) -> Result<bool>;
    fn list(&self, ch: &str, exe: Option<&str>) -> Result<Value>;
}

pub(crate) trait Connection {
    fn prepare(&self, ch: &str, full: bool) -> Result<()>;
}

fn sanitize_alias(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '_' | '-') {
                c
            } else {
                '_'
            }
        })
        .take(96)
        .collect();
    if cleaned.is_empty() {
        "default".into()
    } else {
        cleaned
    }
}

fn requested(args: &Value) -> Option<&str> {
    args.get("channel")
        .or_else(|| args.get("channel_id"))
        .and_then(Value::as_str)
}

fn connection<'a>(
    source: &'a impl Connection,
    args: &Value,
    full: bool,
) -> Option<(&'a dyn Connection, bool)> {
    args["auto_connect"]
        .as_bool()
        .unwrap_or(full)
        .then_some((source, full))
}

pub(crate) fn list_windows(
    source: &(impl Inventory + Connection),
    args: &Value,
    full: bool,
) -> Result<Value> {
    let exe = args["process_exe"].as_str();
    if let Some(name) = exe {
        validate_exe_name(name)?;
    }
    let (ch, size) = select(&source.status()?, requested(args))?;
    if let Some((connector, full)) = connection(source, args, full) {
        // Preserve legacy best-effort preparation, never change the selected ID.
        let _ = connector.prepare(&ch, full);
    }
    let mut reply = source.list(&ch, exe)?;
    probe::verify_channel(&reply, &ch)?;
    reply["desktop_size"] = json!(size);
    Ok(reply)
}

pub(crate) fn resolve_target(
    root: &Path,
    source: &(impl Inventory + Connection),
    args: &Value,
    full: bool,
) -> Result<Target> {
    bind(root, source, args, None, connection(source, args, full))
}

// Even an untrusted auto_connect flag cannot add an operation to this capability.
pub(crate) fn observe(
    root: &Path,
    source: &impl Inventory,
    args: &Value,
    pinned: Option<&str>,
) -> Result<Target> {
    bind(root, source, args, pinned, None)
}

fn bind(
    root: &Path,
    source: &impl Inventory,
    args: &Value,
    pinned: Option<&str>,
    prepare: Option<(&dyn Connection, bool)>,
) -> Result<Target> {
    let raw = args["target"].as_str();
    let mut exe = args["process_exe"].as_str();
    if let Some(name) = exe {
        validate_exe_name(name)?;
    }
    if let Some(alias) = raw
        && let Some(stored) = source.registration(root, alias)?
    {
        ensure!(
            pinned.is_none_or(|ch| ch == stored.channel_id),
            "target belongs to a different channel"
        );
        if let Some((connector, full)) = prepare {
            connector.prepare(&stored.channel_id, full)?;
        }
        let status = source.status()?;
        let row = bound_channel(&status, &stored.channel_id)?;
        let mut target = Target {
            alias: alias.into(),
            channel_id: stored.channel_id,
            process_exe: exe.map(str::to_owned).or(stored.process_exe),
            adapter_luid: stored.adapter_luid,
            size: desktop_size(row),
            client_origin: [0, 0],
            transport: stored.transport,
            approved: stored.approved,
            window_ref: None,
            window_identity: None,
        };
        // A registered target can have a fixed size even without a v2 probe.
        if target.process_exe.is_some() && source.supports_windows().unwrap_or(false) {
            probe::apply(source, &mut target)?;
        }
        if let Some(size) = stored.size {
            target.size = size;
        }
        return Ok(target);
    }
    let mut selector = requested(args);
    if let Some(name) = raw {
        if exe.is_none() && name.to_ascii_lowercase().ends_with(".exe") {
            validate_exe_name(name)?;
            exe = Some(name);
        } else if selector.is_none() {
            selector = Some(name);
        }
    }
    let status = source.status()?;
    let (channel_id, size) = match pinned {
        Some(ch) => (ch.to_owned(), desktop_size(bound_channel(&status, ch)?)),
        None => select(&status, selector)?,
    };
    if let Some((connector, full)) = prepare {
        let _ = connector.prepare(&channel_id, full);
    }
    let alias = match (raw, exe) {
        (Some(alias), _) => sanitize_alias(alias),
        (None, Some(exe)) => sanitize_alias(&format!("{channel_id}_{exe}")),
        (None, None) => sanitize_alias(&channel_id),
    };
    let mut target = Target {
        alias,
        channel_id,
        process_exe: exe.map(str::to_owned),
        adapter_luid: None,
        size,
        client_origin: [0, 0],
        transport: Transport::Auto,
        approved: Default::default(),
        window_ref: None,
        window_identity: None,
    };
    if source.supports_windows()? {
        probe::apply(source, &mut target)?;
    }
    Ok(target)
}
