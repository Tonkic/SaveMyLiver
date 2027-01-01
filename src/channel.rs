use crate::{
    dispatch,
    local_paths::{self, access},
    targets,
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
    connect_in(
        &local_paths::home()?,
        api.port,
        args,
        || api.targets(),
        |request| api.call("yomori_connect", request),
    )
}

fn connect_in(
    root: &std::path::Path,
    port: u16,
    args: &Value,
    mut snapshot: impl FnMut() -> Result<Value>,
    request: impl FnOnce(Value) -> Result<Value>,
) -> Result<Value> {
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

    let full = access::is_full_access_in(root)?;
    if disconnect {
        ensure!(full, "full access mode required to disconnect a channel");
    }
    // The first snapshot only selects the ID whose dispatch lock we need.
    let initial = snapshot()?;
    let selected = if let Some(alias) = target {
        if let Some(registered) = targets::registered(root, port, alias)? {
            bound_channel(&initial, &registered.channel_id)?;
            registered.channel_id
        } else {
            choose(&initial, Some(alias))?
        }
    } else {
        choose(&initial, channel_id)?
    };
    // Connecting for inspection is not an input dispatch. Keep the record and
    // take the same live lock so a connection cannot race an active writer.
    let _lock = dispatch::dispatch_lock_for(root, Some(&selected))?;
    ensure!(!root.join("STOP").try_exists()?, "stopped");

    let current = snapshot()?;
    let before = bound_channel(&current, &selected)?;
    ensure!(
        current["capabilities"]["connect"] == true,
        "Yomori connect is unavailable"
    );
    if !disconnect {
        if ready(before) {
            return result(current, &selected, true);
        }
        ensure!(
            full || before["state"] == "Disconnected",
            "channel is not ready; connect state is not safe to retry"
        );
    }
    request(json!({"channel":selected,"disconnect":disconnect}))?;
    let after = snapshot()?;
    if disconnect {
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
    result(after, &selected, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snapshot(connected: bool) -> Value {
        json!({"capabilities":{"connect":true},"channels":[{
            "id":"a", "name":"demo", "ready":connected, "online":connected,
            "state":if connected {"Connected"} else {"Disconnected"}
        }]})
    }

    #[test]
    fn connect_does_not_use_the_initial_state_after_guard_or_refresh_failure() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let pending = dispatch::input_pending_path(root, Some("a"));
        std::fs::create_dir_all(pending.parent().unwrap())?;
        for blocked in [true, false] {
            if blocked {
                std::fs::write(&pending, b"pending")?;
            }
            let mut reads = 0;
            let error = connect_in(
                root,
                1,
                &json!({}),
                || {
                    reads += 1;
                    ensure!(reads == 1, "snapshot unavailable");
                    Ok(snapshot(true))
                },
                |_| panic!("unexpected dispatch"),
            )
            .unwrap_err();
            assert_eq!(reads, 2);
            assert_eq!(error.to_string(), "snapshot unavailable");
            if blocked {
                assert_eq!(std::fs::read(&pending)?, b"pending");
                std::fs::remove_file(&pending)?;
            }
        }
        Ok(())
    }

    #[test]
    fn reconnect_for_inspection_preserves_history_and_never_grants_dispatch() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path();
        access::configure_access_mode_in(root, "standard")?;
        let path = dispatch::input_pending_path(root, Some("a"));
        std::fs::create_dir_all(path.parent().unwrap())?;
        std::fs::write(&path, [])?;
        let mut snapshots = [snapshot(false), snapshot(false), snapshot(true)].into_iter();
        let info = connect_in(
            root,
            1,
            &json!({"channel_id":"a"}),
            || Ok(snapshots.next().unwrap()),
            |req| {
                assert_eq!(req, json!({"channel":"a","disconnect":false}));
                Ok(Value::Null)
            },
        )?;
        assert_eq!(info["connected"], true);
        assert!(dispatch::dispatch_guard_for(root, Some("a")).is_err());
        assert_eq!(std::fs::metadata(path)?.len(), 0);
        let active = dispatch::dispatch_lock_for(root, Some("a"))?;
        assert!(
            connect_in(
                root,
                1,
                &json!({}),
                || Ok(snapshot(false)),
                |_| panic!("in use")
            )
            .is_err()
        );
        drop(active);
        Ok(())
    }

    #[test]
    fn connect_uses_the_locked_snapshot_for_reuse_and_dispatch() -> Result<()> {
        for already_ready in [true, false] {
            let dir = tempfile::tempdir()?;
            let root = dir.path();
            let mut reads = 0;
            let mut calls = 0;
            let value = connect_in(
                root,
                1,
                &json!({"channel":"demo"}),
                || {
                    reads += 1;
                    assert_eq!(
                        dispatch::dispatch_lock_for(root, Some("a")).is_err(),
                        reads > 1
                    );
                    Ok(match reads {
                        1 => snapshot(!already_ready),
                        2 => snapshot(already_ready),
                        3 => snapshot(true),
                        _ => panic!("unexpected read"),
                    })
                },
                |args| {
                    assert!(dispatch::dispatch_lock_for(root, Some("a")).is_err());
                    assert_eq!(args, json!({"channel":"a","disconnect":false}));
                    calls += 1;
                    Ok(Value::Null)
                },
            )?;
            assert_eq!(value["reused"], already_ready);
            assert_eq!((reads, calls), if already_ready { (2, 0) } else { (3, 1) });
            assert!(dispatch::dispatch_lock_for(root, Some("a")).is_ok());
        }
        Ok(())
    }

    #[test]
    fn locked_channel_cannot_follow_a_name_or_lost_capability() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut replaced = snapshot(false);
        replaced["channels"][0]["id"] = json!("b");
        replaced["channels"][0]["name"] = json!("a");
        let mut unavailable = snapshot(false);
        unavailable["capabilities"]["connect"] = json!(false);
        let mut connecting = snapshot(false);
        connecting["channels"][0]["state"] = json!("Connecting");
        for disconnect in [false, true] {
            access::configure_access_mode_in(
                dir.path(),
                if disconnect { "full" } else { "standard" },
            )?;
            let mut cases = vec![replaced.clone(), unavailable.clone()];
            if !disconnect {
                cases.push(connecting.clone());
            }
            for changed in cases {
                let mut states = [snapshot(false), changed].into_iter();
                let result = connect_in(
                    dir.path(),
                    1,
                    &json!({"channel_id":"a","disconnect":disconnect}),
                    || Ok(states.next().unwrap()),
                    |_| panic!("unexpected dispatch"),
                );
                assert!(result.is_err() && states.next().is_none());
            }
        }
        Ok(())
    }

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
