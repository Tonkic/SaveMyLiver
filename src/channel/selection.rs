//! Select once from a snapshot. A bound ID is never a name or account selector.
use anyhow::{Context, Result, ensure};
use serde_json::Value;

fn rows(snapshot: &Value) -> Result<&[Value]> {
    snapshot["channels"]
        .as_array()
        .map(Vec::as_slice)
        .context("missing Yomori channels")
}

fn by_id<'a>(rows: &'a [Value], id: &str) -> Result<Option<&'a Value>> {
    let mut found = rows.iter().filter(|row| row["id"] == id);
    let row = found.next();
    ensure!(found.next().is_none(), "duplicate channel identity");
    Ok(row)
}

pub(crate) fn bound_channel<'a>(snapshot: &'a Value, id: &str) -> Result<&'a Value> {
    ensure!(!id.is_empty(), "missing channel_id");
    by_id(rows(snapshot)?, id)?.context("bound channel missing")
}

fn named<'a>(rows: &'a [Value], requested: &str, allow_user: bool) -> Result<Option<&'a Value>> {
    ensure!(!requested.is_empty(), "channel must not be empty");
    if let Some(row) = by_id(rows, requested)? {
        return Ok(Some(row));
    }
    let matches = |v: &Value| {
        v.as_str()
            .is_some_and(|s| s.eq_ignore_ascii_case(requested))
    };
    let mut found = rows
        .iter()
        .filter(|row| matches(&row["name"]) || (allow_user && matches(&row["user"])));
    let row = found.next();
    ensure!(
        found.next().is_none(),
        "ambiguous channel name; specify channel_id"
    );
    match row {
        Some(row) => by_id(rows, id(row)?),
        None => Ok(None),
    }
}

fn id(row: &Value) -> Result<&str> {
    row["id"]
        .as_str()
        .filter(|s| !s.is_empty())
        .context("configured channel has no safe identity")
}

// Registration can be prepared offline; a missing inventory isn't a connection request.
pub(crate) fn registration(status: &Value, requested: &str) -> Result<Option<String>> {
    let Some(rows) = status["channels"].as_array() else {
        return Ok(None);
    };
    named(rows, requested, true)?
        .map(|row| id(row).map(str::to_owned))
        .transpose()
}

// Connecting cannot implicitly pick the only online row among several accounts.
pub(super) fn choose(snapshot: &Value, requested: Option<&str>) -> Result<String> {
    let rows = rows(snapshot)?;
    let row = if let Some(requested) = requested {
        named(rows, requested, false)?.context("channel not found")?
    } else {
        ensure!(!rows.is_empty(), "no configured Yomori channels");
        ensure!(rows.len() == 1, "select a channel in SaveMyLiver");
        &rows[0]
    };
    Ok(id(row)?.to_owned())
}

pub(crate) fn desktop_size(row: &Value) -> [u32; 2] {
    [
        row["width"].as_u64().unwrap_or(1920).clamp(8, 8192) as u32,
        row["height"].as_u64().unwrap_or(1080).clamp(8, 8192) as u32,
    ]
}

// Observation and legacy task selectors accept a unique ready default and user names.
pub(crate) fn select(status: &Value, requested: Option<&str>) -> Result<(String, [u32; 2])> {
    let rows = rows(status)?;
    ensure!(!rows.is_empty(), "no configured Yomori channels");
    let row = if let Some(requested) = requested {
        named(rows, requested, true)?.context("channel not found")?
    } else if let [only] = rows {
        only
    } else {
        let mut ready = rows.iter().filter(|row| {
            row["state"] == "Connected" && row["agentOnline"] == true && row["mcpReady"] == true
        });
        let message = "multiple channels configured; specify channel, channel_id, or target";
        let row = ready.next().context(message)?;
        ensure!(ready.next().is_none(), message);
        bound_channel(status, id(row)?)?
    };
    Ok((id(row)?.to_owned(), desktop_size(row)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn selectors_never_replace_a_pin_or_connect_by_ready_default() -> Result<()> {
        let mut status = json!({"channels":[{"id":"offline","name":"game"},
            {"id":"game","name":"other","user":"slot","state":"Connected","agentOnline":true,"mcpReady":true,"width":1280,"height":720}]});
        assert_eq!(select(&status, None)?, ("game".into(), [1280, 720]));
        assert!(choose(&status, None).is_err());
        assert_eq!(select(&status, Some("game"))?.0, "game");
        assert_eq!(select(&status, Some("SLOT"))?.0, "game");
        assert!(choose(&status, Some("slot")).is_err());
        status["channels"][1]["id"] = json!("new");
        assert!(bound_channel(&status, "game").is_err());
        assert_eq!(select(&status, Some("game"))?.0, "offline");
        status["channels"][0]["id"] = json!("new");
        for selector in [None, Some("new"), Some("slot")] {
            assert!(select(&status, selector).is_err());
        }
        assert!(registration(&status, "new").is_err());
        Ok(())
    }
}
