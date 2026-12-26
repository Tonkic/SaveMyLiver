use super::*;
use sha2::{Digest, Sha256};
use std::fs;

fn pair(frame: u32, ms: u32, color: u8) -> Value {
    let hash = format!("{:x}", Sha256::digest([color; 8 * 8 * 3]));
    json!({"frames":[frame,frame+1],"ms":[ms,ms+1],"sha256":[hash,hash]})
}

fn fixture() -> Value {
    json!({"schema":1,"authorized":true,"scope":"isolated_game","size":[100,80],"region":[0,0,8,8],
        "steps":[
            {"seq":1,"target":1,"at_ms":10,"hold_ms":30,"action":{"click":[1,2]},
             "dispatch":"confirmed","release":"confirmed","before":pair(1,1,1),"after":pair(3,50,2)},
            {"seq":2,"target":1,"at_ms":80,"hold_ms":30,"action":{"click":[50,50]},
             "button":{"region":[48,48,8,8],"sha256":["d".repeat(64),"d".repeat(64)]},
             "dispatch":"confirmed","release":"confirmed","before":pair(5,70,2),"after":pair(7,120,3)}]})
}

fn stage(home: &std::path::Path, bytes: &[u8]) -> Result<Value> {
    let inbox = home.join("demonstrations/inbox");
    fs::create_dir_all(&inbox)?;
    let id = format!("{:x}", Sha256::digest(bytes));
    fs::write(inbox.join(format!("{id}.json")), bytes)?;
    Ok(json!({"action":"import","id":id,"confirm_import":true}))
}

#[test]
fn import_review_and_simulate_without_a_controller() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let home = dir.path();
    let args = stage(home, &serde_json::to_vec_pretty(&fixture())?)?;
    let summary = run(home, &args)?;
    assert_eq!(summary, run(home, &args)?);
    assert_eq!(summary["total"], 2);
    assert!(summary.get("steps").is_none());
    assert_eq!(summary["source_verified"], false);
    let id = &summary["record_id"];
    let page = run(home, &json!({"action":"timeline","id":id,"limit":1}))?;
    assert_eq!(page["next_offset"], 1);
    assert!(page["steps"][0].get("before").is_none());
    let detail = run(home, &json!({"action":"step","id":id,"seq":2}))?;
    assert_eq!(detail["step"], fixture()["steps"][1]);
    let draft = run(home, &json!({"action":"draft","id":id}))?;
    assert_eq!(draft["input_authorized"], false);
    assert_eq!(draft["review_required"], true);
    assert_eq!(
        draft["graph"]["nodes"][1]["anchors"][0]["region"],
        json!([48, 48, 8, 8])
    );
    let replay = crate::modules::replay(json!({"graph":draft["graph"],"frames":[
        {"id":"a","hits":["s0"]},{"id":"b","hits":["s1"]},
        {"id":"c","hits":["s2"]},{"id":"d","hits":["s2"]}]}))?;
    assert_eq!(replay["reason"], "confirmed");
    assert_eq!(replay["graph_digest"], draft["digest"]);
    assert_eq!(replay["rewards_verified"], false);
    assert!(!home.join("runs").exists());
    Ok(())
}

#[test]
fn no_graph_across_evidence_gaps() -> Result<()> {
    for (path, value, reason) in [
        (
            "/steps/0/dispatch",
            json!("received"),
            "dispatch_unconfirmed",
        ),
        ("/steps/0/release", json!("unknown"), "release_unconfirmed"),
        (
            "/steps/0/action",
            json!("unsupported"),
            "unsupported_action",
        ),
        ("/steps/0/action", json!({"key":"esc"}), "key_not_terminal"),
        ("/steps/0/after", Value::Null, "missing_after"),
        ("/steps/0/before/frames", json!([1, 1]), "invalid_frames"),
        ("/steps/0/after/ms", json!([38, 39]), "invalid_frames"),
        ("/steps/0/after", pair(3, 50, 1), "unchanged_state"),
        ("/steps/1/before", pair(5, 70, 4), "discontinuous_state"),
        ("/steps/1/before", pair(3, 70, 2), "stale_frames"),
        ("/steps/1/after", pair(7, 120, 1), "repeated_state"),
        (
            "/steps/1/button/sha256/1",
            json!("c".repeat(64)),
            "unstable_button",
        ),
        ("/steps/1/button", Value::Null, "unanchored_click"),
        ("/steps/1/target", json!(2), "target_changed"),
        ("/steps/0/hold_ms", json!(2000), "unsupported_hold"),
    ] {
        let mut raw = fixture();
        *raw.pointer_mut(path).unwrap() = value;
        let record = parse(&serde_json::to_vec(&raw)?)?;
        let out = review(&record, &json!({"action":"draft"}))?;
        assert!(out.get("graph").is_none(), "{path}");
        assert!(out["issues"].to_string().contains(reason), "{path}: {out}");
    }
    Ok(())
}

#[test]
fn only_a_final_discrete_key_can_handoff() -> Result<()> {
    let mut raw = fixture();
    raw["steps"][1]["action"] = json!({"key":"esc"});
    raw["steps"][1].as_object_mut().unwrap().remove("button");
    let record = parse(&serde_json::to_vec(&raw)?)?;
    let draft = review(&record, &json!({"action":"draft"}))?;
    assert_eq!(draft["graph"]["nodes"][1]["skill"], "key_handoff");
    assert_eq!(draft["graph"]["nodes"][1]["next"], json!([]));
    assert_eq!(draft["graph"]["nodes"].as_array().unwrap().len(), 2);
    Ok(())
}

#[test]
fn reject_private_invalid_and_unconfirmed_imports() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let home = dir.path();
    let mut args = stage(home, &serde_json::to_vec(&fixture())?)?;
    args["confirm_import"] = json!(false);
    assert!(run(home, &args).is_err());
    args["confirm_import"] = json!(true);
    args["id"] = json!("../private");
    assert!(run(home, &args).is_err());
    for (path, value) in [
        ("/schema", json!(2)),
        ("/authorized", json!(false)),
        ("/scope", json!("desktop")),
        ("/size", json!([0, 80])),
        ("/region", json!([4294967295u32, 0, 8, 8])),
        ("/steps/1/seq", json!(1)),
        ("/steps/1/at_ms", json!(5)),
        ("/steps/1/action", json!({"click":[100,1]})),
        ("/steps/0/action", json!({"key":"private_text"})),
        ("/steps/0/action", json!({"type":"private_text"})),
        ("/steps/0/before/sha256/0", json!("private_text")),
    ] {
        let mut raw = fixture();
        *raw.pointer_mut(path).unwrap() = value;
        let args = stage(home, &serde_json::to_vec(&raw)?)?;
        let err = run(home, &args).unwrap_err().to_string();
        assert!(!err.contains("private_text"));
    }
    let mut raw = fixture();
    raw["steps"][0]["before"]["chat"] = json!("private_text");
    assert!(run(home, &stage(home, &serde_json::to_vec(&raw)?)?).is_err());
    assert!(run(home, &stage(home, &vec![b' '; store::LIMIT + 1])?).is_err());
    assert!(!home.join("demonstrations/records").exists());
    Ok(())
}

#[test]
fn pinned_imports_and_pages_fail_closed() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let home = dir.path();
    let args = stage(home, &serde_json::to_vec(&fixture())?)?;
    let records = home.join("demonstrations/records");
    fs::write(&records, b"blocked")?;
    assert!(run(home, &args).is_err());
    assert_eq!(fs::read(&records)?, b"blocked");
    fs::remove_file(&records)?;
    let summary = run(home, &args)?;
    let id = summary["record_id"].as_str().unwrap();
    for opts in [
        json!({"offset":-1}),
        json!({"limit":-1}),
        json!({"limit":33}),
        json!({"offset":2}),
    ] {
        let mut query = opts;
        query["id"] = json!(id);
        query["action"] = json!("timeline");
        assert!(run(home, &query).is_err());
    }
    let dest = records.join(format!("{id}.json"));
    fs::write(&dest, b"changed")?;
    assert!(run(home, &json!({"id":id,"action":"draft"})).is_err());
    assert!(run(home, &args).is_err());
    assert_eq!(fs::read(dest)?, b"changed");
    Ok(())
}

#[cfg(unix)]
#[test]
fn redirected_inbox_is_not_a_record_source() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let home = dir.path();
    let args = stage(home, &serde_json::to_vec(&fixture())?)?;
    let inbox = home.join("demonstrations/inbox");
    let other = home.join("other");
    fs::rename(&inbox, &other)?;
    std::os::unix::fs::symlink(other, inbox)?;
    assert!(run(home, &args).is_err());
    Ok(())
}

#[test]
fn long_timeline_is_not_a_truncated_script() -> Result<()> {
    let mut raw = fixture();
    let mut steps = Vec::new();
    for i in 0..65u32 {
        let mut step = raw["steps"][0].clone();
        step["seq"] = json!(i + 1);
        step["at_ms"] = json!(i * 100 + 10);
        step["before"] = pair(i * 4 + 1, i * 100 + 1, i as u8);
        step["after"] = pair(i * 4 + 3, i * 100 + 50, i as u8 + 1);
        steps.push(step);
    }
    raw["steps"] = Value::Array(steps);
    let record = parse(&serde_json::to_vec(&raw)?)?;
    let out = review(&record, &json!({"action":"draft"}))?;
    assert_eq!(out["blocked_steps"], 33);
    assert_eq!(out["issues_truncated"], true);
    assert_eq!(out["issues"][0]["seq"], 33);
    assert!(out.get("graph").is_none());
    let last = review(&record, &json!({"action":"timeline","offset":64}))?;
    assert_eq!(last["steps"][0]["seq"], 65);
    assert_eq!(last["steps"][0]["issues"], json!(["draft_budget"]));
    assert!(last["next_offset"].is_null());
    Ok(())
}
