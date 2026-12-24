//! Full-access direct window input executed exclusively through Yomori's isolated session backend.
use super::*;
use anyhow::bail;

#[derive(Debug, Clone)]
pub(crate) enum DirectAction {
    Click {
        point: [u32; 2],
        button: String,
        hold_ms: u64,
        pre_hover_ms: u64,
        preposition: bool,
        atomic: bool,
        double: bool,
    },
    Move {
        point: [u32; 2],
    },
    MoveRelative {
        dx: i32,
        dy: i32,
        steps: Option<u32>,
        step_delay_ms: Option<u64>,
        button: Option<String>,
    },
    Drag {
        from: [u32; 2],
        to: [u32; 2],
        button: String,
        hold_ms: u64,
        steps: u32,
    },
    Wheel {
        point: [u32; 2],
        delta: i64,
    },
    Key {
        key: String,
        hold_ms: u64,
    },
    Chord {
        keys: Vec<String>,
        hold_ms: u64,
    },
    Type {
        text: String,
    },
    Wait {
        ms: u64,
    },
    Raw {
        action: String,
        params: serde_json::Map<String, Value>,
    },
}

fn parse_coord(item: &Value, field: &str, label: &str) -> Result<u32> {
    let raw = item[field]
        .as_u64()
        .with_context(|| format!("{label}.{field} required"))?;
    u32::try_from(raw).with_context(|| format!("{label}.{field} out of u32 range"))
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
                let x = parse_coord(item, "x", "click")?;
                let y = parse_coord(item, "y", "click")?;
                let point = check_point([x, y], size)?;
                let button = parse_button(item.get("button").and_then(Value::as_str))?;
                let hold_ms = parse_hold(item.get("hold_ms").and_then(Value::as_u64))?;
                let pre_hover_ms = match item.get("pre_hover_ms") {
                    None | Some(Value::Null) => 0u64,
                    Some(v) => {
                        let ms = v
                            .as_u64()
                            .context("click.pre_hover_ms must be an integer")?;
                        ensure!(ms <= 500, "click.pre_hover_ms must be 0..=500");
                        ms
                    }
                };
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
                    pre_hover_ms,
                    preposition,
                    atomic,
                    double,
                });
            }
            "move" => {
                let x = parse_coord(item, "x", "move")?;
                let y = parse_coord(item, "y", "move")?;
                out.push(DirectAction::Move {
                    point: check_point([x, y], size)?,
                });
            }
            "move_relative" => {
                let parse_delta = |field: &str| -> Result<Option<i32>> {
                    match item.get(field) {
                        None | Some(Value::Null) => Ok(None),
                        Some(v) => {
                            let raw = v.as_i64().with_context(|| {
                                format!("move_relative.{field} must be an integer")
                            })?;
                            ensure!(
                                (-20_000..=20_000).contains(&raw),
                                "move_relative.{field} must be -20000..=20000"
                            );
                            Ok(Some(raw as i32))
                        }
                    }
                };
                let dx_opt = parse_delta("dx")?;
                let dy_opt = parse_delta("dy")?;
                ensure!(
                    dx_opt.is_some() || dy_opt.is_some(),
                    "move_relative requires dx or dy"
                );
                let dx = dx_opt.unwrap_or(0);
                let dy = dy_opt.unwrap_or(0);
                ensure!(
                    dx != 0 || dy != 0,
                    "move_relative requires non-zero dx or dy"
                );
                let steps = match item.get("steps") {
                    None | Some(Value::Null) => None,
                    Some(v) => {
                        let raw = v
                            .as_u64()
                            .context("move_relative.steps must be an integer")?;
                        ensure!(
                            (1..=100).contains(&raw),
                            "move_relative.steps must be 1..=100"
                        );
                        Some(raw as u32)
                    }
                };
                let step_delay_ms = match item.get("step_delay_ms") {
                    None | Some(Value::Null) => None,
                    Some(v) => {
                        let raw = v
                            .as_u64()
                            .context("move_relative.step_delay_ms must be an integer")?;
                        ensure!(raw <= 200, "move_relative.step_delay_ms must be 0..=200");
                        Some(raw)
                    }
                };
                let eff_steps = u64::from(steps.unwrap_or(1));
                let eff_delay = step_delay_ms.unwrap_or(if eff_steps > 1 { 8 } else { 0 });
                ensure!(
                    eff_steps.saturating_sub(1).saturating_mul(eff_delay) <= 6000,
                    "move_relative total step delay must be <= 6000ms"
                );
                let button = match item.get("button") {
                    None | Some(Value::Null) => None,
                    Some(v) => {
                        let btn = v
                            .as_str()
                            .context("move_relative.button must be a string")?;
                        ensure!(
                            matches!(btn, "left" | "right" | "middle"),
                            "move_relative.button must be left, right, or middle"
                        );
                        Some(btn.to_owned())
                    }
                };
                out.push(DirectAction::MoveRelative {
                    dx,
                    dy,
                    steps,
                    step_delay_ms,
                    button,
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
            "wheel" => {
                let x = parse_coord(item, "x", "wheel")?;
                let y = parse_coord(item, "y", "wheel")?;
                let delta = item["delta"].as_i64().context("wheel.delta required")?;
                ensure!(
                    (-24..=24).contains(&delta) && delta != 0,
                    "wheel.delta must be -24..=24 and non-zero"
                );
                out.push(DirectAction::Wheel {
                    point: check_point([x, y], size)?,
                    delta,
                });
            }
            "key" => {
                let key = item["key"].as_str().context("key.key required")?;
                ensure!(
                    (1..=32).contains(&key.len())
                        && key
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'+')),
                    "invalid key name"
                );
                let hold_ms = parse_hold(item.get("hold_ms").and_then(Value::as_u64))?;
                out.push(DirectAction::Key {
                    key: key.to_owned(),
                    hold_ms,
                });
            }
            "chord" => {
                let arr = item["keys"]
                    .as_array()
                    .context("chord.keys array required")?;
                ensure!(
                    (2..=4).contains(&arr.len()),
                    "chord.keys must have 2..=4 keys"
                );
                let mut keys = Vec::with_capacity(arr.len());
                for kv in arr {
                    let k = kv.as_str().context("chord.keys entries must be strings")?;
                    ensure!(
                        (1..=32).contains(&k.len())
                            && k.bytes()
                                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-')),
                        "invalid chord key name"
                    );
                    ensure!(
                        !keys
                            .iter()
                            .any(|prev: &String| prev.eq_ignore_ascii_case(k)),
                        "duplicate key in chord.keys"
                    );
                    keys.push(k.to_owned());
                }
                let hold_ms = parse_hold(item.get("hold_ms").and_then(Value::as_u64))?;
                out.push(DirectAction::Chord { keys, hold_ms });
            }
            "type" => {
                let text = item["text"].as_str().context("type.text required")?;
                ensure!(
                    !text.is_empty() && text.chars().count() <= 2000,
                    "type.text must be 1..=2000 chars"
                );
                out.push(DirectAction::Type {
                    text: text.to_owned(),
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
                    pre_hover_ms,
                    preposition,
                    atomic,
                    double,
                } => {
                    let count = if *double { 2 } else { 1 };
                    let mut receipts = vec![];
                    for i in 0..count {
                        if *preposition || *atomic || *pre_hover_ms > 0 {
                            input.position(&meta, *point, *atomic)?;
                            if *pre_hover_ms > 0 {
                                std::thread::sleep(Duration::from_millis(*pre_hover_ms));
                            }
                        }
                        if *atomic {
                            input.uncertain = true;
                            let r = send(
                                api,
                                &meta,
                                "click",
                                json!({"lease_id":lease_id,"button":"left","x":point[0],"y":point[1],"hold_ms":hold_ms}),
                            )?;
                            input.uncertain = false;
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
                DirectAction::MoveRelative { .. } => {
                    bail!(
                        "move_relative action requires Yomori v2 yomori_input protocol (Yomori 3.2.20+)"
                    );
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
                DirectAction::Wheel { .. } | DirectAction::Type { .. } => {
                    bail!("wheel and type actions require Yomori v2 yomori_input protocol");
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
                DirectAction::Chord { keys, hold_ms } => {
                    input.uncertain = true;
                    let mut pressed: Vec<&str> = Vec::with_capacity(keys.len());
                    let mut down_err = None;
                    for key in keys {
                        let payload = json!({"lease_id": lease_id, "key": key});
                        match send(api, &meta, "key_down", payload) {
                            Ok(_) => pressed.push(key.as_str()),
                            Err(e) => {
                                down_err = Some(e);
                                break;
                            }
                        }
                    }
                    if down_err.is_none() {
                        std::thread::sleep(Duration::from_millis(*hold_ms));
                    }
                    let mut up_err = None;
                    for key in pressed.into_iter().rev() {
                        let payload = json!({"lease_id": lease_id, "key": key});
                        if let Err(e) = send(api, &meta, "key_up", payload)
                            && up_err.is_none()
                        {
                            up_err = Some(e);
                        }
                    }
                    if let Some(e) = down_err {
                        return Err(e);
                    }
                    if let Some(e) = up_err {
                        return Err(e);
                    }
                    input.uncertain = false;
                    results.push(json!({"type":"chord","keys":keys,"hold_ms":hold_ms,"ok":true}));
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
                    input.uncertain = true;
                    let reply = send(api, &meta, action, payload)?;
                    input.uncertain = false;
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

pub(crate) fn run_actions_v2<B: Backend>(
    api: &B,
    guard: &Path,
    channel_id: &str,
    origin: [u32; 2],
    has_stop: bool,
    native_keys_chord: bool,
    actions: &[DirectAction],
) -> Result<Vec<Value>> {
    let mut results = Vec::with_capacity(actions.len());
    let dispatch = |payload: Value| -> Result<Value> {
        let marker = File::create_new(guard)?;
        let sync = marker.sync_all();
        drop(marker);
        if let Err(e) = sync {
            let _ = fs::remove_file(guard);
            return Err(e.into());
        }
        match api.call("yomori_input", payload) {
            Ok(reply) => {
                let _ = fs::remove_file(guard);
                Ok(reply)
            }
            Err(err) => {
                if has_stop {
                    let _ = api.call(
                        "yomori_stop",
                        json!({"channel":channel_id,"stop_queue":false}),
                    );
                }
                Err(err)
            }
        }
    };

    for action in actions {
        match action {
            DirectAction::Click {
                point,
                button,
                hold_ms,
                pre_hover_ms,
                preposition,
                atomic,
                double,
            } => {
                let dx = origin[0].saturating_add(point[0]);
                let dy = origin[1].saturating_add(point[1]);
                let mut receipts = vec![];
                if *preposition || *pre_hover_ms > 0 {
                    let r = dispatch(json!({
                        "action": "move",
                        "channel": channel_id,
                        "x": dx,
                        "y": dy
                    }))?;
                    receipts.push(r);
                    if *pre_hover_ms > 0 {
                        std::thread::sleep(Duration::from_millis(*pre_hover_ms));
                    }
                }
                let kind = if *double { "double_click" } else { "click" };
                let r = dispatch(json!({
                    "action": kind,
                    "channel": channel_id,
                    "button": button,
                    "x": dx,
                    "y": dy,
                    "hold_ms": hold_ms
                }))?;
                receipts.push(r);
                results.push(json!({
                    "type": "click",
                    "point": point,
                    "desktop_point": [dx, dy],
                    "button": button,
                    "double": double,
                    "atomic": atomic,
                    "receipts": receipts,
                    "ok": true
                }));
            }
            DirectAction::Move { point } => {
                let dx = origin[0].saturating_add(point[0]);
                let dy = origin[1].saturating_add(point[1]);
                let reply = dispatch(json!({
                    "action": "move",
                    "channel": channel_id,
                    "x": dx,
                    "y": dy
                }))?;
                results.push(json!({"type":"move","point":point,"desktop_point":[dx,dy],"reply":reply,"ok":true}));
            }
            DirectAction::MoveRelative {
                dx,
                dy,
                steps,
                step_delay_ms,
                button,
            } => {
                let mut payload = json!({
                    "action": "move_relative",
                    "channel": channel_id,
                    "dx": dx,
                    "dy": dy
                });
                if let Some(s) = steps {
                    payload["steps"] = json!(s);
                }
                if let Some(d) = step_delay_ms {
                    payload["step_delay_ms"] = json!(d);
                }
                if let Some(b) = button {
                    payload["button"] = json!(b);
                }
                let reply = dispatch(payload)?;
                let mut entry = json!({
                    "type": "move_relative",
                    "dx": dx,
                    "dy": dy,
                    "reply": reply,
                    "ok": true
                });
                if let Some(s) = steps {
                    entry["steps"] = json!(s);
                }
                if let Some(d) = step_delay_ms {
                    entry["step_delay_ms"] = json!(d);
                }
                if let Some(b) = button {
                    entry["button"] = json!(b);
                }
                results.push(entry);
            }
            DirectAction::Drag {
                from,
                to,
                button,
                hold_ms,
                steps,
            } => {
                let sx = origin[0].saturating_add(from[0]);
                let sy = origin[1].saturating_add(from[1]);
                let ex = origin[0].saturating_add(to[0]);
                let ey = origin[1].saturating_add(to[1]);
                let reply = dispatch(json!({
                    "action": "drag",
                    "channel": channel_id,
                    "button": button,
                    "x": sx,
                    "y": sy,
                    "end_x": ex,
                    "end_y": ey,
                    "hold_ms": hold_ms
                }))?;
                results.push(json!({
                    "type": "drag",
                    "from": from,
                    "to": to,
                    "button": button,
                    "steps": steps,
                    "reply": reply,
                    "ok": true
                }));
            }
            DirectAction::Wheel { point, delta } => {
                let dx = origin[0].saturating_add(point[0]);
                let dy = origin[1].saturating_add(point[1]);
                let reply = dispatch(json!({
                    "action": "wheel",
                    "channel": channel_id,
                    "x": dx,
                    "y": dy,
                    "delta": delta
                }))?;
                results.push(
                    json!({"type":"wheel","point":point,"delta":delta,"reply":reply,"ok":true}),
                );
            }
            DirectAction::Key { key, hold_ms } => {
                let mapped = normalize_key_v2(key);
                let reply = dispatch(json!({
                    "action": "key",
                    "channel": channel_id,
                    "key": mapped,
                    "hold_ms": hold_ms
                }))?;
                results.push(
                    json!({"type":"key","key":mapped,"hold_ms":hold_ms,"reply":reply,"ok":true}),
                );
            }
            DirectAction::Chord { keys, hold_ms } => {
                let mapped: Vec<String> = keys.iter().map(|k| normalize_key_v2(k)).collect();
                let joined = mapped.join("+");
                let payload = if native_keys_chord {
                    json!({
                        "action": "key",
                        "channel": channel_id,
                        "keys": mapped,
                        "hold_ms": hold_ms
                    })
                } else {
                    json!({
                        "action": "key",
                        "channel": channel_id,
                        "key": joined,
                        "hold_ms": hold_ms
                    })
                };
                let reply = dispatch(payload)?;
                results.push(json!({
                    "type": "chord",
                    "keys": keys,
                    "combo": joined,
                    "hold_ms": hold_ms,
                    "reply": reply,
                    "ok": true
                }));
            }
            DirectAction::Type { text } => {
                let reply = dispatch(json!({
                    "action": "type",
                    "channel": channel_id,
                    "text": text
                }))?;
                results.push(
                    json!({"type":"type","len":text.chars().count(),"reply":reply,"ok":true}),
                );
            }
            DirectAction::Wait { ms } => {
                std::thread::sleep(Duration::from_millis(*ms));
                results.push(json!({"type":"wait","ms":ms,"ok":true}));
            }
            DirectAction::Raw { action, params } => {
                let mut payload = Value::Object(params.clone());
                payload["action"] = json!(action);
                if payload.get("channel").is_none() {
                    payload["channel"] = json!(channel_id);
                }
                let reply = dispatch(payload)?;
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
}

fn parse_activate_settle_ms(args: &Value) -> Result<u64> {
    match args.get("activate_settle_ms") {
        None | Some(Value::Null) => Ok(60),
        Some(v) => {
            let ms = v
                .as_u64()
                .context("activate_settle_ms must be an integer")?;
            ensure!(ms <= 500, "activate_settle_ms must be 0..=500");
            Ok(ms)
        }
    }
}

fn should_settle_after_activate(reply: &Result<Value>) -> bool {
    match reply {
        Ok(v) => !(v["status"] == "already_foreground" || v["dispatched"] == false),
        Err(_) => false,
    }
}

pub(super) fn execute(root: &Path, api: &Local, t: &Target, args: &Value) -> Result<Value> {
    ensure!(
        crate::repair::is_full_access_in(root)?,
        "full access mode required; enable it in Settings or run `savemyliver access-mode full`"
    );
    let stop = root.join("STOP");
    ensure!(!stop.try_exists()?, "stopped");

    let actions = parse_actions(args, t.size)?;
    let activate_settle_ms = parse_activate_settle_ms(args)?;
    let auto_connect = args.get("auto_connect").is_none_or(|v| v == true);
    let allow_busy_queue = args.get("allow_busy_queue").is_none_or(|v| v == true);
    if auto_connect {
        crate::channel::prepare_mode(api, &t.channel_id, true)?;
    }
    channel_ready(api, &t.channel_id, !allow_busy_queue, true)?;

    let _lock = dispatch_lock_for(root, Some(&t.channel_id))?;
    let guard = clear_or_reject_pending(root, &t.channel_id, args["force"] == true)?;

    let proto = api.protocol()?;
    let start = Instant::now();
    let (protocol_name, results) = if proto.window_input_v1 {
        let area = [0, 0, t.size[0].min(16), t.size[1].min(16)];
        let executed = frames::with_source(api, t, true, area, |source| {
            let out = run_actions(api, &guard, &actions, |lease| {
                Ok(source.next_with_lease(lease, None)?.meta)
            })?;
            Ok(json!(out))
        })?;
        ("v1_lease", executed)
    } else if proto.input_v2 {
        if actions
            .iter()
            .any(|a| matches!(a, DirectAction::MoveRelative { .. }))
        {
            ensure!(
                proto.move_relative_v2,
                "Yomori controller does not expose yomori_input(action=\"move_relative\"); update Yomori to 3.2.20+"
            );
        }
        if proto.window_v2
            && let Some(exe) = t.process_exe.as_deref()
        {
            let reply = api.activate_window(&t.channel_id, exe, t.window_ref.as_deref());
            if activate_settle_ms > 0 && should_settle_after_activate(&reply) {
                std::thread::sleep(Duration::from_millis(activate_settle_ms));
            }
            reply?;
        }
        let executed = run_actions_v2(
            api,
            &guard,
            &t.channel_id,
            t.client_origin,
            proto.stop_v2,
            proto.input_keys_v2,
            &actions,
        )?;
        ("v2_stateless", json!(executed))
    } else {
        bail!("Yomori controller exposes neither yomori_window_input nor yomori_input");
    };

    let mut out = json!({
        "mode": "direct_input",
        "input_protocol": protocol_name,
        "target": t.alias,
        "channel_id": t.channel_id,
        "process_exe": t.process_exe,
        "window_size": t.size,
        "client_origin": t.client_origin,
        "count": actions.len(),
        "results": results,
        "elapsed_us": start.elapsed().as_micros(),
        "rewards_verified": false
    });
    if args["include_image"] == true {
        let shot_args = crate::vision::forward_image_args(args);
        let shot =
            after_input(api, t).and_then(|fresh| crate::vision::capture(api, &fresh, &shot_args));
        let shot = match shot {
            Ok(shot) => shot,
            Err(error) => {
                capture_handoff(&mut out, error);
                return Ok(out);
            }
        };
        if let Some(image) = shot.get("image") {
            out["image"] = image.clone();
        }
        out["capture"] = json!({
            "transport": shot["transport"],
            "captured_at_ms": shot["captured_at_ms"],
            "image_size": shot["image_size"],
            "format": shot["format"],
            "mean_luma": shot["mean_luma"],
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
            let mut reply = json!({
                "channelId": args["channel_id"],
                "sessionGeneration": args["session_generation"],
                "action": action,
                "leaseId": args.get("lease_id").cloned().unwrap_or_else(|| json!("lease-1"))
            });
            if action == "move" {
                reply["position_verified"] = json!(true);
                reply["requested_position"] = json!([args["x"], args["y"]]);
                reply["actual_position"] = json!([args["x"], args["y"]]);
            }
            Ok(reply)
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
        // Must reject u64 coordinates above u32::MAX rather than wrapping modulo 2^32.
        assert!(
            parse_actions(
                &json!({"action":{"type":"click","x":4_294_967_297_u64,"y":1}}),
                [100, 100]
            )
            .is_err()
        );
        assert!(
            parse_actions(
                &json!({"action":{"type":"move","x":4_294_967_297_u64,"y":1}}),
                [100, 100]
            )
            .is_err()
        );
        assert!(
            parse_actions(
                &json!({"action":{"type":"wheel","x":4_294_967_297_u64,"y":1,"delta":1}}),
                [100, 100]
            )
            .is_err()
        );
    }

    #[test]
    fn v1_atomic_click_and_raw_preserve_guard_on_failure() {
        let dir = tempfile::tempdir().unwrap();
        let guard = dir.path().join("input.pending");
        let mock = MockBackend {
            calls: RefCell::new(vec![]),
            fail_action: Some("click"),
        };
        let atomic = parse_actions(
            &json!({"action":{"type":"click","x":5,"y":5,"atomic":true,"hold_ms":1}}),
            [100, 100],
        )
        .unwrap();
        assert!(run_actions(&mock, &guard, &atomic, |_| Ok(fresh_meta())).is_err());
        assert!(
            mock.calls.borrow().iter().any(|c| c["action"] == "click"),
            "test must reach click RPC"
        );
        assert!(
            guard.exists(),
            "atomic click failure must preserve input.pending"
        );
        fs::remove_file(&guard).unwrap();

        let raw_mock = MockBackend {
            calls: RefCell::new(vec![]),
            fail_action: Some("custom_ping"),
        };
        let raw = parse_actions(
            &json!({"action":{"type":"raw","action":"custom_ping"}}),
            [100, 100],
        )
        .unwrap();
        assert!(run_actions(&raw_mock, &guard, &raw, |_| Ok(fresh_meta())).is_err());
        assert!(
            guard.exists(),
            "raw input failure must preserve input.pending"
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

    #[test]
    fn direct_input_v2_translates_origin_and_stops_on_error() {
        struct V2Mock {
            calls: RefCell<Vec<(String, Value)>>,
            fail_on: Option<&'static str>,
        }
        impl Backend for V2Mock {
            fn call(&self, name: &str, args: Value) -> Result<Value> {
                self.calls
                    .borrow_mut()
                    .push((name.to_owned(), args.clone()));
                if self.fail_on == args["action"].as_str() {
                    bail!("simulated v2 failure");
                }
                Ok(json!({"dispatched": true, "executedAtMs": 12345}))
            }
        }
        let dir = tempfile::tempdir().unwrap();
        let guard = dir.path().join("input.pending");
        let mock = V2Mock {
            calls: RefCell::new(vec![]),
            fail_on: None,
        };
        let actions = parse_actions(
            &json!({"actions":[
                {"type":"click","x":10,"y":20,"double":true},
                {"type":"wheel","x":5,"y":6,"delta":-3},
                {"type":"key","key":"alt+f4"},
                {"type":"type","text":"hi"}
            ]}),
            [200, 200],
        )
        .unwrap();
        let out = run_actions_v2(&mock, &guard, "ch1", [100, 50], true, false, &actions).unwrap();
        assert_eq!(out.len(), 4);
        assert!(!guard.exists());
        let calls = mock.calls.borrow();
        assert_eq!(calls[0].0, "yomori_input");
        assert_eq!(calls[0].1["action"], "double_click");
        assert_eq!(calls[0].1["x"], 110);
        assert_eq!(calls[0].1["y"], 70);
        assert_eq!(calls[1].1["action"], "wheel");
        assert_eq!(calls[1].1["delta"], -3);
        assert_eq!(calls[2].1["key"], "Alt+F4");
        assert_eq!(calls[3].1["action"], "type");

        let failing = V2Mock {
            calls: RefCell::new(vec![]),
            fail_on: Some("click"),
        };
        let err_actions =
            parse_actions(&json!({"action":{"type":"click","x":1,"y":1}}), [50, 50]).unwrap();
        assert!(
            run_actions_v2(&failing, &guard, "ch1", [0, 0], true, false, &err_actions).is_err()
        );
        assert!(guard.exists());
        let fcalls = failing.calls.borrow();
        assert_eq!(fcalls.len(), 2);
        assert_eq!(fcalls[1].0, "yomori_stop");
    }

    #[test]
    fn move_relative_parses_validates_and_omits_default_button_on_v2() {
        struct V2Mock {
            calls: RefCell<Vec<(String, Value)>>,
        }
        impl Backend for V2Mock {
            fn call(&self, name: &str, args: Value) -> Result<Value> {
                self.calls
                    .borrow_mut()
                    .push((name.to_owned(), args.clone()));
                Ok(json!({"dispatched": true, "executedAtMs": 456}))
            }
        }
        let parsed = parse_actions(
            &json!({"actions":[
                {"type":"move_relative","dx":180},
                {"type":"move_relative","dx":-120,"dy":45,"steps":10,"step_delay_ms":8,"button":"right"}
            ]}),
            [1920, 1080],
        )
        .unwrap();
        assert_eq!(parsed.len(), 2);

        // Invalid cases: zero displacement, missing dx/dy, out-of-range, excessive duration, bad button
        for bad in [
            json!({"action":{"type":"move_relative"}}),
            json!({"action":{"type":"move_relative","dx":0,"dy":0}}),
            json!({"action":{"type":"move_relative","dx":20001}}),
            json!({"action":{"type":"move_relative","dy":-20001}}),
            json!({"action":{"type":"move_relative","dx":"10"}}),
            json!({"action":{"type":"move_relative","dx":10,"steps":0}}),
            json!({"action":{"type":"move_relative","dx":10,"steps":101}}),
            json!({"action":{"type":"move_relative","dx":10,"step_delay_ms":201}}),
            json!({"action":{"type":"move_relative","dx":10,"steps":40,"step_delay_ms":200}}),
            json!({"action":{"type":"move_relative","dx":10,"button":"x1"}}),
        ] {
            assert!(
                parse_actions(&bad, [1920, 1080]).is_err(),
                "expected error for {bad}"
            );
        }

        let dir = tempfile::tempdir().unwrap();
        let guard = dir.path().join("input.pending");
        let mock = V2Mock {
            calls: RefCell::new(vec![]),
        };
        let out = run_actions_v2(&mock, &guard, "ch1", [100, 50], true, false, &parsed).unwrap();
        assert_eq!(out.len(), 2);
        assert!(!guard.exists());
        let calls = mock.calls.borrow();
        assert_eq!(calls[0].0, "yomori_input");
        assert_eq!(calls[0].1["action"], "move_relative");
        assert_eq!(calls[0].1["dx"], 180);
        assert_eq!(calls[0].1["dy"], 0);
        assert!(
            calls[0].1.get("button").is_none(),
            "button must be omitted when not specified"
        );
        assert!(calls[0].1.get("steps").is_none());
        assert_eq!(calls[1].1["dx"], -120);
        assert_eq!(calls[1].1["dy"], 45);
        assert_eq!(calls[1].1["steps"], 10);
        assert_eq!(calls[1].1["step_delay_ms"], 8);
        assert_eq!(calls[1].1["button"], "right");

        // v1 lease protocol must reject move_relative clearly
        let v1_mock = MockBackend {
            calls: RefCell::new(vec![]),
            fail_action: None,
        };
        let err = run_actions(&v1_mock, &guard, &parsed[..1], |_| Ok(fresh_meta())).unwrap_err();
        assert!(err.to_string().contains("move_relative"));
    }

    #[test]
    fn click_pre_hover_and_chord_dispatch_cleanly_on_v1_and_v2() {
        struct V2Mock {
            calls: RefCell<Vec<(String, Value)>>,
        }
        impl Backend for V2Mock {
            fn call(&self, name: &str, args: Value) -> Result<Value> {
                self.calls.borrow_mut().push((name.to_owned(), args));
                Ok(json!({"dispatched": true}))
            }
        }
        let actions = parse_actions(
            &json!({"actions":[
                {"type":"click","x":1705,"y":1020,"pre_hover_ms":10},
                {"type":"chord","keys":["W","D"],"hold_ms":20}
            ]}),
            [1920, 1080],
        )
        .unwrap();
        assert_eq!(actions.len(), 2);
        // Reject invalid pre_hover_ms and invalid chords
        assert!(
            parse_actions(
                &json!({"action":{"type":"click","x":10,"y":10,"pre_hover_ms":600}}),
                [1920, 1080]
            )
            .is_err()
        );
        assert!(
            parse_actions(
                &json!({"action":{"type":"chord","keys":["W"],"hold_ms":20}}),
                [1920, 1080]
            )
            .is_err()
        );
        assert!(
            parse_actions(
                &json!({"action":{"type":"chord","keys":["W","w"],"hold_ms":20}}),
                [1920, 1080]
            )
            .is_err()
        );

        let dir = tempfile::tempdir().unwrap();
        let guard = dir.path().join("input.pending");
        let v2 = V2Mock {
            calls: RefCell::new(vec![]),
        };
        let out_v2 = run_actions_v2(&v2, &guard, "ch1", [0, 0], true, false, &actions).unwrap();
        assert_eq!(out_v2.len(), 2);
        let calls_v2 = v2.calls.borrow();
        assert_eq!(calls_v2[0].1["action"], "move");
        assert_eq!(calls_v2[1].1["action"], "click");
        assert_eq!(calls_v2[2].1["action"], "key");
        assert_eq!(calls_v2[2].1["key"], "W+D");

        // Native keys[] chord path when Yomori advertises input_keys_v2
        let v2_native = V2Mock {
            calls: RefCell::new(vec![]),
        };
        let out_native =
            run_actions_v2(&v2_native, &guard, "ch1", [0, 0], true, true, &actions).unwrap();
        assert_eq!(out_native.len(), 2);
        let calls_native = v2_native.calls.borrow();
        assert_eq!(calls_native[2].1["action"], "key");
        assert_eq!(calls_native[2].1["keys"], json!(["W", "D"]));

        // activate_settle_ms parsing and focus-settle gating
        assert_eq!(parse_activate_settle_ms(&json!({})).unwrap(), 60);
        assert_eq!(
            parse_activate_settle_ms(&json!({"activate_settle_ms": 0})).unwrap(),
            0
        );
        assert_eq!(
            parse_activate_settle_ms(&json!({"activate_settle_ms": 120})).unwrap(),
            120
        );
        assert!(parse_activate_settle_ms(&json!({"activate_settle_ms": 501})).is_err());
        assert!(!should_settle_after_activate(&Ok(
            json!({"status": "already_foreground"})
        )));
        assert!(!should_settle_after_activate(&Ok(
            json!({"status": "foreground", "dispatched": false})
        )));
        assert!(should_settle_after_activate(&Ok(
            json!({"status": "activated"})
        )));
        assert!(should_settle_after_activate(&Ok(
            json!({"status": "foreground", "dispatched": true})
        )));
        assert!(!should_settle_after_activate(&Err(anyhow::anyhow!(
            "offline"
        ))));

        // v1 sends move before mouse_down, and key_down/key_up in reverse order for chord
        let v1 = MockBackend {
            calls: RefCell::new(vec![]),
            fail_action: None,
        };
        let out_v1 = run_actions(&v1, &guard, &actions, |_| Ok(fresh_meta())).unwrap();
        assert_eq!(out_v1.len(), 2);
        let seq: Vec<String> = v1
            .calls
            .borrow()
            .iter()
            .map(|c| {
                format!(
                    "{}:{}",
                    c["action"].as_str().unwrap_or(""),
                    c["key"].as_str().unwrap_or("")
                )
            })
            .collect();
        assert!(seq.contains(&"move:".to_owned()));
        let idx_down_w = seq.iter().position(|s| s == "key_down:W").unwrap();
        let idx_down_d = seq.iter().position(|s| s == "key_down:D").unwrap();
        let idx_up_d = seq.iter().position(|s| s == "key_up:D").unwrap();
        let idx_up_w = seq.iter().position(|s| s == "key_up:W").unwrap();
        assert!(idx_down_w < idx_down_d && idx_down_d < idx_up_d && idx_up_d < idx_up_w);
    }
}
