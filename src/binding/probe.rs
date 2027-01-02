//! A probe supplies geometry and identity evidence. It cannot activate, capture or dispatch.
use super::Inventory;
use crate::{frames::Target, window_identity::WindowIdentity};
use anyhow::{Result, ensure};
use serde::Deserialize;
use serde_json::Value;

fn parse_bounds(value: &Value) -> Option<([u32; 2], [u32; 2])> {
    let [left, top, right, bottom] = value.as_array()?.as_slice() else {
        return None;
    };
    let (x, y) = (left.as_i64()?, top.as_i64()?);
    let w = right.as_i64()?.checked_sub(x)?;
    let h = bottom.as_i64()?.checked_sub(y)?;
    if !(8..=8192).contains(&w) || !(8..=8192).contains(&h) {
        return None;
    }
    Some((
        [u32::try_from(x.max(0)).ok()?, u32::try_from(y.max(0)).ok()?],
        [w as u32, h as u32],
    ))
}

pub(crate) fn identity(row: &Value) -> Result<WindowIdentity> {
    let id = WindowIdentity::deserialize(row)?;
    if ["window_id", "window_generation", "expires_in_ms"]
        .iter()
        .any(|k| row.get(*k).is_some())
    {
        ensure!(
            id.has_binding()
                && row["expires_in_ms"]
                    .as_u64()
                    .is_some_and(|n| (1..=30_000).contains(&n)),
            "incomplete or expired window identity"
        );
    }
    Ok(id)
}

pub(super) fn verify_channel(list: &Value, channel: &str) -> Result<()> {
    ensure!(
        ["channelId", "channel_id"]
            .iter()
            .all(|key| list.get(*key).is_none_or(|id| id.as_str() == Some(channel))),
        "window inventory belongs to a different channel"
    );
    Ok(())
}

pub(super) fn apply(source: &impl Inventory, target: &mut Target) -> Result<()> {
    let Some(exe) = target.process_exe.as_deref() else {
        return Ok(());
    };
    // Protocols without a window inventory retain desktop geometry, never a guessed reference.
    let Ok(list) = source.list(&target.channel_id, Some(exe)) else {
        return Ok(());
    };
    verify_channel(&list, &target.channel_id)?;
    let Some(windows) = list["windows"].as_array() else {
        return Ok(());
    };
    let mut best = None;
    for row in windows {
        if row["visible"] != true
            || !row["process_exe"]
                .as_str()
                .is_some_and(|s| s.eq_ignore_ascii_case(exe))
        {
            continue;
        }
        let Some((origin, size)) =
            parse_bounds(&row["client_bounds"]).or_else(|| parse_bounds(&row["bounds"]))
        else {
            continue;
        };
        let rank = (
            row["foreground"] == true,
            u64::from(size[0]) * u64::from(size[1]),
        );
        if best.is_some_and(|previous| previous >= rank) {
            continue;
        }
        // A damaged candidate cannot be substituted with a lower-ranked window.
        let id = identity(row)?;
        best = Some(rank);
        target.client_origin = origin;
        target.size = size;
        target.window_ref = row["window_ref"]
            .as_str()
            .filter(|s| !s.trim().is_empty())
            .map(str::to_owned);
        target.window_identity = Some(id);
    }
    Ok(())
}
