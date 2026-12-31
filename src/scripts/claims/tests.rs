use super::*;
use std::fs;

fn recipe(path: &Path, bytes: &[u8]) -> Value {
    json!({"config_path":path,"config_sha256":plugins::hash(bytes).to_uppercase(),"fields":{"work":[],"reward":["claim"]}})
}
const RAW: &[u8] = br#"{ "work": ["use"], "reward":["claim","other"], "option":false }"#;

#[test]
fn only_one_existing_selection_with_no_unreviewed_arrays() -> Result<()> {
    let r = recipe(Path::new("settings.json"), RAW);
    assert_eq!(
        store::reduce(RAW, &r)?,
        json!({"work":[],"reward":["claim"],"option":false})
    );
    assert!(store::reduce(b"{}", &r).is_err());
    for fields in [
        json!({"reward":["claim"]}),
        json!({"work":[],"reward":["new"]}),
        json!({"work":["use"],"reward":["claim"]}),
        json!({"work":[],"reward":[]}),
        json!({"option":[],"reward":["claim"]}),
    ] {
        let mut bad = r.clone();
        bad["fields"] = fields;
        assert!(store::reduce(RAW, &bad).is_err());
    }
    let dup = br#"{"reward":["claim"],"work":[],"work":["use"]}"#;
    assert!(store::reduce(dup, &recipe(Path::new("test.json"), dup)).is_err());
    Ok(())
}

#[test]
fn crash_backup_is_exclusive_and_restores_exact_bytes_after_reformatting() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    fs::create_dir(root.join("runs"))?;
    let p = root.join("test.json");
    fs::write(&p, RAW)?;
    let r = recipe(&p, RAW);
    let state = store::reserve(root, &r, &json!({"request":1}))?;
    assert!(require_settled(root).is_err());
    assert!(store::reserve(root, &r, &json!({"request":2})).is_err());
    assert_eq!(store::load(root)?, state);
    let reduced = fs::read(&p)?;
    fs::write(&p, b"{}")?;
    assert!(store::restore(root, &r, &state).is_err());
    assert_eq!(fs::read(&p)?, b"{}");
    let reformatted = serde_json::to_vec_pretty(&serde_json::from_slice::<Value>(&reduced)?)?;
    assert_ne!(reformatted, reduced);
    fs::write(&p, reformatted)?;
    store::restore(root, &r, &state)?;
    assert_eq!(fs::read(p)?, RAW);
    require_settled(root)
}

#[test]
fn stopped_is_not_release_and_idle_is_not_claim_exit() -> Result<()> {
    let b = Binding {
        channel: "a".into(),
        batch: "012345abcdef".into(),
        run: "a".repeat(32),
        task: "daily".into(),
    };
    let view = json!({"channelId":"a","batchId":b.batch,"currentTaskId":b.task,"runId":b.run,"currentRunId":b.run,"state":"stopped","taskState":"stopped","terminal":true,"gap":false,"scriptExited":true,"inputReleased":true,"inputOwner":"unknown","kind":"script"});
    source(&view, &b)?;
    for (k, v) in [
        ("inputReleased", Value::Null),
        ("scriptExited", json!(false)),
        ("inputOwner", json!("script")),
        ("gap", json!(true)),
        ("runId", json!("b".repeat(32))),
        ("currentTaskId", json!("other")),
        ("terminal", json!(false)),
    ] {
        let mut bad = view.clone();
        bad[k] = v;
        assert!(source(&bad, &b).is_err());
    }
    assert!(finished(&view, "daily").is_err());
    let mut end = json!({"gap":false,"state":"ended","kind":"finish","taskState":"ended","terminal":true,"inputOwner":"unknown","tasks":[{"kind":"script","taskId":"daily","runId":"b".repeat(32),"scriptExited":true,"state":"ended"},{"kind":"finish"}]});
    finished(&end, "daily")?;
    end["tasks"][0]["scriptExited"] = json!(false);
    assert!(finished(&end, "daily").is_err());
    Ok(())
}

#[test]
fn no_restore_or_dispatch_on_lost_receipt_or_live_claim() -> Result<()> {
    struct ReadOnly;
    impl Backend for ReadOnly {
        fn call(&self, name: &str, args: Value) -> Result<Value> {
            assert_eq!(name, "yomori_status");
            assert_eq!(args["view"], "run");
            Ok(
                json!({"channelId":"a","batchId":"abcdef012345","terminal":false,"state":"running","gap":false,"next_seq":1}),
            )
        }
    }
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    fs::create_dir(root.join("runs"))?;
    let p = root.join("test.json");
    fs::write(&p, RAW)?;
    let b = Binding {
        channel: "a".into(),
        batch: "012345abcdef".into(),
        run: "a".repeat(32),
        task: "daily".into(),
    };
    let r = recipe(&p, RAW);
    let mut state = store::reserve(root, &r, &json!({"request":1}))?;
    store::advance(root, &mut state, "sending", None)?;
    assert!(settle(root, &ReadOnly, &b, &r, &state).is_err());
    store::advance(root, &mut state, "submitted", Some("abcdef012345"))?;
    assert_eq!(settle(root, &ReadOnly, &b, &r, &state)?["restored"], false);
    assert!(pending(root)?);
    store::verify_config(&r, &state)
}
