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
