//! One guarded input session. v1 retains its lease through observation; v2 marks each command.
use super::{
    commands::{self, normalize_key_v2},
    lifecycle::check_activation,
};
use crate::{
    frames::{self, Frame, Target, Transport, fresh},
    queue,
    yomori::{Backend, Protocol},
};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    fs,
    path::Path,
    time::{Duration, Instant},
};

impl V2InputTarget {
    pub(super) fn bound(target: &Target, protocol: &Protocol) -> Self {
        Self {
            channel_id: target.channel_id.clone(),
            process_exe: target.process_exe.clone(),
            window_ref: target.window_ref.clone(),
            client_origin: target.client_origin,
            has_window_tool: protocol.window_v2,
            has_stop_tool: protocol.stop_v2,
            commands: protocol.input_commands,
            activated: false,
        }
    }
}

impl<B: Backend> Input<'_, B> {
    pub(super) fn ensure_hold_observation(&self, meta: &Value) -> Result<()> {
        let caps = send(self.api, meta, "capabilities", json!({}))?;
        ensure!(
            caps["observe_while_held"] == true
                && caps["release_on_disconnect"] == true
                && caps["hold_watchdog_ms"]
                    .as_u64()
                    .is_some_and(|n| (1..=1200).contains(&n)),
            "conditional release unavailable: need bounded held-frame observation and automatic release"
        );
        Ok(())
    }
}

pub(super) fn require_atomic(caps: &Value, transport: &Transport) -> Result<()> {
    let path = match transport {
        Transport::D3d11 => "yomori_frames:control",
        Transport::Png | Transport::Auto => "yomori_window_screenshot:gpu_control",
    };
    ensure!(
        caps["window_input_version"] == 2
            && caps["atomic_click"] == true
            && caps["pointer_feedback"] == true
            && caps["input_frame_sync"] == true
            && caps["max_hold_ms"].as_u64().is_some_and(|ms| ms >= 60)
            && caps["input_frame_paths"]
                .as_array()
                .is_some_and(|paths| paths.iter().any(|p| p == path)),
        "window input v2 unavailable for this capture path"
    );
    Ok(())
}
fn verified_position(r: &Value, point: [u32; 2]) -> bool {
    r["position_verified"] == true
        && r["requested_position"] == json!(point)
        && r["actual_position"] == json!(point)
}
pub(super) fn click_receipt(r: &Value, key: &str, point: [u32; 2], previous: u64) -> Result<u64> {
    let number = |k: &str| r[k].as_u64().context("missing click timing or sequence");
    let seq = number("input_sequence")?;
    let pressed = number("pressed_at_us")?;
    let released = number("released_at_us")?;
    let hold = number("hold_us")?;
    ensure!(
        r["leaseId"] == key
            && verified_position(r, point)
            && r["interrupted"] == false
            && r["clock"] == "qpc_100ns"
            && seq > previous
            && pressed > 0
            && released > pressed
            && number("released_at_100ns")? / 10 == released
            && hold > 0
            && (released - pressed).abs_diff(hold) <= 1,
        "uncertain atomic click; verify delivery and release"
    );
    crate::exploration_evidence::receipt("atomic", r);
    Ok(seq)
}
pub(super) fn send(api: &impl Backend, m: &Value, action: &str, extra: Value) -> Result<Value> {
    let mut arg = extra;
    arg["action"] = json!(action);
    arg["channel_id"] = m["channelId"].clone();
    arg["session_generation"] = m["sessionGeneration"].clone();
    if matches!(
        action,
        "acquire" | "renew" | "move" | "click" | "mouse_down" | "key_down"
    ) {
        if action != "acquire" {
            fresh(m)?;
        }
        arg["window_binding"] = m["windowBinding"].clone();
        arg["frame_seq"] = m["frameSeq"].clone();
    }
    let expected = arg["lease_id"].clone();
    let released_control =
        if crate::exploration_evidence::active() && matches!(action, "key_up" | "mouse_up") {
            arg[if action == "key_up" { "key" } else { "button" }].clone()
        } else {
            Value::Null
        };
    crate::exploration_evidence::request(&arg, false)?;
    let r = api.call("yomori_window_input", arg)?;
    ensure!(
        expected.is_null() || r["leaseId"].is_null() || r["leaseId"] == expected,
        "uncertain delivery: lease mismatch"
    );
    ensure!(
        r["channelId"] == m["channelId"]
            && r["sessionGeneration"] == m["sessionGeneration"]
            && r["action"] == action,
        "uncertain delivery"
    );
    if crate::exploration_evidence::active() {
        ensure!(
            r["ok"] != false
                && r["success"] != false
                && r["error"].is_null()
                && r["dispatched"] != false,
            "unconfirmed input"
        );
        ensure!(
            expected.is_null() || r["leaseId"] == expected,
            "lease identity unconfirmed"
        );
        crate::exploration_evidence::lease_receipt(action, &released_control, &r)?;
    }
    Ok(r)
}
// Keep the press visible across input polls, never delay cleanup on an uncertain down.
fn hold_press(down: &Result<Value>) {
    if down.is_ok() {
        std::thread::sleep(Duration::from_millis(60));
    }
}

// Closing a Yomori lease advances the input epoch and invalidates the frame source.
// Release each press before observing, but keep the lease until the last observation.
pub(super) struct Input<'a, B> {
    pub(super) api: &'a B,
    guard: &'a Path,
    pub(super) lease: Option<(String, Value, Instant)>,
    pub(super) uncertain: bool,
    pub(super) last_click: Option<u64>,
    pub(super) fence: Option<u64>,
    pub(super) v2: Option<V2InputTarget>,
}

#[derive(Clone, Debug)]
pub(super) struct V2InputTarget {
    channel_id: String,
    process_exe: Option<String>,
    window_ref: Option<String>,
    client_origin: [u32; 2],
    has_window_tool: bool,
    has_stop_tool: bool,
    commands: bool,
    activated: bool,
}

impl<B: Backend> Input<'_, B> {
    pub(super) fn frame(&mut self, source: &mut frames::Source) -> Result<Frame> {
        let f = source.next_with_lease(self.lease.as_ref().map(|l| l.0.as_str()), self.fence)?;
        if self.v2.is_none()
            && let Some((key, _, since)) = &mut self.lease
            && since.elapsed() >= Duration::from_secs(2)
        {
            let now = Instant::now();
            send(self.api, &f.meta, "renew", json!({"lease_id":key}))?;
            *since = now;
        }
        Ok(f)
    }
    fn ensure_v2_window(&mut self) -> Result<()> {
        if let Some(v2) = &mut self.v2
            && !v2.activated
            && v2.has_window_tool
            && let Some(exe) = v2.process_exe.as_deref()
        {
            let mut req = json!({"action":"activate","channel":v2.channel_id,"process_exe":exe});
            if let Some(wref) = v2.window_ref.as_deref() {
                req["window_ref"] = json!(wref);
            }
            check_activation(&self.api.call("yomori_window", req)?)?;
            v2.activated = true;
        }
        Ok(())
    }
    fn v2_dispatch(&mut self, payload: Value) -> Result<Value> {
        self.ensure_v2_window()?;
        let Some(v2) = self.v2.clone() else {
            anyhow::bail!("missing v2 target");
        };
        let request = commands::Request::prepare(
            v2.commands,
            &v2.channel_id,
            v2.process_exe.as_deref(),
            v2.window_ref.as_deref(),
            v2.client_origin,
            &payload,
        )?;
        crate::exploration_evidence::request(&payload, true)?;
        request.mark(self.guard)?;
        self.uncertain = true;
        let res = request.send(self.api);
        match res {
            Ok(reply) => {
                self.uncertain = false;
                let _ = fs::remove_file(self.guard);
                Ok(reply)
            }
            Err(err) => {
                if commands::settled_failure(&err) {
                    self.uncertain = false;
                    fs::remove_file(self.guard)?;
                } else if v2.has_stop_tool {
                    let _ = self.api.call(
                        "yomori_stop",
                        json!({"channel":v2.channel_id,"stop_queue":false}),
                    );
                }
                Err(err)
            }
        }
    }
    pub(super) fn acquire(&mut self, m: &Value) -> Result<()> {
        if self.v2.is_some() {
            fresh(m)?;
            return Ok(());
        }
        if self.lease.is_none() {
            let mut record = json!({"format":2,"kind":"lease","channel_id":m["channelId"]});
            if m["sessionGeneration"].is_u64()
                || m["sessionGeneration"].as_str().is_some_and(queue::token)
            {
                record["session_generation"] = m["sessionGeneration"].clone();
            }
            crate::dispatch::record_pending(self.guard, record)?;
            // Before the first RPC, a local failure cannot imply uncertain delivery.
            let ready = fresh(m);
            if let Err(error) = ready {
                fs::remove_file(self.guard)?;
                return Err(error);
            }
            let now = Instant::now();
            let acquired = send(self.api, m, "acquire", json!({}))?;
            let key = acquired["leaseId"]
                .as_str()
                .filter(|s| !s.is_empty())
                .context("missing lease")?;
            self.lease = Some((key.to_owned(), m.clone(), now));
        }
        Ok(())
    }
    pub(super) fn tap(&mut self, m: &Value, name: &str) -> Result<()> {
        if let Some(v2) = &self.v2 {
            fresh(m)?;
            let channel = v2.channel_id.clone();
            self.v2_dispatch(json!({
                "action": "key",
                "channel": channel,
                "key": normalize_key_v2(name),
                "hold_ms": 60
            }))?;
            return Ok(());
        }
        let (key, _, _) = self.lease.as_ref().context("missing lease")?;
        let args = json!({"lease_id":key,"key":name});
        self.uncertain = true;
        let down = send(self.api, m, "key_down", args.clone());
        hold_press(&down);
        let up = send(self.api, m, "key_up", args);
        down?;
        up?;
        self.uncertain = false;
        Ok(())
    }
    pub(super) fn position(&mut self, m: &Value, [x, y]: [u32; 2], atomic: bool) -> Result<()> {
        if let Some(v2) = &self.v2 {
            fresh(m)?;
            let dx = v2.client_origin[0].saturating_add(x);
            let dy = v2.client_origin[1].saturating_add(y);
            let channel = v2.channel_id.clone();
            self.v2_dispatch(json!({
                "action": "move",
                "channel": channel,
                "x": dx,
                "y": dy
            }))?;
            return Ok(());
        }
        let (key, _, _) = self.lease.as_ref().context("missing lease")?;
        self.uncertain = true;
        let r = send(self.api, m, "move", json!({"lease_id":key,"x":x,"y":y}))?;
        if atomic {
            ensure!(r["leaseId"] == *key, "unconfirmed move lease");
            self.uncertain = false;
            ensure!(
                verified_position(&r, [x, y]),
                "pointer not at requested position; no click"
            );
        }
        self.uncertain = false;
        Ok(())
    }
    pub(super) fn atomic(&mut self, m: &Value, point: [u32; 2]) -> Result<Value> {
        if let Some(v2) = &self.v2 {
            fresh(m)?;
            let dx = v2.client_origin[0].saturating_add(point[0]);
            let dy = v2.client_origin[1].saturating_add(point[1]);
            let channel = v2.channel_id.clone();
            let protocol = if v2.commands {
                "commands"
            } else {
                "v2_stateless"
            };
            let r = self.v2_dispatch(json!({
                "action": "click",
                "channel": channel,
                "button": "left",
                "x": dx,
                "y": dy,
                "hold_ms": 60
            }))?;
            return Ok(json!({
                "protocol": protocol,
                "dispatched": r["dispatched"],
                "executed_at_ms": r["executedAtMs"],
                "desktop_point": [dx, dy]
            }));
        }
        let (key, _, _) = self.lease.as_ref().context("missing lease")?;
        self.uncertain = true;
        let r = send(
            self.api,
            m,
            "click",
            json!({"lease_id":key,"button":"left","x":point[0],"y":point[1],"hold_ms":60}),
        )?;
        let seq = click_receipt(&r, key, point, self.last_click.unwrap_or(0))?;
        self.uncertain = false;
        self.last_click = Some(seq);
        self.fence = Some(seq);
        Ok(
            json!({"position_verified":true,"hold_us":r["hold_us"],"release_at_target":r["release_position"]==json!(point),"input_sequence":seq}),
        )
    }
    pub(super) fn press(&mut self, m: &Value, [x, y]: [u32; 2]) -> Result<()> {
        if let Some(v2) = &self.v2 {
            fresh(m)?;
            let dx = v2.client_origin[0].saturating_add(x);
            let dy = v2.client_origin[1].saturating_add(y);
            let channel = v2.channel_id.clone();
            self.v2_dispatch(json!({
                "action": "click",
                "channel": channel,
                "button": "left",
                "x": dx,
                "y": dy,
                "hold_ms": 60
            }))?;
            return Ok(());
        }
        let (key, _, _) = self.lease.as_ref().context("missing lease")?;
        self.uncertain = true;
        let down = send(
            self.api,
            m,
            "mouse_down",
            json!({"lease_id":key,"button":"left","x":x,"y":y}),
        );
        hold_press(&down);
        let up = send(
            self.api,
            m,
            "mouse_up",
            json!({"lease_id":key,"button":"left"}),
        );
        down?;
        up?;
        self.uncertain = false;
        Ok(())
    }
}
pub(super) fn with_input<B: Backend, T>(
    api: &B,
    guard: &Path,
    work: impl FnOnce(&mut Input<B>) -> Result<T>,
) -> Result<T> {
    with_input_mode(api, guard, None, false, work)
}

pub(super) fn with_input_mode<B: Backend, T>(
    api: &B,
    guard: &Path,
    v2: Option<V2InputTarget>,
    require_close: bool,
    work: impl FnOnce(&mut Input<B>) -> Result<T>,
) -> Result<T> {
    let mut input = Input {
        api,
        guard,
        lease: None,
        uncertain: false,
        last_click: None,
        fence: None,
        v2,
    };
    let result = work(&mut input);
    if let Some((key, m, _)) = input.lease {
        let reply = send(api, &m, "close", json!({"lease_id":key}))
            .context("release unconfirmed; verify window before recovery")?;
        if require_close {
            ensure!(
                reply["leaseId"] == key
                    && reply["closed"] == true
                    && reply["released"] != false
                    && reply["ok"] != false
                    && reply["success"] != false
                    && reply["error"].is_null()
                    && reply["interrupted"] != true
                    && reply["dispatched"] != false,
                "release unconfirmed; verify window before recovery"
            );
        }
        if !input.uncertain {
            fs::remove_file(guard)?;
        }
    } else if input.uncertain
        && let Some(v2) = input.v2
        && !guard.try_exists()?
    {
        if let Some(parent) = guard.parent() {
            fs::create_dir_all(parent)?;
        }
        crate::dispatch::record_pending(
            guard,
            json!({"format":2,"kind":"post_dispatch","channel_id":v2.channel_id}),
        )?;
    }
    result
}
#[cfg(test)]
pub fn click(api: &impl Backend, m: &Value, point: [u32; 2], guard: &Path) -> Result<()> {
    with_input(api, guard, |input| {
        input.acquire(m)?;
        input.press(m, point)
    })
}

#[test]
fn atomic_click_requires_current_path_position_and_release() {
    let caps = json!({"window_input_version":2,"atomic_click":true,"pointer_feedback":true,"input_frame_sync":true,"max_hold_ms":1000,"input_frame_paths":["yomori_frames:control"]});
    assert!(require_atomic(&caps, &Transport::D3d11).is_ok());
    assert!(require_atomic(&caps, &Transport::Png).is_err());
    let r = json!({"leaseId":"a","input_sequence":7,"position_verified":true,"requested_position":[4,5],"actual_position":[4,5],"clock":"qpc_100ns","interrupted":false,"pressed_at_us":100,"released_at_us":60100,"released_at_100ns":601003,"hold_us":59999});
    assert_eq!(click_receipt(&r, "a", [4, 5], 6).unwrap(), 7);
    assert!(click_receipt(&r, "a", [4, 5], 7).is_err());
    for (k, v) in [
        ("leaseId", json!("b")),
        ("actual_position", json!([5, 5])),
        ("interrupted", json!(true)),
        ("released_at_100ns", Value::Null),
        ("hold_us", json!(3)),
    ] {
        let mut bad = r.clone();
        bad[k] = v;
        assert!(click_receipt(&bad, "a", [4, 5], 6).is_err());
    }
}

#[test]
fn continuation_keeps_guard_unless_original_lease_closed() -> Result<()> {
    struct Reply(Value);
    impl Backend for Reply {
        fn call(&self, _: &str, _: Value) -> Result<Value> {
            Ok(self.0.clone())
        }
    }
    let dir = tempfile::tempdir()?;
    let guard = dir.path().join("pending");
    for (lease, closed, accepted) in [
        ("l", Value::Null, false),
        ("l", json!(false), false),
        ("other", json!(true), false),
        ("l", json!(true), true),
    ] {
        let meta = json!({"channelId":"c","sessionGeneration":"g"});
        let reply = Reply(
            json!({"channelId":"c","sessionGeneration":"g","action":"close","leaseId":lease,"closed":closed}),
        );
        fs::write(&guard, b"pending")?;
        let result = with_input_mode(&reply, &guard, None, true, |input| {
            input.lease = Some(("l".into(), meta, Instant::now()));
            Ok(())
        });
        assert_eq!(result.is_ok(), accepted);
        assert_eq!(guard.try_exists()?, !accepted);
    }
    Ok(())
}

#[test]
fn missing_lease_cannot_confirm_exploration_release() {
    struct MissingLease;
    impl Backend for MissingLease {
        fn call(&self, _: &str, args: Value) -> Result<Value> {
            Ok(
                json!({"channelId":"c","sessionGeneration":"g","action":args["action"],"released":true,"closed":true}),
            )
        }
    }
    let (tx, _rx) = std::sync::mpsc::sync_channel(1);
    crate::exploration_evidence::install(crate::exploration_evidence::Capture {
        regions: vec![],
        generation: json!("g"),
        origin: [0, 0],
        remaining: 1,
        channel: "c".into(),
        reference: "r".into(),
        size: [16, 16],
        deadline: Instant::now() + Duration::from_secs(5),
        tx,
        source: "event_execute".into(),
        start: Instant::now(),
        dropped: 0,
        count: 0,
        spent: 0,
        failed: false,
        frames: Default::default(),
        current: Value::Null,
        node: Value::Null,
        closed: Value::Null,
        context: Value::Null,
        deferred: Default::default(),
    });
    for kind in ["mouse_up", "key_up", "close"] {
        let error = send(
            &MissingLease,
            &json!({"channelId":"c","sessionGeneration":"g"}),
            kind,
            json!({"lease_id":"expected"}),
        )
        .unwrap_err();
        assert_eq!(error.to_string(), "lease identity unconfirmed");
    }
    assert!(crate::exploration_evidence::take().closed.is_null());
}

#[test]
fn rejected_window_activation_never_dispatches_input() {
    struct Refused;
    impl Backend for Refused {
        fn call(&self, name: &str, args: Value) -> Result<Value> {
            assert_eq!(name, "yomori_window");
            assert_eq!(args["action"], "activate");
            Ok(json!({"status":"failed","dispatched":true}))
        }
    }
    for reply in [
        json!({}),
        json!({"dispatched":true}),
        json!({"status":"activated","dispatched":false}),
        json!({"ok":false,"status":"activated"}),
        json!({"error":"refused","foreground":true}),
    ] {
        assert!(check_activation(&reply).is_err());
    }
    assert!(check_activation(&json!({"status":"already_foreground","dispatched":false})).is_ok());
    let dir = tempfile::tempdir().unwrap();
    let guard = dir.path().join("input.pending");
    let v2 = V2InputTarget {
        channel_id: "one".into(),
        process_exe: Some("demo.exe".into()),
        window_ref: Some("original".into()),
        client_origin: [0, 0],
        has_stop_tool: false,
        commands: false,
        has_window_tool: true,
        activated: false,
    };
    let result = with_input_mode(&Refused, &guard, Some(v2), false, |input| {
        input.v2_dispatch(json!({"action":"click"}))
    });
    assert!(result.is_err());
    assert!(!guard.exists());
}

#[test]
fn v2_with_input_mode_recreates_guard_when_uncertain() {
    struct NoopBackend;
    impl Backend for NoopBackend {
        fn call(&self, _name: &str, _args: Value) -> Result<Value> {
            Ok(json!({"dispatched": true, "executedAtMs": 1}))
        }
    }
    let dir = tempfile::tempdir().unwrap();
    let guard = dir.path().join("runs/rust-daily/input.pending");
    fs::create_dir_all(guard.parent().unwrap()).unwrap();
    let v2 = V2InputTarget {
        channel_id: "ch1".into(),
        process_exe: None,
        window_ref: None,
        client_origin: [0, 0],
        has_stop_tool: false,
        commands: false,
        has_window_tool: false,
        activated: false,
    };
    let res: Result<()> = with_input_mode(&NoopBackend, &guard, Some(v2), false, |input| {
        input.v2_dispatch(json!({"action":"click","channel":"ch1","x":1,"y":1}))?;
        assert!(!guard.exists());
        input.uncertain = true;
        anyhow::bail!("journal write failed after dispatch")
    });
    assert!(res.is_err());
    assert!(
        guard.exists(),
        "input.pending must be recreated when v2 run exits uncertain"
    );
    let marker: Value = serde_json::from_slice(&fs::read(&guard).unwrap()).unwrap();
    assert_eq!(marker["kind"], "post_dispatch");
}
