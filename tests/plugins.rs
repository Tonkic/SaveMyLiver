use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{fs, path::Path, process::Command};

fn run(home: &Path, args: &[&str], success: bool) -> Value {
    let out = Command::new(env!("CARGO_BIN_EXE_savemyliver"))
        .env("SML_HOME", home)
        .env("SML_PACKS", home.join("packs"))
        .current_dir(home)
        .args(args)
        .output()
        .unwrap();
    assert_eq!(
        out.status.success(),
        success,
        "{args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    if success {
        serde_json::from_slice(&out.stdout).unwrap()
    } else {
        Value::Null
    }
}

#[test]
fn experiment_reopens_without_installing_or_replaying_input() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    let id = "00e23b4f-2b40-48ab-89a1-0579b15ed0be";
    let dir = home.join("explorations").join(id);
    fs::create_dir_all(&dir).unwrap();
    let task = json!({"schema":1,"exploration_id":id,"revision":0,"expires":4102444800u64,"rounds":[{"round_id":"r1","state":"sealed","pending":false,"dropped":0,"size":[64,64]}]});
    fs::write(dir.join("task.json"), task.to_string()).unwrap();
    let call = |tool: &str, a: Value, ok| run(home, &["call", tool, &a.to_string()], ok);
    let mut a = json!({"action":"stage","exploration_id":id,"round_id":"r1","expected_revision":0,"pack":"demo","reason":"manual","graphs":{"demo":{"size":[64,64],"entry":"open","budget":2,"nodes":[{"id":"open","skill":"click","click":[3,4],"region":[0,0,8,8],"sha256":"a".repeat(64),"next":["end"]},{"id":"end","region":[0,0,8,8],"sha256":"b".repeat(64),"next":[]}]}}});
    let v1 = call("exploration", a.clone(), true);
    let mut simulation = json!({"pack":"demo","experiment":{"exploration_id":id,"version_digest":v1["version_digest"]},"frames":[{"id":"f1","hits":["open"]},{"id":"f2","hits":["popup"]},{"id":"f3","hits":["end"]},{"id":"f4","hits":["end"]}]});
    assert_eq!(
        call("event_run", simulation.clone(), true)["reason"],
        "unexpected_state"
    );
    a["parent_version"] = v1["version_digest"].clone();
    a["reason"] = json!("branch");
    a["expected_revision"] = json!(1);
    let nodes = &mut a["graphs"]["demo"]["nodes"];
    nodes[0]["next"] = json!(["popup", "end"]);
    nodes.as_array_mut().unwrap().push(json!({"id":"popup","skill":"click","click":[3,4],"region":[0,0,8,8],"sha256":"c".repeat(64),"next":["end"]}));
    let v2 = call("exploration", a, true);
    simulation["experiment"]["version_digest"] = v2["version_digest"].clone();
    assert_eq!(
        call("event_run", simulation.clone(), true)["reason"],
        "confirmed"
    );
    call(
        "exploration",
        json!({"action":"promote","exploration_id":id,"version_digest":v2["version_digest"]}),
        false,
    );
    call(
        "plugin_manage",
        json!({"action":"install_experiment","exploration_id":id,"candidate":"a".repeat(64),"expected_base":"absent","confirm_install":true,"pack":"demo"}),
        false,
    );
    assert_eq!(call("event_catalog", json!({}), true)["packs"], json!([]));
    let mut t: Value = serde_json::from_slice(&fs::read(dir.join("task.json")).unwrap()).unwrap();
    let trial = "76477e16-5ca9-40e9-a0eb-c4619497d281";
    t["rounds"].as_array_mut().unwrap().push(json!({"round_id":"r2","trial_id":trial,"parent_version":v2["version_digest"],"pending":true,"state":"open"}));
    fs::write(dir.join("task.json"), t.to_string()).unwrap();
    let duplicate = call(
        "event_execute",
        json!({"experiment":{"exploration_id":id,"round_id":"r2","version_digest":v2["version_digest"]},"pack":"demo","digest":v2["digest"],"trial_id":trial,"activity_id":"smlx-r2"}),
        true,
    );
    assert_eq!(duplicate["duplicate"], true);
    assert_eq!(duplicate["pending"], true);
    assert_eq!(
        call(
            "exploration",
            json!({"action":"status","exploration_id":id}),
            true
        )["state"],
        "incomplete"
    );
    call(
        "exploration",
        json!({"action":"delete","exploration_id":id,"confirm_delete":true}),
        true,
    );
    assert!(!dir.exists());
}

#[test]
fn repair_is_bound_to_original_and_can_roll_back() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let graph = home.join("packs/example/graph.json");
    fs::create_dir_all(graph.parent().unwrap()).unwrap();
    let mut original: Value =
        serde_json::from_str(include_str!("../event_packs/tv-entry/graph.json")).unwrap();
    fs::write(&graph, original.to_string()).unwrap();
    let call = |args: &[&str]| run(home, args, true);
    let context = || call(&["call", "event_context", r#"{"pack":"example"}"#]);
    let digest = context()["digest"].clone();
    let monitor = home.join("runs/monitor");
    fs::create_dir_all(&monitor).unwrap();
    let record = json!({"id":"run","target":"mock","digest":digest,"pack":"example","route":"slow","state":"handoff"});
    fs::write(
        monitor.join(format!("{:x}.json", Sha256::digest(b"mock"))),
        record.to_string(),
    )
    .unwrap();
    let mut fixed = original.clone();
    fixed["nodes"][0]["key"] = json!("f5");
    let params = json!({"target":"mock","run_id":"run","digest":digest,"version":"1.0.0","graphs":{"example":fixed}}).to_string();
    let stage = ["call", "event_repair", &params];
    assert_eq!(call(&["compatibility"])["compatibility"], true);
    call(&["compatibility", "off"]);
    assert_eq!(call(&["compatibility"])["compatibility"], false);
    run(home, &stage, false);
    call(&["compatibility", "on"]);
    fs::write(home.join("STOP"), b"").unwrap();
    run(home, &stage, false);
    fs::remove_file(home.join("STOP")).unwrap();
    let history = home.join("runs/rust-daily/input.other.pending");
    fs::create_dir_all(history.parent().unwrap()).unwrap();
    fs::write(&history, b"unresolved").unwrap();
    let proposal = call(&stage);
    assert_eq!(proposal["input_authorized"], false);
    let handoff = || call(&["call", "event_handoff", r#"{"target":"mock"}"#])["run"].clone();
    assert_eq!(handoff()["proposal"], proposal["candidate"]);
    let candidate = home.join("local/repairs").join(format!(
        "{}.smlpack",
        proposal["candidate"].as_str().unwrap()
    ));
    let bytes = fs::read(&candidate).unwrap();
    fs::remove_file(&candidate).unwrap();
    let unavailable = handoff();
    assert!(unavailable["proposal"].is_null());
    assert_eq!(unavailable["proposal_unavailable"], true);
    fs::write(&candidate, b"invalid").unwrap();
    assert_eq!(handoff()["proposal_unavailable"], true);
    fs::write(candidate, bytes).unwrap();
    assert_eq!(context()["digest"], digest);
    let promote = ["plugin", "promote", proposal["candidate"].as_str().unwrap()];
    let saved = original.to_string();
    original["nodes"][0]["key"] = json!("f6");
    fs::write(&graph, original.to_string()).unwrap();
    let stale = handoff();
    assert!(stale["proposal"].is_null());
    assert_eq!(stale["proposal_unavailable"], true);
    assert_eq!(stale["digest"], digest);
    run(home, &promote, false);
    fs::write(graph, saved).unwrap();
    assert_eq!(handoff()["proposal"], proposal["candidate"]);
    assert_eq!(call(&promote)["digest"], proposal["watch"]["digest"]);
    assert_eq!(call(&["plugin", "rollback", "example"])["digest"], digest);
    assert_eq!(fs::read(history).unwrap(), b"unresolved");
}

#[test]
fn author_review_and_configuration_are_pinned_and_offline() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    let author = |args: Value, ok| run(home, &["call", "script_author", &args.to_string()], ok);
    let mut draft = json!({"action":"preview","pack":"sample","version":"1.0.0","expected_base":"absent",
        "graphs":{"sample":{"size":[64,64],"entry":"start","budget":2,"nodes":[
            {"id":"start","skill":"wait","region":[0,0,8,8],"sha256":"a".repeat(64),"next":["done"]},
            {"id":"done","region":[0,0,8,8],"sha256":"b".repeat(64),"next":[]}]}}});
    let preview = author(draft.clone(), true);
    assert_eq!(preview["saved"], false);
    draft["action"] = json!("stage");
    author(draft.clone(), false);
    run(home, &["access-mode", "full"], true);
    let new = author(draft, true);
    assert_eq!(preview["draft_id"], new["draft_id"]);
    let frames =
        json!([{"id":"1","hits":["start"]},{"id":"2","hits":["done"]},{"id":"3","hits":["done"]}]);
    let install = |d: &Value| json!({"action":"install","draft_id":d["draft_id"],"digest":d["digest"],"confirm_install":true,"frames":frames});
    let mut request = install(&new);
    request.as_object_mut().unwrap().remove("confirm_install");
    author(request, false);
    let mut request = install(&new);
    request["frames"] = json!([]);
    author(request, false);
    assert!(!home.join("plugins/active.json").exists());
    assert_eq!(author(install(&new), true)["input_authorized"], false);
    let change = |version: &str, ms: u64| {
        author(
            json!({"action":"stage","pack":"sample","version":version,
        "expected_base":new["digest"],"settings":{"transition_ms":{"start":ms}}}),
            true,
        )
    };
    let next = change("1.0.1", 300);
    let stale = change("1.0.2", 400);
    author(install(&next), true);
    author(install(&stale), false);
    let active = author(json!({"action":"read","pack":"sample"}), true);
    assert_eq!(active["graphs"]["sample"]["nodes"][0]["transition_ms"], 300);
    assert_eq!(
        run(home, &["plugin", "rollback", "sample"], true)["digest"],
        new["digest"]
    );
}

#[test]
fn legacy_exploration_zip_is_not_a_general_install_source() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    let pack = home.join("packs/demo");
    fs::create_dir_all(&pack).unwrap();
    fs::write(
        pack.join("graph.json"),
        include_str!("../event_packs/tv-entry/graph.json"),
    )
    .unwrap();
    let hidden = home.join("explorations/old");
    fs::create_dir_all(&hidden).unwrap();
    let archive = hidden.join("a".repeat(64));
    run(
        home,
        &[
            "plugin",
            "pack",
            pack.to_str().unwrap(),
            "1.0.0",
            archive.to_str().unwrap(),
        ],
        true,
    );
    for action in ["install", "import", "update"] {
        run(home, &["plugin", action, archive.to_str().unwrap()], false);
    }
    assert!(!home.join("plugins/active.json").exists());
}

#[test]
fn bundled_modules_are_pinned_and_extra_paths_rejected() {
    use std::io::Write;
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/event_packs/reuse");
    let info = run(
        home,
        &["plugin", "pack", path, "1.0.0", "reuse.smlpack"],
        true,
    );
    assert!(info["dependencies"]["walkthrough"].is_string());
    let install = ["plugin", "install", "reuse.smlpack"];
    run(home, &install, true);
    run(home, &["plugin", "uninstall", "reuse"], true);
    let file = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(home.join("reuse.smlpack"))
        .unwrap();
    let mut zip = zip::ZipWriter::new_append(file).unwrap();
    zip.start_file("../escape", zip::write::SimpleFileOptions::default())
        .unwrap();
    zip.write_all(b"unexpected").unwrap();
    zip.finish().unwrap();
    run(home, &install, false);
    assert_eq!(run(home, &["plugin", "list"], true)["packs"], json!([]));
}

#[test]
fn local_names_are_scoped_to_pack_and_graph() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let mut graph: Value =
        serde_json::from_str(include_str!("../event_packs/tv-entry/graph.json")).unwrap();
    for id in ["first", "second"] {
        let path = home.join("packs").join(id);
        fs::create_dir_all(&path).unwrap();
        fs::write(path.join("graph.json"), graph.to_string()).unwrap();
    }
    let catalog = || run(home, &["call", "event_catalog"], true)["packs"].clone();
    let digest = catalog()[0]["digest"].clone();
    assert_eq!(
        digest,
        "3437c40a7d5d4b35246ffb4c75bc9517afb5eccd933732b1c3e41c6066591f0b"
    );
    let label = |id, name, ok| {
        let args = json!({"pack":id,"digest":digest,"activity_name":name});
        run(home, &["call", "event_organize", &args.to_string()], ok)
    };
    assert!(catalog()[0]["activity_name"].is_null());
    for bad in ["helper", " 活动", "活动\n名", "活动\u{202e}名"] {
        label("first", bad, false);
    }
    for id in ["first", "second"] {
        assert_eq!(label(id, "夏日活动", true)["local_only"], true);
    }
    assert_eq!(catalog()[0]["digest"], digest);
    label("first", "", true);
    assert!(catalog()[0]["activity_name"].is_null());
    assert_eq!(catalog()[1]["activity_name"], "夏日活动");
    graph["activity_name"] = json!("春日活动");
    fs::write(home.join("packs/second/graph.json"), graph.to_string()).unwrap();
    label("second", "旧名称", false);
    assert_eq!(catalog()[1]["activity_name"], "春日活动");
    assert!(!home.join("local/targets.json").exists());
}

#[test]
fn community_checks_the_published_name() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    fs::create_dir(home.join("example")).unwrap();
    let mut graph: Value =
        serde_json::from_str(include_str!("../event_packs/tv-entry/graph.json")).unwrap();
    graph["activity_name"] = json!("测试活动");
    graph["game_name"] = json!("测试游戏");
    graph["start_date"] = json!("2028-02-29");
    fs::write(home.join("example/graph.json"), graph.to_string()).unwrap();
    run(
        home,
        &["plugin", "pack", "example", "1.0.0", "example.smlpack"],
        true,
    );
    let mut index = run(home, &["plugin", "index", "."], true);
    let list = run(home, &["plugin", "community", "index.json"], true);
    assert_eq!(list[0]["activity_name"], "测试活动");
    assert_eq!(list[0]["game_name"], "测试游戏");
    assert_eq!(list[0]["start_date"], "2028-02-29");
    let fetch = [
        "plugin",
        "fetch",
        "index.json",
        "example",
        list[0]["sha256"].as_str().unwrap(),
    ];
    for date in ["2026-02-29", "2026-13-01", "2026-2-03", "2026-00-01"] {
        index[0]["start_date"] = json!(date);
        fs::write(home.join("index.json"), index.to_string()).unwrap();
        run(home, &["plugin", "community", "index.json"], false);
    }
    index[0]["start_date"] = json!("2028-03-01");
    fs::write(home.join("index.json"), index.to_string()).unwrap();
    run(home, &fetch, false);
    index[0]["start_date"] = json!("2028-02-29");
    index[0]["activity_name"] = json!("冒名活动");
    fs::write(home.join("index.json"), index.to_string()).unwrap();
    run(home, &fetch, false);
    run(home, &["plugin", "index", "."], true);
    run(home, &fetch, true);
}

#[test]
fn game_notes_are_local_and_do_not_grant_inputs() {
    let tmp = tempfile::tempdir().unwrap();
    let h = tmp.path();
    let call = |name: &str, args: Value, ok| run(h, &["call", name, &args.to_string()], ok);
    let note = |name: &str, key: &str| json!({"game_name":name,"source":"测试","keys":{"C":key},"screens":{"首页":"左上角是菜单"}});
    let a = note("甲", "角色");
    let b = note("乙", "切换");
    for g in [&a, &b] {
        assert_eq!(
            call("game_guide_save", json!({"guide":g}), true)["input_authorized"],
            false
        );
    }
    let path = h.join("packs/helper");
    fs::create_dir_all(&path).unwrap();
    let mut graph: Value =
        serde_json::from_str(include_str!("../event_packs/tv-entry/graph.json")).unwrap();
    graph["game_name"] = json!("甲");
    fs::write(path.join("graph.json"), graph.to_string()).unwrap();
    let ctx = || call("event_context", json!({"pack":"helper"}), true);
    let original = ctx();
    assert_eq!(original["local_guide"], a);
    let changed = note("甲", "更改");
    call(
        "game_guide_save",
        json!({"guide":changed,"previous":a}),
        true,
    );
    call("game_guide_save", json!({"guide":a,"previous":a}), false);
    assert_eq!(ctx()["digest"], original["digest"]);
    assert_eq!(ctx()["local_guide"], changed);
    assert_eq!(
        call("game_guide", json!({"game_name":"乙"}), true)["guide"],
        b
    );
    assert!(!h.join("local/targets.json").exists());
}

#[test]
fn full_access_unlocks_admin_tools_via_cli_and_mcp() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let call = |name: &str, args: Value, ok| run(home, &["call", name, &args.to_string()], ok);

    let target_args = json!({
        "action": "save",
        "target": "gacha",
        "channel_id": "ch1",
        "process_exe": "game.exe",
        "adapter_luid": "12345",
        "size": [1920, 1080]
    });
    let mut graph: Value =
        serde_json::from_str(include_str!("../event_packs/tv-entry/graph.json")).unwrap();

    // Standard mode refuses admin writes.
    assert_eq!(
        call("admin_state", json!({}), true)["access_mode"],
        "standard"
    );
    call("game_target", target_args.clone(), false);
    call(
        "plugin_manage",
        json!({"action": "save", "id": "agent_pack", "graph": graph}),
        false,
    );
    call("admin_state", json!({"clear": ["all"]}), false);
    call("yomori_call", json!({"tool": "yomori_status"}), false);

    // Enable full access via CLI and verify via admin_state.
    assert_eq!(
        run(home, &["access-mode", "full"], true)["full_access"],
        true
    );
    assert_eq!(call("admin_state", json!({}), true)["access_mode"], "full");

    // Target lifecycle works end to end via game_target & game_targets(scope=registered).
    assert_eq!(call("game_target", target_args, true)["saved"], true);
    assert_eq!(
        call("game_targets", json!({"scope": "registered"}), true)["count"],
        1
    );
    assert_eq!(
        call(
            "game_target",
            json!({"action": "remove", "target": "gacha"}),
            true
        )["removed"],
        true
    );

    // Plugin install, auto-versioned update, rollback, and uninstall work via plugin_manage.
    let v1 = call(
        "plugin_manage",
        json!({"action": "save", "id": "agent_pack", "graph": graph}),
        true,
    );
    assert_eq!(v1["version"], "1.0.0");
    graph["nodes"][0]["key"] = json!("esc");
    let v2 = call(
        "plugin_manage",
        json!({"action": "save", "id": "agent_pack", "graph": graph}),
        true,
    );
    assert_eq!(v2["version"], "1.0.1");
    assert_ne!(v1["digest"], v2["digest"]);
    let rolled = call(
        "plugin_manage",
        json!({"action": "rollback", "pack": "agent_pack"}),
        true,
    );
    assert_eq!(rolled["digest"], v1["digest"]);
    call(
        "plugin_manage",
        json!({"action": "uninstall", "pack": "agent_pack"}),
        true,
    );

    // Guard markers and mode switching work cleanly via admin_state.
    call("admin_state", json!({"set_stop": true}), true);
    assert_eq!(
        call("admin_state", json!({}), true)["markers"]["stop"],
        true
    );
    let cleared = call("admin_state", json!({"clear": ["all"]}), true);
    assert_eq!(cleared["markers"]["stop"], false);
    assert_eq!(
        call("admin_state", json!({"mode": "standard"}), true)["access_mode"],
        "standard"
    );
    assert_eq!(
        call("admin_state", json!({"mode": "full"}), true)["full_access"],
        true
    );

    // Guides can be updated directly without passing previous in full mode.
    let g1 =
        json!({"game_name":"测试","source":"s1","keys":{"F":"交互"},"screens":{"首页":"主界面"}});
    let g2 =
        json!({"game_name":"测试","source":"s2","keys":{"E":"交互"},"screens":{"首页":"新界面"}});
    call("game_guide_save", json!({"guide": g1}), true);
    call("game_guide_save", json!({"guide": g2}), true);
    assert_eq!(
        call("game_guide", json!({"game_name": "测试"}), true)["guide"],
        g2
    );

    // Community list (standard & full) and community_install (full only) work via MCP plugin_manage.
    let feed_dir = home.join("feed");
    let pack_src = feed_dir.join("comm_demo");
    fs::create_dir_all(&pack_src).unwrap();
    let mut cg: Value =
        serde_json::from_str(include_str!("../event_packs/walkthrough/graph.json")).unwrap();
    cg["activity_name"] = json!("社区演示活动");
    cg["game_name"] = json!("测试游戏");
    cg["start_date"] = json!("2026-12-20");
    fs::write(pack_src.join("graph.json"), cg.to_string()).unwrap();
    run(
        home,
        &[
            "plugin",
            "pack",
            pack_src.to_str().unwrap(),
            "1.0.0",
            feed_dir.join("comm_demo.smlpack").to_str().unwrap(),
        ],
        true,
    );
    run(home, &["plugin", "index", feed_dir.to_str().unwrap()], true);
    let feed_index = feed_dir.join("index.json");
    let feed_str = feed_index.to_str().unwrap();

    // Standard mode allows read-only community_list but rejects community_install.
    call("admin_state", json!({"mode": "standard"}), true);
    let listed = call(
        "plugin_manage",
        json!({"action": "community_list", "feed": feed_str, "query": "演示"}),
        true,
    );
    assert_eq!(listed["count"], 1);
    assert_eq!(listed["packs"][0]["id"], "comm_demo");
    assert_eq!(listed["input_authorized"], false);
    call(
        "plugin_manage",
        json!({"action": "community_install", "feed": feed_str, "pack": "comm_demo"}),
        false,
    );

    // Full mode installs cleanly from the community feed via MCP with SHA-256 verification.
    call("admin_state", json!({"mode": "full"}), true);
    let installed = call(
        "plugin_manage",
        json!({"action": "community_install", "feed": feed_str, "pack": "comm_demo"}),
        true,
    );
    assert_eq!(installed["pack"], "comm_demo");
    assert_eq!(installed["version"], "1.0.0");
}
