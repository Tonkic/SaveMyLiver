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
    let result = modules::replay(f.clone()).unwrap();
    assert_eq!(result["handoff"], false);
    assert_eq!(result["rewards_verified"], false);
    f["frames"][2]["id"] = json!("b");
    assert_eq!(modules::replay(f).unwrap()["reason"], "invalid_frame");
}
#[test]
fn unexpected_or_ambiguous_stops() {
    for hits in [json!([]), json!(["summary"]), json!(["lobby", "summary"])] {
        let mut f = fixture();
        f["frames"][0]["hits"] = hits;
        assert_eq!(modules::replay(f).unwrap()["trace"], json!([]));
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
        assert!(modules::replay(f).is_err())
    }
}
#[test]
fn budget_and_edges() {
    let mut f = fixture();
    f["graph"]["budget"] = json!(0);
    assert_eq!(modules::replay(f.clone()).unwrap()["reason"], "budget");
    f["graph"]["nodes"][0]["next"] = json!(["missing"]);
    assert!(modules::replay(f).is_err())
}
#[test]
fn portable_pack_only() {
    let tmp = Temp::new();
    let p = tmp.0.join("demo");
    fs::create_dir(&p).unwrap();
    fs::write(p.join("graph.json"), fixture()["graph"].to_string()).unwrap();
    let pack = packs::load(&tmp.0, "demo").unwrap().info();
    assert!(pack.get("status").is_none());
    assert!(packs::load(&tmp.0, "../demo").is_err());
    fs::write(p.join("tool.cmd"), "").unwrap();
    assert!(packs::load(&tmp.0, "demo").is_err());
}
#[test]
fn rpc_notifications_never_dispatch() {
    assert!(
        service::handle(
            &json!({"jsonrpc":"2.0","method":"tools/call","params":{"name":"event_execute"}})
        )
        .is_none()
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
fn fingerprint_is_bounded() {
    let mut image = image::RgbImage::new(9, 9);
    let hash = anchors::fingerprint(&image, [0, 0, 8, 8]).unwrap();
    image.put_pixel(0, 0, image::Rgb([1, 2, 3]));
    assert_ne!(anchors::fingerprint(&image, [0, 0, 8, 8]).unwrap(), hash);
    assert!(anchors::fingerprint(&image, [u32::MAX, 0, 8, 8]).is_err());
}
struct Fake {
    calls: RefCell<Vec<Value>>,
}
impl Fake {
    fn new() -> Self {
        Self {
            calls: RefCell::new(vec![]),
        }
    }
}
impl Backend for Fake {
    fn call(&self, _name: &str, a: Value) -> Result<Value> {
        self.calls.borrow_mut().push(a.clone());
        match a["action"].as_str().unwrap() {
            "mouse_down" => anyhow::bail!("lost reply"),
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
fn repeated_module_uses_one_snapshot_and_rechecks_pins() -> Result<()> {
    let mut root: Value = serde_json::from_str(include_str!("../event_packs/reuse/graph.json"))?;
    let child = fixture()["graph"].clone();
    let frames: Value = serde_json::from_str(include_str!("../examples/reuse.json"))?;
    let resolve = |root: &Value, child: &Value| {
        let mut reads = Vec::new();
        let result = modules::Program::from_reader("reuse", |id| {
            reads.push(id.to_owned());
            match id {
                "reuse" => Ok(root.clone()),
                "walkthrough" => Ok(child.clone()),
                _ => panic!("unexpected read: {id}"),
            }
        });
        assert_eq!(reads, ["reuse", "walkthrough"]);
        result
    };
    let program = resolve(&root, &child)?;
    let installed = bundle::Bundle::legacy(
        std::path::Path::new("event_packs"),
        "reuse",
        semver::Version::new(1, 0, 0),
    )?;
    let bundled = bundle::Bundle::decode(&installed.encode()?)?.program()?;
    assert_eq!(program.info(), bundled.info());
    let report = modules::simulate(&program, &frames["frames"])?;
    assert_eq!(report["reason"], "confirmed");
    assert_eq!(report, modules::simulate(&bundled, &frames["frames"])?);
    let mut changed = child.clone();
    changed["budget"] = json!(0);
    assert!(resolve(&root, &changed).is_err());
    root["nodes"][1]["call"]["digest"] = json!("0".repeat(64));
    assert!(
        matches!(resolve(&root, &child), Err(e) if e.to_string() == "conflicting dependency pins")
    );
    Ok(())
}

#[test]
fn inline_replay_cannot_load_a_dependency() -> Result<()> {
    let root: Value = serde_json::from_str(include_str!("../event_packs/reuse/graph.json"))?;
    let error = modules::replay(json!({"graph":root,"frames":[]})).unwrap_err();
    assert_eq!(
        error.to_string(),
        "use event_run to resolve module dependencies"
    );
    let input = fixture();
    let program = modules::Program::from_reader("demo", |_| Ok(input["graph"].clone()))?;
    assert_eq!(
        modules::simulate(&program, &input["frames"])?,
        modules::replay(input)?
    );
    Ok(())
}

#[test]
fn module_return_needs_confirmation_and_new_frames() -> Result<()> {
    let program = packs::load(std::path::Path::new("event_packs"), "reuse")?;
    let mut args: Value = serde_json::from_str(include_str!("../examples/reuse.json"))?;
    let r = modules::simulate(&program, &args["frames"])?;
    assert_eq!(r["reason"], "confirmed");
    assert_eq!(r["trace"].as_array().unwrap().len(), 2);
    assert_eq!(r["trace"][1]["node"], "walkthrough::lobby");
    args["frames"][2]["hits"] = json!(["lobby"]);
    assert_eq!(
        modules::simulate(&program, &args["frames"])?["reason"],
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
    let resolve = || packs::load(&tmp.0, "parent");
    parent["budget"] = json!(1);
    write("parent", &parent)?;
    assert!(resolve().is_err());
    write("walkthrough", &child)?;
    let r = modules::simulate(&resolve()?, &args["frames"])?;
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
        modules::simulate(&resolve()?, &args["frames"])?["trace"],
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
        let result = packs::load(&tmp.0, &name);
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
    assert!(packs::load(&tmp.0, "level2").is_err());
    Ok(())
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

    crate::local_paths::access::configure_access_mode_in(&tmp.0, "full")?;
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
fn daily_update_validates_portable_recipes_offline() -> Result<()> {
    let recipe = json!({"format":1,"project_id":"demo","preset_id":"demo:daily"});
    let request = json!({"action":"validate","recipe":recipe});
    assert_eq!(
        service::dispatch("daily_update", request.clone())?["valid"],
        true
    );
    for field in ["args", "path", "channel_id", "confirm_update"] {
        let mut invalid = request.clone();
        invalid["recipe"][field] = json!("rejected");
        assert!(service::dispatch("daily_update", invalid).is_err());
    }
    Ok(())
}

#[test]
fn daily_update_help_is_offline_and_matches_the_advertised_actions() -> Result<()> {
    let tool = service::tools()
        .into_iter()
        .find(|t| t["name"] == "daily_update")
        .unwrap();
    assert_eq!(tool["annotations"]["readOnlyHint"], false);
    let fields = &tool["inputSchema"]["properties"];
    let index = service::dispatch("daily_update", json!({"action":"help"}))?;
    assert_eq!(index["next"], "status");
    assert_eq!(index["actions"], fields["action"]["enum"]);
    for action in index["actions"].as_array().unwrap() {
        let result = service::handle(&json!({"jsonrpc":"2.0","id":1,"method":"tools/call",
            "params":{"name":"daily_update","arguments":{"action":"help","topic":action}}}))
        .unwrap();
        let detail = &result["result"]["structuredContent"];
        assert_eq!(detail["topic"], *action);
        assert!(detail["hint"].is_string());
        for key in ["required", "optional"] {
            for field in detail[key].as_array().unwrap() {
                assert!(fields[field.as_str().unwrap()].is_object());
            }
        }
        if action == "apply" || action == "resolve" {
            assert!(
                detail["required"]
                    .as_array()
                    .unwrap()
                    .contains(&json!("digest"))
            );
            assert!(detail["hint"].as_str().unwrap().contains("full"));
            assert!(detail.get("confirm_update").is_none());
        }
    }
    Ok(())
}

#[test]
fn daily_update_rejects_misplaced_arguments_before_contacting_yomori() {
    let recipe = json!({"format":1,"project_id":"demo","preset_id":"demo:daily"});
    for (request, field) in [
        (json!({"action":"help","topic":"start"}), "topic"),
        (
            json!({"action":"help","confirm_update":true}),
            "confirm_update",
        ),
        (json!({"action":"apply","topic":"help"}), "topic"),
        (json!({"action":"preview","recipe":recipe}), "channel_id"),
        (
            json!({"action":"status","confirm_update":true}),
            "confirm_update",
        ),
        (json!({"action":"discover","task_id":"T1"}), "task_id"),
        (
            json!({"action":"validate","recipe":recipe,"channel_id":"one"}),
            "channel_id",
        ),
        (
            json!({"action":"preview","channel_id":"one","recipe":recipe,"update_from":" "}),
            "update_from",
        ),
        (
            json!({"action":"apply","recipe":recipe,"channel_id":"one","digest":"bad","confirm_update":true}),
            "digest",
        ),
        (
            json!({"action":"resolve","digest":"a".repeat(64),"confirm_update":true}),
            "confirm_resolved",
        ),
    ] {
        let error = service::dispatch("daily_update", request).unwrap_err();
        assert!(error.to_string().contains(field), "{field}: {error}");
    }
}

#[test]
fn native_scope_rejects_yomori_options_before_discovery() {
    for option in [
        json!({"channel":"a"}),
        json!({"channel_id":"a"}),
        json!({"auto_connect":true}),
        json!({"include_yomori_tools":true}),
        json!({"process_exe":"app.exe"}),
    ] {
        let mut args = option;
        args["scope"] = json!("native");
        let e = service::dispatch("game_targets", args).unwrap_err();
        assert!(e.to_string().contains("native scope"));
    }
    #[cfg(not(windows))]
    assert_eq!(
        service::dispatch("game_targets", json!({"scope":"native"})).unwrap()["state"],
        "unsupported"
    );
}

#[test]
fn native_window_inventory_does_not_accept_yomori_selectors() {
    for option in [
        json!({"auto_connect":false}),
        json!({"channel":"demo"}),
        json!({"channel_id":"3"}),
        json!({"include_yomori_tools":true}),
    ] {
        let mut args = option;
        args["scope"] = json!("native_windows");
        let err = service::dispatch("game_targets", args).unwrap_err();
        assert!(err.to_string().contains("native windows accept only"));
    }
}

#[test]
fn reward_tool_never_accepts_ordinary_start_or_an_internal_lock_flag() {
    for args in [
        json!({"action":"start","channel_id":"a","task":"t","task_digest":"a".repeat(64),"batch_id":"abcdef012345","run_id":"b".repeat(32),"confirm_input":true}),
        json!({"action":"recover_rewards","config_path":"private.json"}),
    ] {
        assert_eq!(
            service::dispatch("script_recover", args)
                .unwrap_err()
                .to_string(),
            "invalid or unknown argument"
        );
    }
    assert!(
        service::dispatch(
            "script_run",
            json!({"action":"start","recovery_internal":true})
        )
        .is_err()
    );
}

#[test]
fn full_access_tools_are_registered() {
    let names: Vec<_> = service::tools()
        .into_iter()
        .filter_map(|t| t["name"].as_str().map(str::to_owned))
        .collect();
    let expected = [
        "activity_metrics",
        "admin_state",
        "yomori_launch",
        "yomori_call",
        "daily_update",
        "script_author",
        "ai_takeover",
        "script_tasks",
        "script_run",
        "script_recover",
        "script_patrol",
        "game_targets",
        "game_target",
        "game_connect",
        "game_input",
        "game_align",
        "game_navigate",
        "plugin_manage",
        "game_observe",
        "game_wait",
        "game_view",
        "game_keyframe",
        "demonstration",
        "exploration",
        "event_record",
        "event_handoff",
        "event_watch",
        "event_execute",
        "game_guide",
        "game_guide_save",
        "guide_search",
        "event_catalog",
        "event_organize",
        "event_context",
        "event_run",
        "event_repair",
    ];
    assert_eq!(names.len(), expected.len());
    for name in expected {
        assert!(names.iter().any(|n| n == name), "missing tool {name}");
    }
    for removed in [
        "access_mode",
        "yomori_tools",
        "game_windows",
        "game_target_list",
        "game_target_save",
        "game_target_remove",
        "plugin_save",
        "plugin_promote",
        "game_analyze",
        "game_inspect",
        "event_replay",
        "daily_plan",
        "daily_once",
        "daily_autopilot",
        "daily_run",
        "daily_pending",
        "daily_report",
        "daily_cancel",
        "script_catalog",
        "script_setup",
    ] {
        assert!(
            !names.iter().any(|n| n == removed),
            "consolidated or removed tool should not be exposed: {removed}"
        );
    }
}

#[test]
fn takeover_is_offline_until_an_original_provider_is_selected() -> Result<()> {
    let help = service::dispatch("ai_takeover", json!({"action":"help"}))?;
    assert_eq!(help["offline"], true);
    assert_eq!(help["input_authorized"], false);
    for args in [
        json!({"action":"continue"}),
        json!({"kind":"event","action":"continue","cursor":{}}),
        json!({"kind":"script","action":"restart"}),
        json!({"kind":"patrol","action":"continue"}),
    ] {
        assert!(service::dispatch("ai_takeover", args).is_err());
    }
    Ok(())
}

#[test]
fn authoring_is_not_an_input_or_arbitrary_file_api() -> Result<()> {
    let help = service::dispatch("script_author", json!({"action":"help"}))?;
    assert_eq!(help["offline"], true);
    assert_eq!(help["input_authorized"], false);
    assert!(help["program"].as_str().unwrap().contains("config_preview"));
    let author = service::tools()
        .into_iter()
        .find(|t| t["name"] == "script_author")
        .unwrap();
    let shape = &author["inputSchema"]["properties"]["program"];
    assert_eq!(shape["additionalProperties"], false);
    assert_eq!(shape["required"], json!(["exe", "args", "sha256"]));
    for request in [
        json!({"action":"config_preview","draft_id":"a".repeat(64),"program":{}}),
        json!({"action":"config_preview","program":{},"changes":{"enabled":true}}),
        json!({"action":"config_stage","draft_id":"x","confirm_update":true}),
        json!({"action":"config_stage","program":{},"expected_base":"absent","digest":"a".repeat(64)}),
    ] {
        assert!(service::dispatch("script_author", request).is_err());
    }
    for extra in ["path", "command", "runner", "confirm_input", "session"] {
        let mut args = json!({"action":"help"});
        args[extra] = json!(true);
        assert!(service::dispatch("script_author", args).is_err());
    }
    Ok(())
}

#[test]
fn experiment_references_in_the_final_mcp_schema() {
    let tools = service::tools();
    for name in ["event_run", "event_context", "event_watch", "event_execute"] {
        let spec = tools.iter().find(|t| t["name"] == name).unwrap();
        let props = &spec["inputSchema"]["properties"];
        let mut required = vec!["exploration_id", "version_digest"];
        if matches!(name, "event_watch" | "event_execute") {
            required.push("round_id");
        }
        assert_eq!(props["experiment"]["required"], json!(required));
        assert_eq!(props["experiment"]["additionalProperties"], false);
        assert_eq!(props["activity_id"]["type"], "string");
        for key in ["watch_id", "trial_id"] {
            assert_eq!(props[key].is_object(), name == "event_execute");
        }
    }
}

#[test]
fn demonstration_never_accepts_inline_input_or_unconfirmed_writes() {
    let spec = service::tools()
        .into_iter()
        .find(|t| t["name"] == "demonstration")
        .unwrap();
    assert_eq!(spec["annotations"]["readOnlyHint"], false);
    let id = "a".repeat(64);
    for args in [
        json!({"action":"import","id":id}),
        json!({"action":"import","id":id,"confirm_import":false}),
        json!({"action":"import","id":id,"confirm_import":true,"path":"ignored"}),
        json!({"action":"draft","id":id,"confirm_input":true}),
        json!({"action":"execute","id":id}),
    ] {
        assert!(service::dispatch("demonstration", args).is_err());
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
    assert!(!v2.move_relative_v2);
    assert!(v2.window_v2);
    assert!(v2.stop_v2);
    assert!(!v2.window_input_v1);
    assert!(!v2.conditional_queue);

    let v2_rel = yomori::Protocol::from_definitions(&[json!({
        "name": "yomori_input",
        "inputSchema": {
            "properties": {
                "action": {
                    "enum": ["click", "move", "move_relative", "key"]
                }
            }
        }
    })]);
    assert!(v2_rel.input_v2);
    assert!(v2_rel.move_relative_v2);

    assert_eq!(window::normalize_key_v2("esc"), "Esc");
    assert_eq!(window::normalize_key_v2("f4"), "F4");
    assert_eq!(window::normalize_key_v2("alt+f4"), "Alt+F4");
    assert_eq!(window::normalize_key_v2("r"), "R");
    assert_eq!(window::normalize_key_v2("ctrl+c"), "Ctrl+C");
}

#[test]
fn repair_max_budget_matches_access_mode() {
    assert_eq!(crate::modules::activity::max_budget(false), 32);
    assert_eq!(crate::modules::activity::max_budget(true), 512);
}

#[test]
fn admin_resolves_channel_name_to_id_and_rejects_ambiguous() -> Result<()> {
    let status = json!({
        "channels": [
            {"id": "20a1dbbf", "name": "Gamer", "user": "user1"},
            {"id": "1acafc0f", "name": "Gamer2", "user": "user2"}
        ]
    });
    assert_eq!(
        channel::selection::registration(&status, "1acafc0f")?.as_deref(),
        Some("1acafc0f")
    );
    assert_eq!(
        channel::selection::registration(&status, "gamer2")?.as_deref(),
        Some("1acafc0f")
    );
    assert_eq!(channel::selection::registration(&status, "unknown")?, None);
    let dup = json!({
        "channels": [
            {"id": "a", "name": "Same"},
            {"id": "b", "name": "same"}
        ]
    });
    assert!(channel::selection::registration(&dup, "Same").is_err());
    Ok(())
}

#[test]
fn vision_overlay_rejects_zero_dimension_image() {
    let empty = image::RgbImage::new(0, 0);
    assert!(vision::overlay(empty, &json!({}), [0, 0, 100, 100]).is_err());
}

#[test]
fn game_observe_schema_accepts_batch_regions() {
    let tool = service::tools()
        .into_iter()
        .find(|t| t["name"] == "game_observe")
        .expect("game_observe tool");
    assert!(tool["inputSchema"]["properties"]["regions"].is_object());
    assert!(tool["inputSchema"]["properties"]["region"].is_object());
    assert!(tool["inputSchema"]["properties"]["frames"].is_object());
    assert!(tool["inputSchema"]["properties"]["color_blob"].is_object());
    assert!(tool["inputSchema"]["properties"]["minimap"].is_object());
    assert!(tool["inputSchema"]["properties"]["ocr_query"].is_object());
    assert!(tool["inputSchema"]["properties"]["ocr_queries"].is_object());
    assert_eq!(tool["inputSchema"]["required"], json!([]));

    let wait = service::tools()
        .into_iter()
        .find(|t| t["name"] == "game_wait")
        .expect("game_wait tool");
    assert_eq!(wait["annotations"]["readOnlyHint"], json!(true));
    assert_eq!(wait["inputSchema"]["required"], json!(["until"]));
    assert!(wait["inputSchema"]["properties"]["include_image"].is_object());
    assert!(wait["inputSchema"]["properties"]["format"].is_object());
    assert!(wait["inputSchema"]["properties"]["ocr_texts"].is_object());

    let align = service::tools()
        .into_iter()
        .find(|t| t["name"] == "game_align")
        .expect("game_align tool");
    assert!(align["inputSchema"]["properties"]["color_blob"].is_object());
    assert!(align["inputSchema"]["properties"]["template"].is_object());
    assert!(align["inputSchema"]["properties"]["calibrate"].is_object());
    assert_eq!(align["inputSchema"]["required"], json!([]));

    let nav = service::tools()
        .into_iter()
        .find(|t| t["name"] == "game_navigate")
        .expect("game_navigate tool");
    assert!(nav["inputSchema"]["properties"]["minimap"].is_object());
    assert!(nav["inputSchema"]["properties"]["beacon"].is_object());
    assert!(nav["inputSchema"]["properties"]["stop_on"].is_object());
    assert_eq!(nav["inputSchema"]["required"], json!(["mode"]));

    let search = service::tools()
        .into_iter()
        .find(|t| t["name"] == "guide_search")
        .expect("guide_search tool");
    assert!(search["inputSchema"]["properties"]["query"].is_object());
    assert!(search["inputSchema"]["properties"]["url"].is_object());
    assert_eq!(search["annotations"]["readOnlyHint"], json!(true));

    let init = service::handle(&json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}))
        .expect("initialize response");
    let instr = init["result"]["instructions"].as_str().unwrap_or_default();
    assert!(instr.contains("guide_search"));
    assert!(instr.contains("script_run"));
    assert!(instr.contains("script_tasks") && instr.contains("skills:true"));
    let tasks = service::tools()
        .into_iter()
        .find(|t| t["name"] == "script_tasks")
        .unwrap();
    assert_eq!(
        tasks["inputSchema"]["properties"]["skills"]["type"],
        "boolean"
    );
    assert_eq!(tasks["annotations"]["readOnlyHint"], true);
    assert!(instr.contains("community_install"));
    assert!(instr.contains("daily_update"));
    assert!(instr.contains("d3d11") && instr.contains("STOP"));
    assert!(!instr.contains("update_from") && !instr.contains("confirm_update"));

    let pm = service::tools()
        .into_iter()
        .find(|t| t["name"] == "plugin_manage")
        .expect("plugin_manage tool");
    let actions = pm["inputSchema"]["properties"]["action"]["enum"]
        .as_array()
        .unwrap();
    assert!(actions.iter().any(|v| v == "community_list"));
    assert!(actions.iter().any(|v| v == "community_install"));

    let view = service::tools()
        .into_iter()
        .find(|t| t["name"] == "game_view")
        .expect("game_view tool");
    assert!(view["inputSchema"]["properties"]["region"].is_object());
    assert!(view["inputSchema"]["properties"]["regions"].is_object());
    assert!(view["inputSchema"]["properties"]["format"].is_object());
    assert!(view["inputSchema"]["properties"]["quality"].is_object());
    assert!(view["inputSchema"]["properties"]["max_width"].is_object());

    let nav = service::tools()
        .into_iter()
        .find(|t| t["name"] == "game_navigate")
        .expect("game_navigate tool");
    assert!(nav["inputSchema"]["properties"]["unstuck_keys"].is_object());
    assert!(nav["inputSchema"]["properties"]["max_unstuck_attempts"].is_object());

    let sr = service::tools()
        .into_iter()
        .find(|t| t["name"] == "script_run")
        .expect("script_run tool");
    assert!(sr["inputSchema"]["properties"]["pre_check"].is_object());

    // event_run handles inline graph replay cleanly without separate event_replay tool
    let replay = service::dispatch("event_run", fixture()).unwrap();
    assert_eq!(replay["reason"], "confirmed");
}

#[test]
fn run_help_and_input_recovery_are_exposed_without_new_tools() -> Result<()> {
    let help = service::dispatch("script_run", json!({"action":"help"}))?;
    assert_eq!(help["offline"], true);
    assert!(service::dispatch("script_run", json!({"action":"help","task":"bad"})).is_err());
    for (tool, field) in [
        ("admin_state", "confirm_manual"),
        ("script_run", "batch_id"),
        ("game_input", "handoff"),
    ] {
        let entry = service::tools()
            .into_iter()
            .find(|t| t["name"] == tool)
            .unwrap();
        assert!(entry["inputSchema"]["properties"][field].is_object());
    }
    Ok(())
}

#[test]
fn cursor_step_area_shrinks_roi_to_active_and_previous_nodes() -> Result<()> {
    let d = "a".repeat(64);
    let raw = json!({
        "size": [1920, 1080],
        "entry": "n1",
        "budget": 4,
        "nodes": [
            {"id": "n1", "region": [100, 100, 64, 32], "sha256": d, "skill": "click", "click": [120, 116], "next": ["n2", "n3"]},
            {"id": "n2", "region": [200, 120, 80, 40], "sha256": d, "skill": "click", "click": [240, 140], "next": ["done"]},
            {"id": "n3", "region": [400, 200, 60, 40], "sha256": d, "skill": "click", "click": [420, 220], "next": ["done"]},
            {"id": "done", "region": [1700, 900, 100, 60], "sha256": d, "next": []}
        ]
    });
    let program = modules::Program::from_reader("roi_demo", |_| Ok(raw.clone()))?;
    let full_area = program.area()?;
    assert_eq!(full_area, [100, 100, 1700, 860]);

    let mut cursor = modules::Cursor::new(&program)?;
    // Entry step only copies n1's tight 64x32 box instead of 1700x860!
    assert_eq!(cursor.step_area(None)?, [100, 100, 64, 32]);

    let n1 = cursor.graph().nodes.iter().find(|n| n.id == "n1").unwrap();
    cursor.advance(n1)?;
    // Transitioning from n1 -> {n2, n3}: tight union of n1, n2, n3 (excludes distant done!)
    assert_eq!(cursor.step_area(Some(n1))?, [100, 100, 360, 140]);

    let n2 = cursor.graph().nodes.iter().find(|n| n.id == "n2").unwrap();
    cursor.advance(n2)?;
    // Transitioning from n2 -> {done}: union of n2 and done
    assert_eq!(cursor.step_area(Some(n2))?, [200, 120, 1600, 840]);
    // Once previous cleared (e.g. direct step at done): only done's 100x60 box
    assert_eq!(cursor.step_area(None)?, [1700, 900, 100, 60]);
    Ok(())
}

#[test]
fn any_anchors_matches_any_alternative_and_skip_packs_audit_clean() -> Result<()> {
    let mut img = image::RgbImage::new(64, 64);
    for y in 0..16 {
        for x in 0..16 {
            img.put_pixel(x, y, image::Rgb([10, 20, 30]));
        }
    }
    for y in 20..36 {
        for x in 20..36 {
            img.put_pixel(x, y, image::Rgb([40, 50, 60]));
        }
    }
    let primary = anchors::fingerprint(&img, [0, 0, 16, 16])?;
    let alt_match = anchors::fingerprint(&img, [20, 20, 16, 16])?;
    let alt_miss = "f".repeat(64);
    let raw = json!({
        "size": [64, 64],
        "entry": "done",
        "budget": 1,
        "nodes": [{
            "id": "done",
            "region": [0, 0, 16, 16],
            "sha256": primary,
            "any_anchors": [
                {"region": [20, 20, 16, 16], "sha256": alt_miss},
                {"region": [20, 20, 16, 16], "sha256": alt_match}
            ],
            "next": []
        }]
    });
    let (graph, _) = event::validate(&raw)?;
    let node = &graph.nodes[0];
    let area = modules::nodes_area([node])?;
    assert_eq!(area, [0, 0, 36, 36]);
    assert!(crate::modules::scene::matches_node(
        node,
        &img,
        [0, 0, 64, 64]
    )?);

    // Mutating the alternative region breaks both any_anchors -> no match
    img.put_pixel(25, 25, image::Rgb([255, 0, 0]));
    assert!(!crate::modules::scene::matches_node(
        node,
        &img,
        [0, 0, 64, 64]
    )?);

    Ok(())
}

#[test]
fn shared_packs_select_one_branch_and_stop_at_handoff() -> Result<()> {
    for (id, paths) in [
        (
            "zzz-knight-curtain",
            [
                "pick_evelyn pick_astra pick_seed pick_anby start_battle",
                "pick_slot_1 pick_slot_2 pick_slot_3 pick_slot_4 start_battle_s2",
            ],
        ),
        (
            "zzz-skip-dialogue",
            [
                "click_skip confirm_skip",
                "open_menu click_menu_skip confirm_menu_skip",
            ],
        ),
    ] {
        let p = packs::load(std::path::Path::new("event_packs"), id)?;
        let g = &p.graphs[id];
        assert!(event::audit(g).is_empty(), "unexpected warning for {id}");
        assert_eq!(g.entries.len(), 2);
        assert!(p.dependencies.is_empty());
        let mut cursor = modules::Cursor::new(&p)?;
        assert!(cursor.resume_entry().is_err());
        let starts = paths.map(|path| path.split_whitespace().next().unwrap());
        let ambiguous = json!([{"id":"a", "hits":starts}]);
        assert_eq!(
            modules::simulate(&p, &ambiguous)?["reason"],
            "unknown_or_ambiguous"
        );
        for (i, path) in paths.iter().enumerate() {
            let frames: Vec<_> = path
                .split_whitespace()
                .enumerate()
                .map(|(i, node)| json!({"id":format!("f{i}"),"hits":[node]}))
                .collect();
            let result = modules::simulate(&p, &json!(frames))?;
            assert_eq!(result["reason"], "after_click_handoff");
            assert_eq!(result["trace"].as_array().unwrap().len(), frames.len());
            let crossed = json!([frames[0], {"id":"b", "hits":[starts[1-i]]}]);
            assert_eq!(
                modules::simulate(&p, &crossed)?["reason"],
                "unexpected_state"
            );
        }
    }
    Ok(())
}

#[test]
fn validate_visual_entries_and_capture_their_union() -> Result<()> {
    let p = packs::load(std::path::Path::new("event_packs"), "zzz-skip-dialogue")?;
    let cursor = modules::Cursor::new(&p)?;
    assert_eq!(cursor.step_area(None)?, [1636, 46, 182, 110]);
    assert!(!cursor.accepts("confirm_menu_skip"));
    let mut raw = p.raw;
    for invalid in [
        json!([]),
        json!(["open_menu"]),
        json!(vec!["open_menu"; 9]),
        json!(["open_menu", "open_menu"]),
        json!(["open_menu", "absent"]),
    ] {
        raw["entry"] = invalid;
        assert!(event::validate(&raw).is_err());
    }
    raw["entry"] = json!("click_skip");
    assert_eq!(event::validate(&raw)?.0.entries, ["click_skip"]);
    Ok(())
}

#[test]
fn continuous_handoff_consumes_root_budget() -> Result<()> {
    let d = "a".repeat(64);
    let raw = json!({"size":[1920,1080],"entry":"open","budget":4,"nodes":[
        {"id":"open","region":[100,100,64,32],"sha256":d,"skill":"click","click":[120,116],"next":["ok"]},
        {"id":"ok","region":[200,100,64,32],"sha256":d,"skill":"click_handoff","click":[220,116],"next":[]}
    ]});
    let p = modules::Program::from_reader("dialogue", |_| Ok(raw.clone()))?;
    let mut c = modules::Cursor::new(&p)?;
    let entry = &c.graph().nodes[0];
    c.advance(entry)?;
    assert!(c.accepts("ok"));
    c.resume_entry()?;
    assert!(c.accepts("open"));
    c.advance(entry)?;
    assert!(c.available());
    assert!(c.resume_entry().is_err());
    Ok(())
}
