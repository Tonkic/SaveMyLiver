use super::Route;
use crate::service::{dispatch, handle, prepare};
use anyhow::Result;
use serde_json::{Value, json};

fn native() -> Value {
    json!({"backend":"native","session_id":7,"session_generation":"a".repeat(32)})
}

fn multi() -> Value {
    json!({"backend":"multi","session_id":"multi-7","session_generation":"b".repeat(64)})
}

#[test]
fn list_describes_only_supported_selectors() {
    let reply = handle(&json!({"jsonrpc":"2.0","id":1,"method":"tools/list"})).unwrap();
    let tools = reply["result"]["tools"].as_array().unwrap();
    let properties = |name: &str| {
        &tools.iter().find(|tool| tool["name"] == name).unwrap()["inputSchema"]["properties"]
    };
    let scopes = properties("game_targets")["scope"]["enum"]
        .as_array()
        .unwrap();
    for scope in [
        "native",
        "native_windows",
        "native_agent",
        "native_targets",
        "multi",
    ] {
        assert!(scopes.contains(&json!(scope)));
    }
    for name in [
        "game_targets",
        "game_connect",
        "game_view",
        "game_wait",
        "game_observe",
        "game_input",
        "game_align",
        "game_navigate",
        "event_watch",
        "event_execute",
        "script_tasks",
        "script_run",
        "script_patrol",
    ] {
        let fields = properties(name);
        assert_eq!(fields["session"]["additionalProperties"], false);
        assert_eq!(
            fields["session"]["required"],
            json!(["backend", "session_id", "session_generation"])
        );
        assert!(fields.get("port").is_none());
        if name.starts_with("script_") {
            assert_eq!(fields["provider"]["enum"], json!(["yomori", "builtin"]));
            let actions = fields["action"]["enum"].as_array().unwrap();
            if name == "script_tasks" {
                assert_eq!(
                    fields["action"]["enum"],
                    json!(["list", "status", "inventory"])
                );
            } else {
                assert!(actions.contains(&json!("track")));
                assert!(!actions.contains(&json!("snapshot")));
            }
        }
    }
    assert!(properties("game_keyframe").get("session").is_none());
    assert!(properties("script_recover").get("provider").is_none());
}

#[test]
fn native_button_must_not_fall_through_to_legacy_or_allow_a_batch() -> Result<()> {
    let req = json!({"backend":"native","session":native(),"process_exe":"test.exe","confirm_input":true,"action":{"type":"invoke_button","x":10,"y":14,"name":"刷新"}});
    assert!(matches!(
        prepare("game_input", &mut req.clone())?,
        Route::Window
    ));
    for key in ["session", "process_exe", "confirm_input", "action"] {
        let mut invalid = req.clone();
        invalid.as_object_mut().unwrap().remove(key);
        invalid.as_object_mut().unwrap().remove("backend");
        assert!(prepare("game_input", &mut invalid).is_err(), "{key}");
    }
    for (key, value) in [
        ("actions", json!([{"type":"click","x":1,"y":2}])),
        ("channel", json!("demo")),
        ("backend", json!("yomori")),
        ("session", multi()),
        ("confirm_input", json!(false)),
    ] {
        let mut invalid = req.clone();
        invalid[key] = value;
        assert!(prepare("game_input", &mut invalid).is_err(), "{key}");
    }
    Ok(())
}

#[test]
fn native_actions_require_the_matching_grant_and_full_access() -> Result<()> {
    let mut ops = json!(["window_input", "window_list", "d3d11"]);
    assert_eq!(super::native_actions(&ops, true), json!([]));
    ops.as_array_mut().unwrap().push(json!("window_messages"));
    assert_eq!(super::native_actions(&ops, true), json!(["click", "key"]));
    ops.as_array_mut().unwrap().push(json!("invoke_button"));
    assert_eq!(
        super::native_actions(&ops, true),
        json!(["invoke_button", "click", "key"])
    );
    assert_eq!(super::native_actions(&ops, false), json!([]));
    for i in 0..3 {
        let mut missing = ops.clone();
        missing.as_array_mut().unwrap().remove(i);
        assert_eq!(super::native_actions(&missing, true), json!([]));
    }
    for action in [
        json!({"type":"click","x":1,"y":2}),
        json!({"type":"key","key":"W"}),
    ] {
        let mut args = json!({"session":native(),"process_exe":"demo.exe","action":action});
        assert!(prepare("game_input", &mut args.clone()).is_err());
        args["confirm_input"] = json!(true);
        assert!(matches!(
            prepare("game_input", &mut args.clone())?,
            Route::Window
        ));
        args["actions"] = json!([]);
        assert!(prepare("game_input", &mut args).is_err());
    }
    Ok(())
}

#[test]
fn old_calls_and_explicit_yomori_keep_their_own_entry() -> Result<()> {
    for (name, mut args) in [
        ("game_targets", json!({"scope":"all"})),
        ("game_connect", json!({"channel_id":"a"})),
        ("game_view", json!({"target":"alias"})),
        ("game_input", json!({"channel":"demo"})),
        ("script_tasks", json!({"skills":true,"channel_id":"a"})),
        ("script_run", json!({"action":"help"})),
        ("script_patrol", json!({"action":"status"})),
    ] {
        let original = args.clone();
        assert!(matches!(prepare(name, &mut args)?, Route::Legacy));
        args[if name.starts_with("script_") {
            "provider"
        } else {
            "backend"
        }] = json!("yomori");
        assert!(matches!(prepare(name, &mut args)?, Route::Legacy));
        assert_eq!(args, original);
    }
    assert_eq!(
        dispatch("script_run", json!({"provider":"yomori","action":"help"}))?["offline"],
        true
    );
    let mut search = json!({"provider":"wikipedia","query":"test"});
    assert!(matches!(
        prepare("guide_search", &mut search)?,
        Route::Legacy
    ));
    assert_eq!(search["provider"], "wikipedia");
    Ok(())
}

#[test]
fn explicit_sessions_never_reach_legacy_dispatch() -> Result<()> {
    for mut args in [
        json!({}),
        json!({"backend":"native"}),
        json!({"activity_id":"check"}),
    ] {
        assert!(matches!(
            prepare("game_targets", &mut args)?,
            Route::NativeStatus
        ));
    }
    for mut args in [json!({"backend":"yomori"}), json!({"channel_id":"old"})] {
        assert!(matches!(prepare("game_targets", &mut args)?, Route::Legacy));
    }
    assert!(matches!(
        prepare("game_targets", &mut json!({"scope":"native_agent"}))?,
        Route::Agent
    ));
    assert!(matches!(
        prepare(
            "game_targets",
            &mut json!({"scope":"native_targets","session":native()})
        )?,
        Route::Targets(_)
    ));
    assert!(matches!(
        prepare("game_targets", &mut json!({"scope":"multi"}))?,
        Route::Multi
    ));
    assert!(matches!(
        prepare(
            "game_connect",
            &mut json!({"session":multi(),"confirm_connect":true})
        )?,
        Route::Plan(_)
    ));
    for name in [
        "game_view",
        "game_wait",
        "game_observe",
        "game_input",
        "game_align",
        "game_navigate",
        "event_watch",
        "event_execute",
    ] {
        let mut args = json!({"session":native(),"process_exe":"demo.exe"});
        match name {
            "game_wait" => args["until"] = json!("stable"),
            "game_navigate" => args["mode"] = json!("turn_to_heading"),
            "game_input" => {
                args["action"] = json!({"type":"key","key":"A"});
                args["confirm_input"] = json!(true);
            }
            "event_watch" | "event_execute" => {
                args["pack"] = json!("demo");
                args["digest"] = json!("a".repeat(64));
                if name == "event_execute" {
                    args["confirm_input"] = json!(true);
                }
            }
            _ => (),
        }
        let route = prepare(name, &mut args)?;
        if matches!(name, "game_view" | "game_wait" | "game_observe") {
            assert!(matches!(route, Route::Frames));
        } else {
            assert!(matches!(route, Route::Window));
        }
        args["channel_id"] = json!("a");
        assert!(prepare(name, &mut args).is_err());
    }
    Ok(())
}

#[test]
fn malformed_and_mixed_selectors_fail_before_measurement_or_connection() {
    for pin in [
        Value::Null,
        json!("native"),
        json!({}),
        multi(),
        json!({"backend":"native","session_id":7}),
        json!({"backend":"native","session_id":"7","session_generation":"a".repeat(32)}),
        json!({"backend":"native","session_id":0,"session_generation":"a".repeat(32)}),
        json!({"backend":"native","session_id":7,"session_generation":1}),
        json!({"backend":"native","session_id":7,"session_generation":"g".repeat(32)}),
        json!({"backend":"native","session_id":7,"session_generation":"a".repeat(32),"port":1}),
    ] {
        assert!(
            prepare(
                "game_view",
                &mut json!({"session":pin,"process_exe":"demo.exe"})
            )
            .is_err()
        );
    }
    for (name, mut args) in [
        (
            "game_targets",
            json!({"scope":"native_agent","session":native()}),
        ),
        ("game_targets", json!({"scope":"native_targets"})),
        (
            "game_targets",
            json!({"scope":"registered","session":native()}),
        ),
        ("game_targets", json!({"scope":"native","backend":"yomori"})),
        (
            "game_targets",
            json!({"scope":"multi","include_yomori_tools":false}),
        ),
        (
            "game_targets",
            json!({"scope":"native_agent","auto_connect":false}),
        ),
        (
            "game_connect",
            json!({"session":native(),"confirm_connect":true}),
        ),
        ("game_connect", json!({"session":multi()})),
        (
            "game_connect",
            json!({"session":multi(),"confirm_connect":true,"disconnect":false}),
        ),
        ("game_connect", json!({"confirm_connect":true})),
        ("game_view", json!({"backend":"native","target":"a"})),
        (
            "game_view",
            json!({"backend":"yomori","session":native(),"process_exe":"demo.exe"}),
        ),
        ("game_view", json!({"backend":null})),
        ("game_view", json!({"session":native()})),
        (
            "game_view",
            json!({"session":native(),"process_exe":"demo.exe","activity_id":"smlx-old"}),
        ),
        (
            "game_input",
            json!({"session":native(),"process_exe":"demo.exe","force":false}),
        ),
        (
            "event_watch",
            json!({"pack":"demo","session":native(),"process_exe":"demo.exe","experiment":{}}),
        ),
        (
            "event_execute",
            json!({"pack":"demo","session":native(),"process_exe":"demo.exe","watch_id":"old"}),
        ),
        ("event_handoff", json!({"session":native()})),
        ("event_record", json!({"region":[],"backend":"native"})),
        ("script_tasks", json!({"session":native()})),
        ("script_tasks", json!({"action":"list"})),
        ("script_run", json!({"provider":"yomori","action":"track"})),
        (
            "script_tasks",
            json!({"action":"inventory","channel_id":"a"}),
        ),
        (
            "script_tasks",
            json!({"provider":"yomori","action":"inventory"}),
        ),
        (
            "script_tasks",
            json!({"provider":"yomori","action":"inventory","channel_id":"a","day":"today"}),
        ),
        (
            "script_tasks",
            json!({"provider":"yomori","action":"inventory","channel_id":"a","session":native()}),
        ),
        (
            "script_tasks",
            json!({"provider":"builtin","session":multi()}),
        ),
        (
            "script_tasks",
            json!({"provider":"builtin","session":native(),"channel_id":"a"}),
        ),
        (
            "script_run",
            json!({"provider":"yomori","action":"status","session":native()}),
        ),
        (
            "script_patrol",
            json!({"provider":"builtin","session":native(),"action":"track","run_id":"demo","channel_id":"a"}),
        ),
        (
            "script_tasks",
            json!({"provider":"builtin","session":native(),"skills":false}),
        ),
        (
            "script_run",
            json!({"provider":"builtin","session":native(),"full":true}),
        ),
        (
            "script_run",
            json!({"provider":"builtin","session":native(),"action":"stop"}),
        ),
        (
            "script_run",
            json!({"provider":"builtin","session":native(),"task":"one","task_id":"two","task_digest":"a".repeat(64),"confirm_input":true}),
        ),
        (
            "script_run",
            json!({"provider":"builtin","session":native(),"task":"demo","digest":"a".repeat(64),"confirm_input":true}),
        ),
        (
            "script_run",
            json!({"provider":"builtin","session":native(),"task":"demo","task_digest":"a".repeat(64)}),
        ),
        (
            "script_run",
            json!({"provider":"builtin","session":native(),"action":"stop","run_id":"demo"}),
        ),
        (
            "game_connect",
            json!({"session":{"backend":"multi","session_id":"multi-7","session_generation":1},"confirm_connect":true}),
        ),
        (
            "game_connect",
            json!({"session":{"backend":"multi","session_id":"multi-07","session_generation":"b".repeat(64)},"confirm_connect":true}),
        ),
        (
            "event_watch",
            json!({"session":native(),"process_exe":"demo.exe","pack":"smlx-old","digest":"a".repeat(64)}),
        ),
        (
            "event_execute",
            json!({"session":native(),"process_exe":"demo.exe","pack":"demo","digest":"a".repeat(64)}),
        ),
        (
            "daily_update",
            json!({"action":"help","provider":"builtin"}),
        ),
    ] {
        assert!(prepare(name, &mut args).is_err(), "{name}: {args}");
    }
}

#[test]
fn invalid_providers_never_select_a_default() {
    for provider in [json!("automas"), Value::Null, json!(false), json!("other")] {
        for (name, mut args) in [
            ("script_tasks", json!({})),
            (
                "script_tasks",
                json!({"action":"inventory","channel_id":"a"}),
            ),
            ("script_run", json!({"action":"help"})),
            (
                "script_run",
                json!({"action":"start","task":"demo","channel_id":"a","confirm_input":true}),
            ),
            ("script_patrol", json!({"action":"status","run_id":"demo"})),
            ("script_tasks", json!({"session":native(),"port":1234})),
        ] {
            args["provider"] = provider.clone();
            let original = args.clone();
            assert!(prepare(name, &mut args).is_err());
            // Exercise route selection itself, independently of schema validation.
            let Err(error) = super::select(name, &mut args) else {
                panic!("unexpected route: {name} {args}");
            };
            assert!(error.to_string().contains("script provider"));
            assert_eq!(args, original);
        }
    }
}

#[test]
fn providers_keep_the_original_tool_and_normalize_only_supported_options() -> Result<()> {
    for (name, mut args, action) in [
        (
            "script_tasks",
            json!({"provider":"builtin","session":native()}),
            "list",
        ),
        (
            "script_run",
            json!({"provider":"builtin","session":native(),"task":"demo","task_digest":"b".repeat(64),"confirm_input":true}),
            "start",
        ),
        (
            "script_patrol",
            json!({"provider":"builtin","session":native(),"action":"status","run_id":"a".repeat(32)}),
            "status",
        ),
        (
            "script_run",
            json!({"provider":"builtin","session":native(),"action":"stop","run_id":"demo","confirm_input":true}),
            "stop",
        ),
        (
            "script_patrol",
            json!({"provider":"builtin","session":native(),"action":"track","run_id":"demo"}),
            "track",
        ),
        (
            "script_tasks",
            json!({"provider":"yomori","action":"inventory","channel_id":"a"}),
            "inventory",
        ),
        (
            "script_tasks",
            json!({"provider":"yomori","action":"inventory","channel_id":"a","day":"2027-01-01","rule":"daily","expected_revision":4}),
            "inventory",
        ),
    ] {
        let provider = args["provider"].clone();
        assert!(matches!(prepare(name, &mut args)?, Route::Provider));
        assert_eq!(args["provider"], provider);
        assert_eq!(args["action"], action);
        if action == "start" {
            let mut alias = json!({"provider":"builtin","session":native(),"action":"start","task_id":"demo","digest":"b".repeat(64),"confirm_input":true});
            assert!(matches!(prepare(name, &mut alias)?, Route::Provider));
            assert_eq!(args, alias);
        }
    }
    Ok(())
}

#[test]
fn tools_call_rejects_cross_backend_request_before_trial_or_adapter() {
    let reply = handle(&json!({"jsonrpc":"2.0","id":17,"method":"tools/call",
        "params":{"name":"event_watch","arguments":{"session":native(),"process_exe":"demo.exe",
        "pack":"demo","experiment":{},"channel_id":"a"}}}))
    .unwrap();
    let result = &reply["result"];
    assert_eq!(result["isError"], true);
    assert!(
        result["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("conflicting native")
    );
}

#[cfg(not(windows))]
#[test]
fn unavailable_native_capture_does_not_retry_yomori() {
    let err = dispatch(
        "game_view",
        json!({"session":native(),"process_exe":"demo.exe"}),
    )
    .unwrap_err();
    assert!(err.to_string().contains("unsupported: native D3D11"));
}

#[cfg(not(windows))]
#[test]
fn unavailable_builtin_tasks_do_not_retry_yomori() {
    let err = dispatch(
        "script_tasks",
        json!({"provider":"builtin","session":native()}),
    )
    .unwrap_err();
    assert!(
        err.to_string()
            .contains("native script provider is unsupported")
    );
}

#[test]
fn native_queue_requires_explicit_order_identity_and_confirmation() -> Result<()> {
    let row = json!({"task_id":"one","digest":"a".repeat(64)});
    let req = json!({"provider":"builtin","session":native(),"action":"queue","items":[row,{"task_id":"two","digest":"b".repeat(64)}],"confirm_input":true});
    let mut valid = req.clone();
    assert!(matches!(
        prepare("script_run", &mut valid)?,
        Route::Provider
    ));
    assert_eq!(req, valid);
    for (key, value) in [
        ("provider", json!("yomori")),
        ("session", multi()),
        ("confirm_input", json!(false)),
        ("channel_id", json!("demo")),
        ("items", json!([])),
        ("items", json!([row, row])),
        (
            "items",
            json!([{ "task_id":"one", "digest":"a".repeat(64), "path":"file" }]),
        ),
        ("items", json!([{"task_id":"one"}])),
    ] {
        let mut bad = req.clone();
        bad[key] = value;
        assert!(prepare("script_run", &mut bad).is_err(), "{key}");
    }
    for action in ["queue_status", "queue_stop"] {
        let mut args = json!({"provider":"builtin","session":native(),"action":action,"batch_id":"d".repeat(32)});
        if action == "queue_stop" {
            assert!(prepare("script_run", &mut args).is_err());
            args["confirm_input"] = json!(true);
        }
        assert!(matches!(prepare("script_run", &mut args)?, Route::Provider));
        args["run_id"] = json!("wrong");
        assert!(prepare("script_run", &mut args).is_err());
    }
    Ok(())
}

#[test]
fn unbound_discovery_never_selects_a_controller() -> Result<()> {
    assert!(matches!(
        prepare("script_tasks", &mut json!({}))?,
        Route::Installed
    ));
    assert!(matches!(
        prepare("game_targets", &mut json!({"include_yomori_tools": false}))?,
        Route::NativeStatus
    ));
    for (tool, mut args) in [
        ("game_targets", json!({"process_exe":"demo.exe"})),
        ("game_view", json!({"process_exe":"demo.exe"})),
        ("game_connect", json!({})),
        ("script_tasks", json!({"skills":true})),
        ("script_run", json!({"action":"status"})),
    ] {
        assert!(prepare(tool, &mut args).is_err());
        args[if tool.starts_with("game_") {
            "backend"
        } else {
            "provider"
        }] = json!("yomori");
        assert!(matches!(prepare(tool, &mut args)?, Route::Legacy));
    }
    Ok(())
}

#[test]
fn unbound_trial_lookup_cannot_become_a_dispatch() -> Result<()> {
    let mut args = json!({"pack":"demo", "digest":"b".repeat(64), "activity_id":"smlx-r2",
        "experiment":{"round_id":"r2"}, "trial_id":"76477e16-5ca9-40e9-a0eb-c4619497d281"});
    assert!(matches!(
        prepare("event_execute", &mut args)?,
        Route::TrialReceipt
    ));
    args["confirm_input"] = json!(true);
    assert!(prepare("event_execute", &mut args).is_err());
    Ok(())
}

#[test]
fn step_review_calendar_and_patrol_never_fall_through_to_legacy() -> Result<()> {
    for name in ["game_navigate", "game_align", "event_execute"] {
        let mut args = json!({"session":native(),"process_exe":"demo.exe","review_steps":true,"confirm_input":true});
        if name == "game_navigate" {
            args["mode"] = json!("minimap_approach");
        }
        if name == "event_execute" {
            args["pack"] = json!("demo");
            args["digest"] = json!("a".repeat(64));
        }
        assert!(matches!(prepare(name, &mut args)?, Route::Window));
        let mut old = args.clone();
        old.as_object_mut().unwrap().remove("session");
        old["channel_id"] = json!("old");
        assert!(prepare(name, &mut old).is_err());
        args.as_object_mut().unwrap().remove("confirm_input");
        assert!(prepare(name, &mut args).is_err());
    }
    let mut a = json!({"provider":"builtin","session":native(),"day":"today"});
    assert!(matches!(prepare("script_tasks", &mut a)?, Route::Provider));
    a["day"] = json!("../other");
    assert!(prepare("script_tasks", &mut a).is_err());
    let mut watch = json!({"provider":"builtin","session":native(),"action":"queue_watch","batch_id":"b".repeat(32),"timeout_secs":15});
    assert!(matches!(
        prepare("script_patrol", &mut watch)?,
        Route::Provider
    ));
    watch["confirm_input"] = json!(true);
    assert!(prepare("script_patrol", &mut watch).is_err());
    assert!(
        prepare(
            "script_patrol",
            &mut json!({"provider":"yomori","action":"queue_watch","batch_id":"b".repeat(32)})
        )
        .is_err()
    );
    Ok(())
}
