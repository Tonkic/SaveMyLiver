use serde_json::{Value, json};
use std::{fs, process::Command};

#[test]
fn install_merges_once_and_refuses_a_conflicting_transport() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path();
    let cfg = home.join(".pi/agent/mcp.json");
    let exe = env!("CARGO_BIN_EXE_savemyliver");
    let install = || {
        Command::new(exe)
            .env("USERPROFILE", home)
            .env("HOME", home)
            .env("SML_HOME", home)
            .current_dir(home)
            .arg("install")
            .output()
            .unwrap()
    };
    assert!(install().status.success());
    let mut old: Value = serde_json::from_slice(&fs::read(&cfg).unwrap()).unwrap();
    assert_eq!(old["mcpServers"]["savemyliver"]["args"], json!(["mcp"]));
    old["mcpServers"]["other"] = json!({"command":"example"});
    old["mcpServers"]["savemyliver"] = json!({"type":"stdio","command":"previous","timeout":120});
    fs::write(&cfg, old.to_string()).unwrap();
    let r: Value = serde_json::from_slice(&install().stdout).unwrap();
    assert_eq!(
        fs::read_to_string(r["backup"].as_str().unwrap()).unwrap(),
        old.to_string()
    );
    let result: Value = serde_json::from_slice(&fs::read(&cfg).unwrap()).unwrap();
    assert_eq!(result["mcpServers"]["other"], old["mcpServers"]["other"]);
    assert_eq!(result["mcpServers"]["savemyliver"]["timeout"], 120);
    assert_eq!(result["mcpServers"]["savemyliver"]["command"], exe);
    assert_eq!(
        serde_json::from_slice::<Value>(&install().stdout).unwrap()["changed"],
        false
    );
    old["mcpServers"]["savemyliver"] = json!({"type":"http","url":"https://example.invalid"});
    fs::write(&cfg, old.to_string()).unwrap();
    assert!(!install().status.success());
    assert_eq!(fs::read_to_string(cfg).unwrap(), old.to_string());
}
