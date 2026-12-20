//! Full-access direct window input executed exclusively through Yomori's isolated session backend.
use super::*;
use anyhow::bail;

#[derive(Debug, Clone)]
pub(crate) enum DirectAction {
    Click {
        point: [u32; 2],
        button: String,
        hold_ms: u64,
        preposition: bool,
        atomic: bool,
        double: bool,
    },
    Move {
        point: [u32; 2],
    },
    Drag {
        from: [u32; 2],
        to: [u32; 2],
        button: String,
        hold_ms: u64,
        steps: u32,
    },
    Key {
        key: String,
        hold_ms: u64,
    },
    Wait {
        ms: u64,
    },
    Raw {
        action: String,
        params: serde_json::Map<String, Value>,
    },
}

fn check_point(point: [u32; 2], size: [u32; 2]) -> Result<[u32; 2]> {
    ensure!(
        point[0] < size[0] && point[1] < size[1],
        "coordinates {:?} outside window {:?}",
        point,
        size
    );
    Ok(point)
}

fn parse_button(raw: Option<&str>) -> Result<String> {
    let btn = raw.unwrap_or("left");
    ensure!(
        matches!(btn, "left" | "right" | "middle"),
        "button must be left, right, or middle"
    );
    Ok(btn.to_owned())
}

fn parse_hold(raw: Option<u64>) -> Result<u64> {
    let ms = raw.unwrap_or(60);
    ensure!((1..=5000).contains(&ms), "hold_ms must be 1..=5000");
    Ok(ms)
}

pub(crate) fn parse_actions(args: &Value, size: [u32; 2]) -> Result<Vec<DirectAction>> {
    let items: Vec<&Value> = match (args.get("action"), args.get("actions")) {
        (Some(single), None) => {
            ensure!(single.is_object(), "action must be an object");
            vec![single]
        }
        (None, Some(batch)) => {
            let arr = batch.as_array().context("actions must be an array")?;
            ensure!(
                (1..=64).contains(&arr.len()),
                "actions must have 1..=64 items"
            );
            arr.iter().collect()
        }
        _ => bail!("provide either action or actions"),
    };
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let kind = item["type"].as_str().context("action.type required")?;
        match kind {
            "click" => {
                let x = item["x"].as_u64().context("click.x required")? as u32;
                let y = item["y"].as_u64().context("click.y required")? as u32;
                let point = check_point([x, y], size)?;
                let button = parse_button(item.get("button").and_then(Value::as_str))?;
                let hold_ms = parse_hold(item.get("hold_ms").and_then(Value::as_u64))?;
                let preposition = item["preposition"] == true;
                let atomic = item["atomic"] == true;
                let double = item["double"] == true;
                if atomic {
                    ensure!(button == "left", "atomic click only supports left button");
                }
                out.push(DirectAction::Click {
                    point,
                    button,
                    hold_ms,
                    preposition,
                    atomic,
                    double,
                });
            }
            "move" => {
                let x = item["x"].as_u64().context("move.x required")? as u32;
                let y = item["y"].as_u64().context("move.y required")? as u32;
                out.push(DirectAction::Move {
                    point: check_point([x, y], size)?,
                });
            }
            "drag" => {
                let from: [u32; 2] = serde_json::from_value(item["from"].clone())
                    .context("drag.from [x,y] required")?;
                let to: [u32; 2] =
                    serde_json::from_value(item["to"].clone()).context("drag.to [x,y] required")?;
                let button = parse_button(item.get("button").and_then(Value::as_str))?;
                let hold_ms = parse_hold(item.get("hold_ms").and_then(Value::as_u64))?;
                let steps = item.get("steps").and_then(Value::as_u64).unwrap_or(6);
                ensure!((1..=30).contains(&steps), "drag.steps must be 1..=30");
                out.push(DirectAction::Drag {
                    from: check_point(from, size)?,
                    to: check_point(to, size)?,
                    button,
                    hold_ms,
                    steps: steps as u32,
                });
            }
            "key" => {
                let key = item["key"].as_str().context("key.key required")?;
                ensure!(
                    (1..=32).contains(&key.len())
                        && key
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-')),
                    "invalid key name"
                );
                let hold_ms = parse_hold(item.get("hold_ms").and_then(Value::as_u64))?;
                out.push(DirectAction::Key {
                    key: key.to_owned(),
                    hold_ms,
                });
            }
            "wait" => {
                let ms = item["ms"].as_u64().context("wait.ms required")?;
                ensure!(ms <= 30_000, "wait.ms must be <= 30000");
                out.push(DirectAction::Wait { ms });
            }
            "raw" => {
                let action = item["action"].as_str().context("raw.action required")?;
                ensure!(
                    (1..=64).contains(&action.len())
                        && action != "hide"
                        && action
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-')),
                    "invalid raw input action"
                );
                let params = match item.get("params") {
                    Some(v) => v
                        .as_object()
                        .context("raw.params must be an object")?
                        .clone(),
                    None => serde_json::Map::new(),
                };
                out.push(DirectAction::Raw {
                    action: action.to_owned(),
                    params,
                });
            }
            other => bail!("unsupported action type: {other}"),
        }
    }
    Ok(out)
}

fn press_button(
    api: &impl Backend,
    meta: &Value,
    lease_id: &str,
    button: &str,
    point: [u32; 2],
    hold_ms: u64,
    uncertain: &mut bool,
) -> Result<()> {
    *uncertain = true;
    let down = send(
        api,
        meta,
        "mouse_down",
        json!({"lease_id":lease_id,"button":button,"x":point[0],"y":point[1]}),
    );
    if down.is_ok() {
        std::thread::sleep(Duration::from_millis(hold_ms));
    }
    let up = send(
        api,
        meta,
        "mouse_up",
        json!({"lease_id":lease_id,"button":button}),
    );
    down?;
    up?;
    *uncertain = false;
    Ok(())
}

pub(crate) fn run_actions<B: Backend, F>(
    api: &B,
    guard: &Path,
    actions: &[DirectAction],
    mut next_meta: F,
) -> Result<Vec<Value>>
where
    F: FnMut(Option<&str>) -> Result<Value>,
{
    let mut results = Vec::with_capacity(actions.len());
    with_input(api, guard, |input| {
        let mut meta = next_meta(None)?;
        input.acquire(&meta)?;
        let lease_id = input.lease.as_ref().context("missing lease")?.0.clone();

        for action in actions {
            if let Some((_, _, since)) = &mut input.lease
                && since.elapsed() >= Duration::from_secs(2)
            {
                meta = next_meta(Some(&lease_id))?;
                let now = Instant::now();
                send(api, &meta, "renew", json!({"lease_id": lease_id}))?;
                *since = now;
            }
            match action {
                DirectAction::Click {
                    point,
                    button,
                    hold_ms,
                    preposition,
                    atomic,
                    double,
                } => {
                    let count = if *double { 2 } else { 1 };
                    let mut receipts = vec![];
                    for i in 0..count {
                        if *preposition || *atomic {
                            input.position(&meta, *point, *atomic)?;
                        }
                        if *atomic {
                            let r = send(
                                api,
                                &meta,
                                "click",
                                json!({"lease_id":lease_id,"button":"left","x":point[0],"y":point[1],"hold_ms":hold_ms}),
                            )?;
                            receipts.push(r);
                        } else {
                            press_button(
                                api,
                                &meta,
                                &lease_id,
                                button,
                                *point,
                                *hold_ms,
                                &mut input.uncertain,
                            )?;
                        }
                        if i + 1 < count {
                            std::thread::sleep(Duration::from_millis(60));
                            meta = next_meta(Some(&lease_id))?;
                        }
                    }
                    results.push(json!({
                        "type": "click",
                        "point": point,
                        "button": button,
                        "double": double,
                        "atomic": atomic,
                        "receipts": receipts,
                        "ok": true
                    }));
                }
                DirectAction::Move { point } => {
                    input.position(&meta, *point, false)?;
                    results.push(json!({"type":"move","point":point,"ok":true}));
                }
                DirectAction::Drag {
                    from,
                    to,
                    button,
                    hold_ms,
                    steps,
                } => {
                    input.position(&meta, *from, false)?;
                    input.uncertain = true;
                    let down = send(
                        api,
                        &meta,
                        "mouse_down",
                        json!({"lease_id":lease_id,"button":button,"x":from[0],"y":from[1]}),
                    );
                    let mut move_err = None;
                    if down.is_ok() {
                        std::thread::sleep(Duration::from_millis((*hold_ms).min(200)));
                        for step in 1..=*steps {
                            let x = from[0] as i64
                                + ((to[0] as i64 - from[0] as i64) * step as i64) / *steps as i64;
                            let y = from[1] as i64
                                + ((to[1] as i64 - from[1] as i64) * step as i64) / *steps as i64;
                            if let Err(err) = send(
                                api,
                                &meta,
                                "move",
                                json!({"lease_id":lease_id,"x":x as u32,"y":y as u32}),
                            ) {
                                move_err = Some(err);
                                break;
                            }
                            std::thread::sleep(Duration::from_millis(16));
                        }
                        if move_err.is_none() && *hold_ms > 0 {
                            std::thread::sleep(Duration::from_millis((*hold_ms).min(500)));
                        }
                    }
                    let up = send(
                        api,
                        &meta,
                        "mouse_up",
                        json!({"lease_id":lease_id,"button":button}),
                    );
                    down?;
                    if let Some(err) = move_err {
                        let _ = up;
                        return Err(err);
                    }
                    up?;
                    input.uncertain = false;
                    results.push(json!({
                        "type": "drag",
                        "from": from,
                        "to": to,
                        "button": button,
                        "steps": steps,
                        "ok": true
                    }));
                }
                DirectAction::Key { key, hold_ms } => {
                    let payload = json!({"lease_id":lease_id,"key":key});
                    input.uncertain = true;
                    let down = send(api, &meta, "key_down", payload.clone());
                    if down.is_ok() {
                        std::thread::sleep(Duration::from_millis(*hold_ms));
                    }
                    let up = send(api, &meta, "key_up", payload);
                    down?;
                    up?;
                    input.uncertain = false;
                    results.push(json!({"type":"key","key":key,"hold_ms":hold_ms,"ok":true}));
                }
                DirectAction::Wait { ms } => {
                    let mut remaining = *ms;
                    while remaining > 0 {
                        let chunk = remaining.min(1500);
                        std::thread::sleep(Duration::from_millis(chunk));
                        remaining -= chunk;
                        if remaining > 0
                            && let Some((_, _, since)) = &mut input.lease
                            && since.elapsed() >= Duration::from_secs(2)
                        {
                            meta = next_meta(Some(&lease_id))?;
                            let now = Instant::now();
                            send(api, &meta, "renew", json!({"lease_id": lease_id}))?;
                            *since = now;
                        }
                    }
                    results.push(json!({"type":"wait","ms":ms,"ok":true}));
                }
                DirectAction::Raw { action, params } => {
                    let mut payload = Value::Object(params.clone());
                    payload["lease_id"] = json!(lease_id);
                    let reply = send(api, &meta, action, payload)?;
                    results.push(json!({
                        "type": "raw",
                        "action": action,
                        "reply": reply,
                        "ok": true
                    }));
                }
            }
        }
        Ok(results)
    })
}

pub(super) fn execute(root: &Path, api: &Local, t: &Target, args: &Value) -> Result<Value> {
    ensure!(
        crate::repair::is_full_access_in(root)?,
        "full access mode required; enable it in Settings or run `savemyliver access-mode full`"
    );
    let stop = root.join("STOP");
    ensure!(!stop.try_exists()?, "stopped");

    let actions = parse_actions(args, t.size)?;
    let auto_connect = args.get("auto_connect").is_none_or(|v| v == true);
    let allow_busy_queue = args.get("allow_busy_queue").is_none_or(|v| v == true);
    if auto_connect {
        crate::channel::prepare_mode(api, &t.channel_id, true)?;
    }
    channel_ready(api, &t.channel_id, !allow_busy_queue, true)?;

    let _lock = dispatch_lock(root)?;
    let guard = root.join("runs/rust-daily/input.pending");
    if guard.try_exists()? {
        if args["force"] == true {
            fs::remove_file(&guard)?;
        } else {
            bail!(
                "input.pending exists; pass force:true or call admin_state clear:[input_pending]"
            );
        }
    }

    let start = Instant::now();
    let area = [0, 0, t.size[0].min(16), t.size[1].min(16)];
    let results = frames::with_source(api, t, true, area, |source| {
        let executed = run_actions(api, &guard, &actions, |lease| {
            Ok(source.next_with_lease(lease, None)?.meta)
        })?;
        Ok(json!(executed))
    })?;

    let mut out = json!({
        "mode": "direct_input",
        "target": args["target"],
        "window_size": t.size,
        "count": actions.len(),
        "results": results,
        "elapsed_us": start.elapsed().as_micros(),
        "rewards_verified": false
    });
    if args["include_image"] == true {
        let mut shot_args = json!({"target": args["target"]});
        if args["full_resolution"] == true {
            shot_args["full_resolution"] = json!(true);
        }
        let shot = crate::vision::capture(api, t, &shot_args)?;
        if let Some(image) = shot.get("image") {
            out["image"] = image.clone();
        }
        out["capture"] = json!({
            "captured_at_ms": shot["captured_at_ms"],
            "image_size": shot["image_size"],
            "image_digest": shot["image_digest"]
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    struct MockBackend {
        calls: RefCell<Vec<Value>>,
        fail_action: Option<&'static str>,
    }

    impl Backend for MockBackend {
        fn call(&self, _name: &str, args: Value) -> Result<Value> {
            self.calls.borrow_mut().push(args.clone());
            let action = args["action"].as_str().unwrap_or_default();
            if self.fail_action == Some(action) {
                bail!("simulated {action} failure");
            }
            Ok(json!({
                "channelId": args["channel_id"],
                "sessionGeneration": args["session_generation"],
                "action": action,
                "leaseId": args.get("lease_id").cloned().unwrap_or_else(|| json!("lease-1"))
            }))
        }
    }

    fn fresh_meta() -> Value {
        json!({
            "capturedAtMs": SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis(),
            "channelId": "ch1",
            "sessionGeneration": "gen1",
            "windowBinding": "bind1",
            "frameSeq": 1
        })
    }

    #[test]
    fn direct_actions_parse_and_validate_bounds() {
        let parsed = parse_actions(
            &json!({"actions":[
                {"type":"click","x":10,"y":20,"button":"right","hold_ms":80},
                {"type":"move","x":30,"y":40},
                {"type":"drag","from":[1,2],"to":[50,60],"steps":2},
                {"type":"key","key":"esc","hold_ms":20},
                {"type":"wait","ms":5}
            ]}),
            [100, 100],
        )
        .unwrap();
        assert_eq!(parsed.len(), 5);
        assert!(
            parse_actions(
                &json!({"action":{"type":"click","x":100,"y":0}}),
                [100, 100]
            )
            .is_err()
        );
        assert!(
            parse_actions(
                &json!({"action":{"type":"raw","action":"hide"}}),
                [100, 100]
            )
            .is_err()
        );
        assert!(
            parse_actions(
                &json!({"action":{"type":"click","x":1,"y":1,"button":"right","atomic":true}}),
                [100, 100]
            )
            .is_err()
        );
    }

    #[test]
    fn direct_input_executes_batch_and_closes_lease() {
        let dir = tempfile::tempdir().unwrap();
        let guard = dir.path().join("input.pending");
        let mock = MockBackend {
            calls: RefCell::new(vec![]),
            fail_action: None,
        };
        let actions = parse_actions(
            &json!({"actions":[
                {"type":"click","x":5,"y":6,"hold_ms":1},
                {"type":"key","key":"enter","hold_ms":1},
                {"type":"drag","from":[1,1],"to":[9,9],"steps":2,"hold_ms":1}
            ]}),
            [100, 100],
        )
        .unwrap();
        let out = run_actions(&mock, &guard, &actions, |_| Ok(fresh_meta())).unwrap();
        assert_eq!(out.len(), 3);
        assert!(!guard.exists());
        let names: Vec<_> = mock
            .calls
            .borrow()
            .iter()
            .map(|c| c["action"].as_str().unwrap().to_owned())
            .collect();
        assert_eq!(
            names,
            vec![
                "acquire",
                "mouse_down",
                "mouse_up",
                "key_down",
                "key_up",
                "move",
                "mouse_down",
                "move",
                "move",
                "mouse_up",
                "close"
            ]
        );
    }

    #[test]
    fn direct_input_releases_key_and_closes_lease_on_error() {
        let dir = tempfile::tempdir().unwrap();
        let guard = dir.path().join("input.pending");
        let mock = MockBackend {
            calls: RefCell::new(vec![]),
            fail_action: Some("key_down"),
        };
        let actions = parse_actions(
            &json!({"action":{"type":"key","key":"space","hold_ms":1}}),
            [100, 100],
        )
        .unwrap();
        assert!(run_actions(&mock, &guard, &actions, |_| Ok(fresh_meta())).is_err());
        assert!(guard.exists());
        let names: Vec<_> = mock
            .calls
            .borrow()
            .iter()
            .map(|c| c["action"].as_str().unwrap().to_owned())
            .collect();
        assert_eq!(names, vec!["acquire", "key_down", "key_up", "close"]);
    }
}
