use crate::{
    dispatch, packs, repair, targets,
    yomori::{Backend, Local},
};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};

fn channel<'a>(snapshot: &'a Value, id_or_name: &str) -> Result<&'a Value> {
    let rows = snapshot["channels"]
        .as_array()
        .context("missing Yomori channels")?;
    let mut found = rows.iter().filter(|row| row["id"] == id_or_name);
    if let Some(row) = found.next() {
        ensure!(found.next().is_none(), "duplicate channel identity");
        return Ok(row);
    }
    let mut by_name = rows.iter().filter(|row| {
        row["name"]
            .as_str()
            .is_some_and(|n| n.eq_ignore_ascii_case(id_or_name))
    });
    let row = by_name.next().context("channel not found")?;
    ensure!(by_name.next().is_none(), "duplicate channel identity");
    Ok(row)
}

// A display name is a selector, never a replacement for an already bound ID.
pub(crate) fn bound_channel<'a>(snapshot: &'a Value, id: &str) -> Result<&'a Value> {
    let row = channel(snapshot, id)?;
    ensure!(row["id"] == id, "bound channel missing");
    Ok(row)
}

fn ready(row: &Value) -> bool {
    row["state"] == "Connected" && row["ready"] == true && row["online"] == true
}

fn choose(snapshot: &Value, requested: Option<&str>) -> Result<String> {
    let rows = snapshot["channels"]
        .as_array()
        .context("missing Yomori channels")?;
    if let Some(id) = requested {
        ensure!(!id.is_empty(), "channel_id must not be empty");
        let row = channel(snapshot, id)?;
        return row["id"]
            .as_str()
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .context("configured channel has no safe identity");
    }
    ensure!(!rows.is_empty(), "no configured Yomori channels");
    ensure!(rows.len() == 1, "select a channel in SaveMyLiver");
    rows[0]["id"]
        .as_str()
        .filter(|id| !id.is_empty())
        .map(str::to_owned)
        .context("configured channel has no safe identity")
}

fn result(snapshot: Value, id: &str, reused: bool) -> Result<Value> {
    let row = bound_channel(&snapshot, id)?;
    ensure!(ready(row), "channel connected but agent is not ready");
    Ok(json!({
        "channel_id": id,
        "state": row["state"],
        "ready": row["ready"],
        "online": row["online"],
        "reused": reused,
        "connected": true,
        "control_allowed": snapshot["control_allowed"],
        "queue_running": snapshot["queue_running"]
    }))
}

pub(crate) fn prepare_mode(api: &Local, channel_id: &str, full: bool) -> Result<()> {
    ensure!(!channel_id.is_empty(), "missing channel_id");
    let before = api.targets()?;
    let row = bound_channel(&before, channel_id)?;
    if ready(row) {
        return Ok(());
    }
    ensure!(
        before["capabilities"]["connect"] == true,
        "Yomori connect is unavailable"
    );
    ensure!(
        full || row["state"] == "Disconnected",
        "channel is not ready; connect state is not safe to retry"
    );
    api.call(
        "yomori_connect",
        json!({"channel":channel_id,"disconnect":false}),
    )?;
    let after = api.targets()?;
    let row = bound_channel(&after, channel_id)?;
    ensure!(ready(row), "Yomori connection did not become ready");
    Ok(())
}

pub(crate) fn connect(api: &Local, args: &Value) -> Result<Value> {
    let target = args.get("target").and_then(Value::as_str);
    let channel_id = args
        .get("channel_id")
        .or_else(|| args.get("channel"))
        .and_then(Value::as_str);
    let disconnect = args["disconnect"] == true;
    ensure!(
        !(target.is_some() && channel_id.is_some()),
        "target and channel_id are mutually exclusive"
    );

    let root = packs::home()?;
    let full = repair::is_full_access_in(&root)?;
    if disconnect {
        ensure!(full, "full access mode required to disconnect a channel");
    }
    let initial = api.targets()?;
    ensure!(
        initial["capabilities"]["connect"] == true,
        "Yomori connect is unavailable"
    );
    let selected = if let Some(alias) = target {
        if let Some(registered) = targets::registered(&root, api.port, alias)? {
            bound_channel(&initial, &registered.channel_id)?;
            registered.channel_id
        } else {
            choose(&initial, Some(alias))?
        }
    } else {
        choose(&initial, channel_id)?
    };
    let _lock = if full {
        dispatch::dispatch_lock_for(&root, Some(&selected))?
    } else {
        dispatch::dispatch_guard_for(&root, Some(&selected))?.0
    };

    if disconnect {
        api.call(
            "yomori_connect",
            json!({"channel":selected,"disconnect":true}),
        )?;
        let after = api.targets()?;
        let row = bound_channel(&after, &selected)?;
        return Ok(json!({
            "channel_id": selected,
            "state": row["state"],
            "ready": row["ready"],
            "online": row["online"],
            "reused": false,
            "connected": ready(row),
            "control_allowed": after["control_allowed"],
            "queue_running": after["queue_running"]
        }));
    }

    let before = bound_channel(&initial, &selected)?;
    if ready(before) {
        return result(initial, &selected, true);
    }
    ensure!(
        full || before["state"] == "Disconnected",
        "channel is not ready; connect state is not safe to retry"
    );
    api.call(
        "yomori_connect",
        json!({"channel":selected,"disconnect":false}),
    )?;
    let after = api.targets()?;
    result(after, &selected, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn multiple_channels_require_explicit_selection() {
        let error = choose(&json!({"channels":[{"id":"a"},{"id":"b"}]}), None).unwrap_err();
        assert!(error.to_string().contains("select a channel"));
    }

    #[test]
    fn requested_channel_must_exist() {
        let error = choose(&json!({"channels":[{"id":"a"}]}), Some("b")).unwrap_err();
        assert!(error.to_string().contains("channel not found"));
    }

    #[test]
    fn bound_id_cannot_follow_a_name_or_duplicate() {
        let renamed = json!({"channels":[{"id":"new","name":"old"}]});
        assert_eq!(choose(&renamed, Some("old")).unwrap(), "new");
        assert!(bound_channel(&renamed, "old").is_err());
        let duplicate = json!({"channels":[{"id":"old"},{"id":"old"}]});
        assert!(bound_channel(&duplicate, "old").is_err());
    }

    #[test]
    fn ready_channel_result_is_marked_reused() {
        let out = result(
            json!({
                "channels":[{"id":"a","state":"Connected","ready":true,"online":true}],
                "control_allowed":true,"queue_running":false
            }),
            "a",
            true,
        )
        .unwrap();
        assert_eq!(out["reused"], true);
        assert_eq!(out["connected"], true);
    }
}
