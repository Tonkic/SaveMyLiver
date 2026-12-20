use serde_json::{Value, json};
use std::{fs, process::Command};

#[test]
fn install_merges_once_and_refuses_a_conflicting_transport() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    let cfg = home.join(".pi/agent/mcp.json");
    let exe = env!("CARGO_BIN_EXE_savemyliver");
    let run = |args: &[&str]| {
        Command::new(exe)
            .env("USERPROFILE", home)
            .env("HOME", home)
            .env("SML_HOME", home)
            .current_dir(home)
            .args(args)
            .output()
            .unwrap()
    };

    // Universal auto mode does not create unwanted host folders on a fresh machine.
    let auto_out = run(&["install"]);
    assert!(auto_out.status.success());
    let auto_json: Value = serde_json::from_slice(&auto_out.stdout).unwrap();
    assert_eq!(auto_json["mode"], "auto");
    assert_eq!(auto_json["registered"], json!([]));
    assert_eq!(
        auto_json["standard_config"]["mcpServers"]["savemyliver"]["args"],
        json!(["mcp"])
    );
    assert!(!cfg.exists());

    // Universal mcp-config prints standard stdio JSON for any AI Agent host.
    let cfg_out = run(&["mcp-config", "standard"]);
    assert!(cfg_out.status.success());
    let cfg_json: Value = serde_json::from_slice(&cfg_out.stdout).unwrap();
    assert_eq!(cfg_json["mcpServers"]["savemyliver"]["command"], exe);
    assert_eq!(
        cfg_json["mcpServers"]["savemyliver"]["args"],
        json!(["mcp"])
    );

    // Explicit host registration (e.g. pi) creates, merges, backs up, and refuses conflicting transport.
    assert!(run(&["install", "pi"]).status.success());
    let mut old: Value = serde_json::from_slice(&fs::read(&cfg).unwrap()).unwrap();
    assert_eq!(old["mcpServers"]["savemyliver"]["args"], json!(["mcp"]));
    old["mcpServers"]["other"] = json!({"command":"example"});
    old["mcpServers"]["savemyliver"] = json!({"type":"stdio","command":"previous","timeout":120});
    fs::write(&cfg, old.to_string()).unwrap();
    let r: Value = serde_json::from_slice(&run(&["install", "pi"]).stdout).unwrap();
    assert_eq!(
        fs::read_to_string(r["backup"].as_str().unwrap()).unwrap(),
        old.to_string()
    );
    let result: Value = serde_json::from_slice(&fs::read(&cfg).unwrap()).unwrap();
    assert_eq!(result["mcpServers"]["other"], old["mcpServers"]["other"]);
    assert_eq!(result["mcpServers"]["savemyliver"]["timeout"], 120);
    assert_eq!(result["mcpServers"]["savemyliver"]["command"], exe);
    assert_eq!(
        serde_json::from_slice::<Value>(&run(&["install", "pi"]).stdout).unwrap()["changed"],
        false
    );

    // Custom JSON path works for any MCP host config file.
    let custom = home.join("custom-host-mcp.json");
    let custom_str = custom.display().to_string();
    assert!(run(&["install", &custom_str]).status.success());
    let custom_json: Value = serde_json::from_slice(&fs::read(&custom).unwrap()).unwrap();
    assert_eq!(custom_json["mcpServers"]["savemyliver"]["command"], exe);

    // Conflicting non-stdio transport is refused without overwriting.
    old["mcpServers"]["savemyliver"] = json!({"type":"http","url":"https://example.invalid"});
    fs::write(&cfg, old.to_string()).unwrap();
    assert!(!run(&["install", "pi"]).status.success());
    assert_eq!(fs::read_to_string(cfg).unwrap(), old.to_string());
}
