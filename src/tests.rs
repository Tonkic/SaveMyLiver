use super::*;
use std::{
    cell::RefCell,
    fs,
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};
use uuid::Uuid;
use yomori::Backend;

#[test]
fn reject_checkout_as_home() {
    assert!(packs::validate_home(&env::current_dir().unwrap().join("private-data")).is_err());
    assert!(packs::validate_home(std::path::Path::new("relative")).is_err());
}

struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let base = env::var_os("PI_SCRATCH_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(env::temp_dir);
        let p = base.join(Uuid::new_v4().to_string());
        fs::create_dir(&p).unwrap();
        Self(p)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn fixture() -> Value {
    serde_json::from_str(include_str!("../examples/replay.json")).unwrap()
}
#[test]
fn double_frame_required() {
    let mut f = fixture();
    let result = event::replay(f.clone()).unwrap();
    assert_eq!(result["handoff"], false);
    assert_eq!(result["rewards_verified"], false);
    f["frames"][2]["id"] = json!("b");
    assert_eq!(event::replay(f).unwrap()["reason"], "invalid_frame");
}
#[test]
fn unexpected_or_ambiguous_stops() {
    for hits in [json!([]), json!(["summary"]), json!(["lobby", "summary"])] {
        let mut f = fixture();
        f["frames"][0]["hits"] = hits;
        assert_eq!(event::replay(f).unwrap()["trace"], json!([]));
    }
}
#[test]
fn no_untrusted_fields() {
    for key in [
        "path",
        "command",
        "channel_id",
        "process_exe",
        "preset",
        "account",
    ] {
        let mut f = fixture();
        f["graph"][key] = json!("no");
        assert!(event::replay(f).is_err())
    }
}
#[test]
fn budget_and_edges() {
    let mut f = fixture();
    f["graph"]["budget"] = json!(0);
    assert_eq!(event::replay(f.clone()).unwrap()["reason"], "budget");
    f["graph"]["nodes"][0]["next"] = json!(["missing"]);
    assert!(event::replay(f).is_err())
}
#[test]
fn portable_pack_only() {
    let tmp = Temp::new();
    let p = tmp.0.join("demo");
    fs::create_dir(&p).unwrap();
    fs::write(p.join("graph.json"), fixture()["graph"].to_string()).unwrap();
    let pack = packs::load(&tmp.0, "demo").unwrap();
    assert!(pack.get("status").is_none());
    assert!(packs::load(&tmp.0, "../demo").is_err());
    fs::write(p.join("tool.cmd"), "").unwrap();
    assert!(packs::load(&tmp.0, "demo").is_err());
}
#[test]
fn rpc_notifications_never_dispatch() {
    assert!(
        service::handle(
            &json!({"jsonrpc":"2.0","method":"tools/call","params":{"name":"daily_run"}})
        )
        .is_none()
    );
    assert!(
        service::dispatch(
            "daily_run",
            json!({"plan_id":"a","confirm_scope":true,"confirm_finish":false})
        )
        .is_err()
    );
    assert!(
        service::dispatch(
            "event_run",
            json!({"frames":[],"pack":"demo","execute":true})
        )
        .is_err()
    );
}
#[test]
fn daily_once_requires_explicit_confirmation() {
    assert!(
        service::tools()
            .iter()
            .any(|tool| tool["name"] == "daily_once")
    );
    assert!(
        service::dispatch(
            "daily_once",
            json!({"channels":["a"],"confirm_scope":false,"confirm_finish":true})
        )
        .is_err()
    );
    assert!(
        service::dispatch(
            "daily_once",
            json!({"channels":["a"],"confirm_scope":true,"confirm_finish":false})
        )
        .is_err()
    );
}
#[test]
fn fingerprint_is_bounded() {
    let mut image = image::RgbImage::new(9, 9);
    let hash = window::fingerprint(&image, [0, 0, 8, 8]).unwrap();
    image.put_pixel(0, 0, image::Rgb([1, 2, 3]));
    assert_ne!(window::fingerprint(&image, [0, 0, 8, 8]).unwrap(), hash);
    assert!(window::fingerprint(&image, [u32::MAX, 0, 8, 8]).is_err());
}
fn snap() -> Value {
    let d = "a".repeat(64);
    json!({"contract":"conditional-queue-v1","controller_id":"unit","max_channels":1,"finish_policy":"keep","executable":true,"blocker":null,"scope_channel":"a","revision":d,"finish_digest":d,"tasks":[{"channel_id":"a","task_id":"one","task_ref":d,"binding_digest":d}]})
}
struct Fake {
    state: RefCell<Value>,
    calls: RefCell<Vec<Value>>,
}
impl Fake {
    fn new() -> Self {
        Self {
            state: RefCell::new(snap()),
            calls: RefCell::new(vec![]),
        }
    }
}
impl Backend for Fake {
    fn call(&self, name: &str, a: Value) -> Result<Value> {
        self.calls.borrow_mut().push(a.clone());
        if name == "yomori_status" {
            return Ok(
                json!({"controlAllowed":true,"tokenRequired":true,"queue":{"isRunning":false,"hasAbnormal":false},"channels":[{"id":"a","state":"Connected","agentOnline":true,"mcpReady":true}]}),
            );
        }
        match a["action"].as_str().unwrap() {
            "snapshot" | "group_snapshot" => Ok(self.state.borrow().clone()),
            "start" | "mouse_down" => anyhow::bail!("lost reply"),
            "receipt" => Ok(
                json!({"controller_id":a["controller_id"],"operation_id":a["operation_id"],"run_id":"r","status":"completed","terminal":true,"is_running":false,"never_dispatched":false,"dispatch_stage":"agent_terminal"}),
            ),
            "acquire" | "close" | "mouse_up" => Ok(
                json!({"channelId":"a","sessionGeneration":"g","action":a["action"],"leaseId":"lease"}),
            ),
            _ => panic!("unexpected request"),
        }
    }
}
#[test]
fn stale_capture_never_acquires_or_leaves_pending_input() {
    let temp = Temp::new();
    let f = Fake::new();
    let guard = temp.0.join("pending");
    assert!(window::click(&f, &json!({"capturedAtMs":0}), [2, 3], &guard).is_err());
    assert!(f.calls.borrow().is_empty());
    assert!(!guard.exists());
}
#[test]
fn release_on_uncertain_delivery() {
    let temp = Temp::new();
    let f = Fake::new();
    let guard = temp.0.join("pending");
    let m = json!({"capturedAtMs":SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis(),"channelId":"a","sessionGeneration":"g"});
    assert!(window::click(&f, &m, [2, 3], &guard).is_err());
    assert!(guard.exists());
    assert_eq!(
        f.calls
            .borrow()
            .iter()
            .map(|v| v["action"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["acquire", "mouse_down", "mouse_up", "close"]
    );
}
#[test]
fn group_is_exact() {
    let f = Fake::new();
    let mut b = snap();
    b["scope_channel"] = json!("b");
    b["tasks"][0] = json!({"task_id":"two","channel_id":"b","task_ref":"b".repeat(64),"binding_digest":"c".repeat(64)});
    *f.state.borrow_mut() = json!({"controller_id":"unit","contract":"conditional-queue-v1","max_channels":2,"finish_policy":"keep","executable":true,"channels":[snap(),b]});
    assert!(queue::snapshot(&f, &json!(["a", "b"])).is_ok());
    assert!(queue::snapshot(&f, &json!(["b", "a"])).is_err());
    assert!(queue::snapshot(&f, &json!(["a", "A"])).is_err());
}
#[test]
fn reject_mixed_scopes() {
    let f = Fake::new();
    f.state.borrow_mut()["tasks"][0]["channel_id"] = json!("b");
    assert!(queue::snapshot(&f, &json!(["a"])).is_err());
    *f.state.borrow_mut() = snap();
    f.state
        .borrow_mut()
        .as_object_mut()
        .unwrap()
        .remove("blocker");
    assert!(queue::snapshot(&f, &json!(["a"])).is_err());
}
#[test]
fn receipt_identity_and_types() {
    let f = Fake::new();
    let key = json!({"controller_id":"unit","operation_id":"op","run_id":"r"});
    let mut r = queue::report(&f, key.clone(), false).unwrap();
    assert_eq!(r["rewards_verified"], false);
    r["is_running"] = json!("false");
    r["dispatch_stage"] = json!("agent_terminal");
    assert!(queue::receipt(&r, &key).is_err());
    r["is_running"] = json!(false);
    r["run_id"] = json!("wrong");
    assert!(queue::receipt(&r, &key).is_err());
}
#[test]
fn journal_survives_lost_response() -> Result<()> {
    let tmp = Temp::new();
    let f = Fake::new();
    let j = daily::Journal {
        root: tmp.0.clone(),
        port: 1,
    };
    let channels = json!(["a"]);
    assert_eq!(j.plan(&f, &channels)?["ready"], false);
    let mut row = snap()["tasks"][0].clone();
    row["alias"] = json!("custom");
    fs::create_dir(tmp.0.join("local"))?;
    fs::write(
        tmp.0.join("local/reviewed-daily.json"),
        json!({"controller_id":"unit","port":1,"finish_policy":"keep","channels":{"a":[row]}})
            .to_string(),
    )?;
    let p = j.plan(&f, &channels)?;
    let args = json!({"plan_id":p["plan_id"],"confirm_scope":true,"confirm_finish":true});
    f.state.borrow_mut()["revision"] = json!("b".repeat(64));
    assert!(j.run(&f, &args).is_err());
    *f.state.borrow_mut() = snap();
    assert_eq!(j.run(&f, &args)?["rpc_returned"], false);
    assert_eq!(j.plan(&f, &channels)?["ready"], false);
    let restored = daily::Journal {
        root: tmp.0.clone(),
        port: 1,
    };
    assert_eq!(restored.pending(&f)?["pending"], false);
    assert!(restored.run(&f, &args).is_err());
    assert_eq!(
        f.calls
            .borrow()
            .iter()
            .filter(|v| v["action"] == "start")
            .count(),
        1
    );
    Ok(())
}

#[test]
fn gpu_slot_and_release_identity() -> Result<()> {
    let open = json!({"stream":"s","channelId":"c","sessionGeneration":"g","adapterLuid":"1","width":80,"height":40,"format":"d3d11"});
    let mut frame = open.clone();
    frame["slotGeneration"] = json!("s");
    frame["sourceSeq"] = json!(12);
    frame["capturedAtMs"] = json!(42);
    frame["resource"] = json!(format!(r"Local\YomoriRead_{}", "c".repeat(32)));
    frame["acquireKey"] = json!(1);
    frame["releaseKey"] = json!(0);
    let name = frames::check_frame(&open, &frame, 0, None)?;
    assert!(frames::check_frame(&open, &frame, 12, Some(name)).is_err());
    assert!(frames::check_frame(&open, &frame, 11, Some("different")).is_err());
    frames::check_ack(&frame, &frame)?;
    for k in [
        "sourceSeq",
        "sessionGeneration",
        "stream",
        "channelId",
        "capturedAtMs",
    ] {
        let mut bad = frame.clone();
        bad[k] = Value::Null;
        assert!(frames::check_ack(&frame, &bad).is_err());
    }
    for k in [
        "width",
        "height",
        "format",
        "adapterLuid",
        "slotGeneration",
        "resource",
        "acquireKey",
        "releaseKey",
    ] {
        let mut bad = frame.clone();
        bad[k] = Value::Null;
        assert!(frames::check_frame(&open, &bad, 0, None).is_err());
    }
    Ok(())
}

#[test]
fn module_return_needs_confirmation_and_new_frames() -> Result<()> {
    let program = modules::Program::resolve(std::path::Path::new("event_packs"), "reuse")?;
    let mut args: Value = serde_json::from_str(include_str!("../examples/reuse.json"))?;
    let r = event::simulate(&program, &args["frames"])?;
    assert_eq!(r["reason"], "confirmed");
    assert_eq!(r["trace"].as_array().unwrap().len(), 2);
    assert_eq!(r["trace"][1]["node"], "walkthrough::lobby");
    args["frames"][2]["hits"] = json!(["lobby"]);
    assert_eq!(
        event::simulate(&program, &args["frames"])?["reason"],
        "terminal_changed"
    );
    Ok(())
}

#[test]
fn module_limits_and_pins() -> Result<()> {
    let tmp = Temp::new();
    let write = |id: &str, graph: &Value| -> Result<()> {
        let path = tmp.0.join(id);
        fs::create_dir_all(&path)?;
        fs::write(path.join("graph.json"), graph.to_string())?;
        Ok(())
    };
    let mut parent: Value = serde_json::from_str(include_str!("../event_packs/reuse/graph.json"))?;
    let mut child = fixture()["graph"].clone();
    let args: Value = serde_json::from_str(include_str!("../examples/reuse.json"))?;
    let resolve = || modules::Program::resolve(&tmp.0, "parent");
    parent["budget"] = json!(1);
    write("parent", &parent)?;
    assert!(resolve().is_err());
    write("walkthrough", &child)?;
    let r = event::simulate(&resolve()?, &args["frames"])?;
    assert_eq!(r["reason"], "budget");
    assert_eq!(r["trace"].as_array().unwrap().len(), 1);
    child["budget"] = json!(0);
    write("walkthrough", &child)?;
    assert!(resolve().is_err());
    let digest = event::validate(&child)?.1;
    for n in [0, 1] {
        parent["nodes"][n]["call"]["digest"] = json!(digest);
    }
    write("parent", &parent)?;
    assert_eq!(
        event::simulate(&resolve()?, &args["frames"])?["trace"],
        json!([])
    );
    parent["nodes"][0]["call"]["pack"] = json!("parent");
    write("parent", &parent)?;
    assert!(resolve().is_err());
    parent["nodes"][0]["click"] = json!([1, 2]);
    assert!(event::validate(&parent).is_err());
    Ok(())
}

#[test]
fn module_depth_and_dimensions() -> Result<()> {
    let tmp = Temp::new();
    let mut graph = json!({"entry":"done","budget":0,"nodes":[{"id":"done","next":[]}]});
    for level in 1..=9 {
        let name = format!("level{level}");
        let dir = tmp.0.join(&name);
        fs::create_dir_all(&dir)?;
        fs::write(dir.join("graph.json"), graph.to_string())?;
        let result = modules::Program::resolve(&tmp.0, &name);
        assert_eq!(result.is_ok(), level <= 8);
        let digest = event::validate(&graph)?.1;
        graph = json!({"entry":"invoke","budget":0,"nodes":[
            {"id":"invoke","call":{"pack":name,"digest":digest},"next":["done"]},
            {"id":"done","next":[]}]});
    }
    let mut child = json!({"entry":"done","budget":0,"size":[16,16],"nodes":[
        {"id":"done","region":[0,0,8,8],"sha256":"0".repeat(64),"next":[]}]});
    let pin = event::validate(&child)?.1;
    fs::write(tmp.0.join("level1/graph.json"), child.to_string())?;
    child["size"] = json!([32, 32]);
    child["entry"] = json!("invoke");
    child["nodes"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id":"invoke","call":{"pack":"level1","digest":pin},"next":["done"]}));
    fs::write(tmp.0.join("level2/graph.json"), child.to_string())?;
    assert!(modules::Program::resolve(&tmp.0, "level2").is_err());
    Ok(())
}
#[test]
fn autopilot_selects_only_enabled_task_ids() {
    let inventory = json!({"inventory":[
        {"task_id":"enabled","enabled":true},
        {"task_id":"disabled","enabled":false},
        {"enabled":true}
    ]});
    assert_eq!(
        crate::autopilot::selected_task_ids(&inventory),
        vec!["enabled".to_owned()]
    );
}

#[test]
fn autopilot_rejects_zero_progress_as_unstarted() {
    let queue = json!({
        "isRunning":false,
        "progress":"0 / 0",
        "hasAbnormal":false
    });
    assert_eq!(
        crate::autopilot::diagnosis(&queue, true),
        "started_without_queue_progress"
    );
    assert_eq!(
        crate::autopilot::diagnosis(&queue, false),
        "queue_idle_without_verified_completion"
    );
}

#[test]
fn admin_targets_and_markers_require_full_access() -> Result<()> {
    let tmp = Temp::new();
    let save_args = json!({
        "target": "demo_game",
        "channel_id": "ch1",
        "process_exe": "game.exe",
        "adapter_luid": "42",
        "size": [1920, 1080]
    });
    assert!(admin::target_save_in(&tmp.0, &save_args, 23100).is_err());
    assert!(admin::state_in(&tmp.0, &json!({"clear":["all"]}), 23100).is_err());
    assert_eq!(
        admin::targets_list_in(&tmp.0)?["access_mode"],
        json!("standard")
    );

    repair::configure_access_mode_in(&tmp.0, "full")?;
    let saved = admin::target_save_in(&tmp.0, &save_args, 23100)?;
    assert_eq!(saved["saved"], true);
    assert_eq!(saved["config"]["port"], 23100);
    assert_eq!(saved["config"]["transport"], "auto");
    let minimal = admin::target_save_in(
        &tmp.0,
        &json!({"target":"desktop_only","channel":"ch1"}),
        23100,
    )?;
    assert_eq!(minimal["saved"], true);
    assert!(minimal["config"].get("adapter_luid").is_none());
    assert!(minimal["config"].get("size").is_none());
    let listed = admin::targets_list_in(&tmp.0)?;
    assert_eq!(listed["count"], 2);
    assert_eq!(listed["targets"]["demo_game"]["process_exe"], "game.exe");

    fs::create_dir_all(tmp.0.join("runs/rust-daily"))?;
    fs::write(tmp.0.join("STOP"), b"STOP")?;
    fs::write(tmp.0.join("runs/rust-daily/input.pending"), b"")?;
    fs::write(tmp.0.join("runs/rust-daily/pending.json"), b"{}")?;
    let before = admin::state_in(&tmp.0, &json!({}), 23100)?;
    assert_eq!(before["markers"]["stop"], true);
    assert_eq!(before["markers"]["input_pending"], true);
    assert_eq!(before["markers"]["daily_pending"], true);
    let after = admin::state_in(&tmp.0, &json!({"clear":["all"]}), 23100)?;
    assert_eq!(after["markers"]["stop"], false);
    assert_eq!(after["markers"]["input_pending"], false);
    assert_eq!(after["markers"]["daily_pending"], false);

    let removed = admin::target_remove_in(&tmp.0, &json!({"target":"demo_game"}))?;
    assert_eq!(removed["removed"], true);
    let _ = admin::target_remove_in(&tmp.0, &json!({"target":"desktop_only"}))?;
    assert_eq!(admin::targets_list_in(&tmp.0)?["count"], 0);
    Ok(())
}

#[test]
fn journal_full_access_skips_local_whitelist_and_confirm_flags() -> Result<()> {
    let tmp = Temp::new();
    repair::configure_access_mode_in(&tmp.0, "full")?;
    let f = Fake::new();
    let j = daily::Journal {
        root: tmp.0.clone(),
        port: 1,
    };
    let plan = j.plan(&f, &json!(["a"]))?;
    assert_eq!(plan["ready"], true);
    assert_eq!(plan["games"], json!(["one"]));
    assert!(
        j.run(
            &f,
            &json!({"plan_id": plan["plan_id"], "confirm_scope": false})
        )
        .is_err()
    );
    let run = j.run(&f, &json!({"plan_id": plan["plan_id"]}))?;
    assert_eq!(run["rpc_returned"], false);
    assert_eq!(j.pending(&f)?["pending"], false);
    Ok(())
}

struct AutopilotMock {
    calls: RefCell<Vec<(String, Value)>>,
    conditional_available: bool,
}

impl Backend for AutopilotMock {
    fn call(&self, name: &str, args: Value) -> Result<Value> {
        self.calls
            .borrow_mut()
            .push((name.to_owned(), args.clone()));
        match name {
            "yomori_status" => Ok(json!({
                "controlAllowed": true,
                "queue": {"isRunning": false, "hasAbnormal": false, "progress": "1 / 1"},
                "channels": [{"id": "ch1", "state": "Connected", "agentOnline": true, "mcpReady": true}]
            })),
            "yomori_tasks" => Ok(json!({"started": true, "tasks": []})),
            "yomori_scripts" => Ok(json!({
                "tasks": [{"channelId": "ch1", "taskId": "t1", "taskRef": "r1", "name": "Daily", "enabled": true, "type": "script", "projectId": "p1", "presetId": "pr1"}]
            })),
            "yomori_conditional_queue" if !self.conditional_available => {
                anyhow::bail!("Yomori conditional queue disabled")
            }
            "yomori_conditional_queue" => match args["action"].as_str().unwrap() {
                "recovery_list" => Ok(json!({"operations": []})),
                "snapshot_selected" => Ok(snap()),
                "start_selected" => Ok(json!({"status": "accepted", "terminal": false})),
                _ => anyhow::bail!("unexpected conditional action"),
            },
            _ => anyhow::bail!("unexpected tool {name}"),
        }
    }
}

#[test]
fn autopilot_full_auto_discovers_channels_and_supports_direct_fallback() -> Result<()> {
    let mock = AutopilotMock {
        calls: RefCell::new(vec![]),
        conditional_available: false,
    };
    assert!(autopilot::run_with_mode(&mock, &json!({"wait_seconds": 0}), false).is_err());
    let out = autopilot::run_with_mode(&mock, &json!({"wait_seconds": 0}), true)?;
    assert_eq!(out["mode"], "autopilot_full");
    assert_eq!(out["channels"], json!(["ch1"]));
    assert_eq!(out["connected"][0]["reused"], true);
    assert_eq!(out["reports"][0]["started"], true);
    assert_eq!(out["reports"][0]["start"]["start_method"], "direct_tasks");
    Ok(())
}

#[test]
fn full_access_tools_are_registered() {
    let names: Vec<_> = service::tools()
        .into_iter()
        .filter_map(|t| t["name"].as_str().map(str::to_owned))
        .collect();
    for expected in [
        "access_mode",
        "admin_state",
        "yomori_launch",
        "yomori_tools",
        "yomori_call",
        "script_catalog",
        "script_setup",
        "game_windows",
        "game_target_list",
        "game_target_save",
        "game_target_remove",
        "game_input",
        "plugin_save",
        "plugin_promote",
        "plugin_manage",
        "daily_autopilot",
    ] {
        assert!(
            names.iter().any(|n| n == expected),
            "missing tool {expected}"
        );
    }
}

#[test]
fn event_accepts_common_game_keys_in_key_handoff() {
    let d = "a".repeat(64);
    for key in ["f4", "esc", "enter", "space", "tab", "w", "1"] {
        let g = json!({
            "size": [100, 100],
            "entry": "start",
            "budget": 1,
            "nodes": [{
                "id": "start",
                "region": [0, 0, 16, 16],
                "sha256": d,
                "skill": "key_handoff",
                "key": key,
                "next": []
            }]
        });
        assert!(event::validate(&g).is_ok(), "key {key} should be valid");
    }
}

#[test]
fn protocol_detects_v1_and_v2_yomori_surfaces() {
    let v2 = yomori::Protocol::from_definitions(&[
        json!({"name":"yomori_screenshot"}),
        json!({"name":"yomori_frames","inputSchema":{"properties":{"action":{"enum":["open","acquire","release","close"]}}}}),
        json!({"name":"yomori_input"}),
        json!({"name":"yomori_window"}),
        json!({"name":"yomori_stop"}),
        json!({"name":"yomori_tasks"}),
        json!({"name":"yomori_scripts"}),
        json!({"name":"yomori_config"}),
        json!({"name":"yomori_connect"}),
    ]);
    assert!(v2.screenshot_v2);
    assert!(v2.frames_open_v2);
    assert!(v2.input_v2);
    assert!(v2.window_v2);
    assert!(v2.stop_v2);
    assert!(!v2.window_input_v1);
    assert!(!v2.conditional_queue);

    assert_eq!(window::normalize_key_v2("esc"), "Esc");
    assert_eq!(window::normalize_key_v2("f4"), "F4");
    assert_eq!(window::normalize_key_v2("alt+f4"), "Alt+F4");
}
