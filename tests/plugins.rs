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
    let proposal = call(&stage);
    assert_eq!(proposal["input_authorized"], false);
    assert_eq!(context()["digest"], digest);
    let promote = ["plugin", "promote", proposal["candidate"].as_str().unwrap()];
    let saved = original.to_string();
    original["nodes"][0]["key"] = json!("f6");
    fs::write(&graph, original.to_string()).unwrap();
    run(home, &promote, false);
    fs::write(graph, saved).unwrap();
    assert_eq!(call(&promote)["digest"], proposal["watch"]["digest"]);
    assert_eq!(call(&["plugin", "rollback", "example"])["digest"], digest);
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
