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
