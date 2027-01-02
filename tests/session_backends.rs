//! CLI-only regression tests. Never start a controller, a child agent or an MCP server.
use serde_json::{Value, json};
use std::{fs, path::Path, process::Command};

fn cli(home: &Path, args: &[&str], success: bool) -> String {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_savemyliver"));
    cmd.env_clear();
    if let Some(root) = std::env::var_os("SystemRoot") {
        cmd.env("SystemRoot", root);
    }
    let out = cmd
        .current_dir(home)
        .env("SML_HOME", home)
        .env("SML_PACKS", home.join("packs"))
        .env("HOME", home)
        .env("USERPROFILE", home)
        .env("LOCALAPPDATA", home)
        // Local::new rejects zero before even constructing the HTTP client.
        .env("SML_YOMORI_PORT", "0")
        .args(args)
        .output()
        .unwrap();
    assert_eq!(out.status.success(), success, "{args:?}: {out:?}");
    if success {
        String::from_utf8(out.stdout).unwrap()
    } else {
        assert!(out.stdout.is_empty(), "{args:?}: {out:?}");
        String::from_utf8(out.stderr).unwrap()
    }
}

fn call(home: &Path, name: &str, args: Value) -> Value {
    serde_json::from_str(&cli(home, &["call", name, &args.to_string()], true)).unwrap()
}

#[test]
fn mixed_selectors_fail_before_metering_or_adapter_dispatch() {
    let home = tempfile::tempdir().unwrap();
    let native = json!({"backend":"native","session_id":9,"session_generation":"d".repeat(32)});
    let multi =
        json!({"backend":"multi","session_id":"multi-9","session_generation":"e".repeat(64)});
    let mut bad_generation = multi.clone();
    bad_generation["session_generation"] = json!("E".repeat(64));

    // A second, independent guard: even if routing accepts a bad selector,
    // usage must reject ungrouped host_tokens before any adapter can run.
    for (name, mut args, expected) in [
        (
            "game_targets",
            json!({"backend":"multi","scope":"native_agent"}),
            "conflicting backend",
        ),
        (
            "game_view",
            json!({"backend":"native","session":native,"process_exe":"demo.exe","auto_connect":false}),
            "conflicting native selectors",
        ),
        (
            "game_connect",
            json!({"backend":"multi","session":multi,"confirm_connect":true,"channel":"demo"}),
            "multi requires only session",
        ),
        (
            "game_connect",
            json!({"backend":"multi","session":bad_generation,"confirm_connect":true}),
            "invalid session ID or generation",
        ),
        (
            "script_patrol",
            json!({"provider":"builtin","session":native,"action":"track","run_id":"demo","channel_id":"demo"}),
            "unexpected builtin run options",
        ),
        (
            "script_tasks",
            json!({"provider":"automas"}),
            "invalid or unknown argument",
        ),
        (
            "script_run",
            json!({"provider":"automas","action":"status","channel_id":"demo"}),
            "invalid or unknown argument",
        ),
        (
            "script_patrol",
            json!({"provider":null,"action":"status"}),
            "invalid or unknown argument",
        ),
        (
            "script_tasks",
            json!({"provider":"automas","session":native}),
            "invalid or unknown argument",
        ),
        (
            "script_run",
            json!({"action":"snapshot"}),
            "invalid or unknown argument",
        ),
        (
            "script_tasks",
            json!({"provider":"builtin","session":multi}),
            "unexpected session backend",
        ),
        (
            "script_run",
            json!({"provider":"yomori","action":"status","session":native}),
            "unsupported Yomori script options",
        ),
        (
            "script_tasks",
            json!({"provider":"builtin","session":native}),
            "host_tokens needs activity_id",
        ),
    ] {
        args["host_tokens"] = json!(1);
        let err = cli(home.path(), &["call", name, &args.to_string()], false);
        assert!(err.contains(expected), "{name} {args}: {err}");
    }
}

#[test]
fn unavailable_yomori_does_not_switch_default_backends() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    for args in [
        &["call", "game_targets", r#"{"scope":"all"}"#][..],
        &["call", "game_targets", r#"{"backend":"yomori"}"#],
        &["call", "script_tasks", r#"{"provider":"yomori"}"#],
    ] {
        let err = cli(home, args, false);
        assert!(err.contains("invalid port"), "{args:?}: {err}");
    }

    #[cfg(not(windows))]
    {
        let doctor: Value = serde_json::from_str(&cli(home, &["doctor"], true)).unwrap();
        assert_eq!(doctor, call(home, "game_targets", json!({})));
        assert_eq!(doctor["backend"], "native");
        assert_eq!(doctor["state"], "unsupported");
    }
    // Legacy offline paths still work with the same unusable controller.
    let targets = json!({"fixture":{"channel_id":"offline"}});
    fs::create_dir_all(home.join("local")).unwrap();
    fs::write(home.join("local/targets.json"), targets.to_string()).unwrap();
    let registered = call(home, "game_targets", json!({"scope":"registered"}));
    assert_eq!(registered["targets"], targets);
    assert_eq!(
        registered,
        call(
            home,
            "game_targets",
            json!({"backend":"yomori","scope":"registered"})
        )
    );
    let installed = call(home, "script_tasks", json!({}));
    assert_eq!(installed["provider"], "builtin");
    assert_eq!(installed["inventory"], "installed");
    assert_eq!(installed["tasks"], json!([]));
    assert_eq!(installed["input_authorized"], false);
    assert_eq!(installed["session_verified"], false);
    for name in ["game_connect", "game_view", "game_input", "script_run"] {
        let err = cli(home, &["call", name, "{}"], false);
        assert!(!err.contains("invalid port"), "{name}: {err}");
    }
    let help = call(home, "script_run", json!({"action":"help"}));
    assert!(help["wait_events"].is_string());
    assert_eq!(
        help,
        call(
            home,
            "script_run",
            json!({"provider":"yomori","action":"help"})
        )
    );
}

#[test]
fn cli_advertises_additive_selectors_without_requiring_legacy_callers_to_opt_in() {
    let home = tempfile::tempdir().unwrap();
    let help = cli(home.path(), &["--help"], true);
    assert!(!help.contains("native-panel"));
    for command in ["yomori-launch", "native-window-agent"] {
        assert!(help.contains(command), "{command} missing: {help}");
    }
    let tools: Vec<Value> = serde_json::from_str(&cli(home.path(), &["tools"], true)).unwrap();
    let schema = |name: &str| &tools.iter().find(|t| t["name"] == name).unwrap()["inputSchema"];
    for (name, legacy, selector, added) in [
        ("game_targets", "channel_id", "backend", "native"),
        ("game_connect", "target", "backend", "multi"),
        ("game_view", "channel", "backend", "native"),
        ("script_tasks", "game_name", "provider", "builtin"),
        ("script_run", "task", "provider", "builtin"),
    ] {
        let spec = schema(name);
        assert_eq!(spec["required"], json!([]), "{name}");
        let props = &spec["properties"];
        assert_eq!(props[legacy]["type"], "string", "{name}");
        let choices = props[selector]["enum"].as_array().unwrap();
        for choice in ["yomori", added] {
            assert!(choices.contains(&json!(choice)), "{name}: {choice}");
        }
    }
    for name in ["script_tasks", "script_run", "script_patrol"] {
        let props = &schema(name)["properties"];
        assert_eq!(props["provider"]["enum"], json!(["yomori", "builtin"]));
        assert!(
            !props["action"]["enum"]
                .as_array()
                .unwrap()
                .contains(&json!("snapshot"))
        );
    }
    let actions = schema("script_run")["properties"]["action"]["enum"]
        .as_array()
        .unwrap();
    for action in [
        "help",
        "wait_events",
        "handoff",
        "track",
        "queue",
        "queue_status",
        "queue_stop",
    ] {
        assert!(actions.contains(&json!(action)), "missing {action}");
    }
}

#[test]
fn automation_agent_rejects_extra_arguments_without_starting() {
    let home = tempfile::tempdir().unwrap();
    let err = cli(
        home.path(),
        &["native-automation-agent", "--unexpected"],
        false,
    );
    let expected = if cfg!(windows) {
        "native-automation-agent takes no arguments"
    } else {
        "unknown command"
    };
    assert!(err.contains(expected), "{err}");
    assert_eq!(fs::read_dir(home.path()).unwrap().count(), 0);
}
