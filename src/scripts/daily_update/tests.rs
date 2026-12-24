use super::*;
use std::cell::RefCell;

struct Fake {
    inventory: RefCell<Value>,
    status: RefCell<Value>,
    writes: RefCell<Vec<Value>>,
    lose_reply: bool,
}

fn entry() -> Value {
    json!({"projectId":"demo","entry":{"entryId":"E1","version":"v1","managed":true,
        "path":"PRIVATE","needsManualSetup":false,"presets":[{"presetId":"demo:daily"},{"presetId":"demo:other"}]}})
}

fn task() -> Value {
    json!({"taskId":"T1","taskRef":"R1","channelId":"one","projectId":"demo",
        "presetId":"demo:daily","enabled":false,"path":"PRIVATE","args":"PRIVATE"})
}

impl Fake {
    fn new() -> Self {
        Self {
            inventory: RefCell::new(json!({"revision":1,"entries":[],"tasks":[]})),
            status: RefCell::new(
                json!({"controlAllowed":true,"queue":{"isRunning":false,"hasAbnormal":false},
                "channels":[{"id":"one","state":"Connected","mcpReady":true,"agentOnline":true}]}),
            ),
            writes: RefCell::default(),
            lose_reply: false,
        }
    }
}

impl Backend for Fake {
    fn call(&self, name: &str, args: Value) -> Result<Value> {
        if name == "yomori_status" {
            return Ok(self.status.borrow().clone());
        }
        assert_eq!(name, "yomori_scripts");
        match args["action"].as_str().unwrap() {
            "catalog" => Ok(
                json!({"projects":[{"projectId":"demo","game":"Demo","presets":[{"presetId":"demo:daily"}]}]}),
            ),
            "installed" => Ok(self.inventory.borrow().clone()),
            "inspect" => {
                assert_eq!(args["operationId"], "OP");
                let done = self.status.borrow()["download_done"] == true;
                Ok(json!({"status":if done {"completed"} else {"running"},"details":"PRIVATE"}))
            }
            action => {
                self.writes.borrow_mut().push(args.clone());
                if self.lose_reply {
                    anyhow::bail!("PRIVATE");
                }
                match action {
                    "download" | "update" => Ok(json!({"operationId":"OP"})),
                    "task_create" => {
                        assert_eq!(args["enabled"], false);
                        self.inventory.borrow_mut()["tasks"] = json!([task()]);
                        Ok(json!({"taskId":"T1"}))
                    }
                    "task_update" => {
                        assert_eq!(args["taskId"], "T1");
                        assert_eq!(args["taskRef"], "R1");
                        self.inventory.borrow_mut()["tasks"][0]["presetId"] =
                            args["presetId"].clone();
                        Ok(json!({"taskId":"T1"}))
                    }
                    _ => panic!("unexpected action: {action}"),
                }
            }
        }
    }
}

fn preview() -> Value {
    json!({"action":"preview","channel_id":"one","recipe":{"format":1,"project_id":"demo","preset_id":"demo:daily"}})
}

fn approve(mut request: Value, result: &Value) -> Value {
    request["action"] = json!("apply");
    request["confirm_update"] = json!(true);
    request["digest"] = result["digest"].clone();
    request
}

#[test]
fn hints_follow_the_actual_step_without_changing_the_preview() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let api = Fake::new();
    let call = |args: Value| execute(&api, dir.path(), 23100, &args).map(contract::guide);
    let view = call(preview())?;
    assert_eq!(view["next"], "apply");
    assert!(view["hint"].as_str().unwrap().contains("confirm_update"));
    assert!(view.get("confirm_update").is_none());
    assert_eq!(
        view["digest"],
        execute(&api, dir.path(), 23100, &preview())?["digest"]
    );
    *api.inventory.borrow_mut() = json!({"entries":[entry()],"tasks":[task()]});
    let bound = call(preview())?;
    assert_eq!(bound["next"], "review_in_yomori");
    assert!(!bound["hint"].as_str().unwrap().contains("apply"));
    api.status.borrow_mut()["channels"][0]["agentOnline"] = json!(false);
    assert_eq!(
        call(json!({"action":"discover"}))?["next"],
        "connect_channel_in_yomori"
    );
    assert!(api.writes.borrow().is_empty());
    Ok(())
}

#[test]
fn cold_start_resumes_download_then_creates_once() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let api = Fake::new();
    let call = |args: Value| execute(&api, root, 23100, &args);
    let plan = call(preview())?;
    assert_eq!(plan["change"], "download");
    let apply = approve(preview(), &plan);
    assert!(call(apply.clone()).is_err());
    repair::configure_access_mode_in(root, "full")?;
    let pending = call(apply.clone())?;
    assert_eq!(pending["operation_id"], "OP");
    assert_ne!(pending["digest"], plan["digest"]);
    assert!(require_settled(root).is_err());
    assert!(patrol::guard_raw(root, &api, &json!({})).is_err());
    assert!(call(apply).is_err());
    let waiting = call(json!({"action":"status"}))?;
    assert_eq!(waiting["state"], "running");
    assert_eq!(waiting["next"], "status");
    assert!(!waiting.to_string().contains("PRIVATE"));
    assert_eq!(api.writes.borrow().len(), 1);
    api.inventory.borrow_mut()["entries"] = json!([entry()]);
    let resolved = call(
        json!({"action":"resolve","digest":pending["digest"],"confirm_update":true,"confirm_resolved":true}),
    );
    assert!(resolved.is_err(), "still running");
    api.status.borrow_mut()["download_done"] = json!(true);
    let finished = contract::guide(call(json!({"action":"status"}))?);
    assert_eq!(finished["next"], "resolve");
    assert!(
        finished["hint"]
            .as_str()
            .unwrap()
            .contains("confirm_resolved")
    );
    assert!(call(json!({"action":"resolve","digest":plan["digest"],"confirm_update":true,"confirm_resolved":true})).is_err());
    call(
        json!({"action":"resolve","digest":pending["digest"],"confirm_update":true,"confirm_resolved":true}),
    )?;
    require_settled(root)?;
    let plan = call(preview())?;
    assert_eq!(plan["change"], "task_create");
    assert_eq!(call(approve(preview(), &plan))?["verified"], true);
    let current = call(preview())?;
    assert_eq!(current["change"], "none");
    assert_eq!(current["enabled"], false);
    assert_eq!(api.writes.borrow().len(), 2);
    let discovery = call(json!({"action":"discover"}))?;
    assert_eq!(discovery["tasks"][0]["recipe"], preview()["recipe"]);
    assert!(!discovery.to_string().contains("PRIVATE"));
    Ok(())
}

#[test]
fn scoped_or_conflicting_idle_cannot_authorize_a_shared_update() -> Result<()> {
    let dir = tempfile::tempdir()?;
    repair::configure_access_mode_in(dir.path(), "full")?;
    let api = Fake::new();
    let call = |args: Value| execute(&api, dir.path(), 23100, &args);
    let mut baseline = api.status.borrow().clone();
    baseline["channels"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id":"two"}));
    *api.status.borrow_mut() = baseline.clone();
    let apply = approve(preview(), &call(preview())?);
    let idle = json!({"isRunning":false,"hasAbnormal":false});
    for owner in ["one", "two"] {
        api.status.borrow_mut()["queue"]["channelId"] = json!(owner);
        assert!(call(apply.clone()).is_err());
    }
    *api.status.borrow_mut() = baseline.clone();
    api.status.borrow_mut()["queue"]["currentTaskId"] = json!("bad id");
    assert!(call(apply.clone()).is_err());
    *api.status.borrow_mut() = baseline;
    api.status.borrow_mut()["queue"]["channelId"] = json!("one");
    for queue in [
        json!({"isRunning":false,"hasAbnormal":false,"channelId":"one"}),
        json!({"isRunning":true,"hasAbnormal":false}),
        json!({"isRunning":false,"hasAbnormal":true}),
        json!({"isRunning":false}),
    ] {
        api.status.borrow_mut()["channels"][1]["queue"] = queue;
        assert!(call(apply.clone()).is_err());
    }
    assert!(api.writes.borrow().is_empty());
    require_settled(dir.path())?;
    api.status.borrow_mut()["channels"][1]["queue"] = idle;
    assert_eq!(call(preview())?["change"], "download");
    Ok(())
}

#[test]
fn drift_ambiguity_and_busy_queue_do_not_overwrite_existing_task() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    repair::configure_access_mode_in(root, "full")?;
    let api = Fake::new();
    let call = |args: Value| execute(&api, root, 23100, &args);
    let mut old = task();
    old["enabled"] = json!(true);
    old["presetId"] = json!("demo:other");
    *api.inventory.borrow_mut() = json!({"revision":1,"entries":[entry()],"tasks":[old]});
    let plan = call(preview())?;
    assert_eq!(plan["change"], "task_update");
    assert!(!plan.to_string().contains("PRIVATE"));
    let apply = approve(preview(), &plan);
    api.inventory.borrow_mut()["revision"] = json!(2);
    assert!(call(apply.clone()).is_err());
    api.inventory.borrow_mut()["revision"] = json!(1);
    api.status.borrow_mut()["queue"]["isRunning"] = json!(true);
    assert!(call(apply.clone()).is_err());
    api.status.borrow_mut()["queue"]["isRunning"] = json!(false);
    fs::write(root.join("STOP"), [])?;
    assert!(call(apply.clone()).is_err());
    fs::remove_file(root.join("STOP"))?;
    assert!(api.writes.borrow().is_empty());
    assert_eq!(call(apply)?["verified"], true);
    assert_eq!(api.writes.borrow()[0]["enabled"], true);
    assert_eq!(call(preview())?["change"], "none");
    let mut second = task();
    second["taskId"] = json!("T2");
    api.inventory.borrow_mut()["tasks"] = json!([task(), second]);
    assert!(call(preview()).is_err());
    let mut exact = preview();
    exact["task_id"] = json!("T1");
    assert_eq!(call(exact)?["change"], "none");
    Ok(())
}

#[test]
fn missing_inventory_unverified_hint_and_untrusted_fields_fail_closed() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let api = Fake::new();
    let call = |args: Value| execute(&api, dir.path(), 23100, &args);
    for key in ["args", "path", "channel_id", "url", "command"] {
        let mut req = preview();
        req["recipe"][key] = json!("ignored?");
        assert!(call(req).is_err());
    }
    api.inventory.borrow_mut()["tasks"] = json!([{"channelId":"one","taskId":"T1","projectHint":{"project_id":"demo","verified":false}}]);
    assert!(call(preview()).is_err());
    *api.inventory.borrow_mut() = json!({"tasks":[]});
    assert!(call(preview()).is_err());
    assert!(api.writes.borrow().is_empty());
    Ok(())
}

#[test]
fn managed_refresh_lost_reply_is_not_replayed() -> Result<()> {
    let dir = tempfile::tempdir()?;
    repair::configure_access_mode_in(dir.path(), "full")?;
    let mut api = Fake::new();
    api.lose_reply = true;
    let call = |args: Value| execute(&api, dir.path(), 23100, &args);
    api.inventory.borrow_mut()["entries"] = json!([entry()]);
    let mut req = preview();
    req["update_from"] = json!("v1");
    let plan = call(req.clone())?;
    assert_eq!(plan["change"], "update");
    let apply = approve(req, &plan);
    assert!(call(apply.clone()).is_err());
    assert!(call(apply).is_err());
    let unknown = contract::guide(call(json!({"action":"status"}))?);
    assert_eq!(unknown["state"], "unconfirmed");
    assert_eq!(unknown["next"], "review_in_yomori");
    assert!(unknown["hint"].as_str().unwrap().contains("不重发"));
    assert_eq!(api.writes.borrow().len(), 1);
    Ok(())
}

#[test]
fn channel_scope_and_manual_setup_are_not_inferred() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let api = Fake::new();
    let call = |args: Value| execute(&api, dir.path(), 23100, &args);
    let mut other = task();
    other["channelId"] = json!("two");
    *api.inventory.borrow_mut() = json!({"entries":[entry()],"tasks":[other]});
    assert_eq!(call(preview())?["change"], "task_create");
    let mut cross = preview();
    cross["task_id"] = json!("T1");
    assert!(call(cross).is_err());
    api.inventory.borrow_mut()["entries"][0]["entry"]["needsManualSetup"] = json!(true);
    assert!(call(preview()).is_err());
    api.status.borrow_mut()["channels"] = json!([]);
    let guide = call(json!({"action":"discover"}))?;
    assert_eq!(guide["next"], "create_channel_in_yomori");
    assert!(api.writes.borrow().is_empty());
    Ok(())
}
