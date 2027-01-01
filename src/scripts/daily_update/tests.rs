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
                if let Some(reply) = self.status.borrow().get("inspect_reply") {
                    return Ok(reply.clone());
                }
                let done = self.status.borrow()["download_done"] == true;
                Ok(
                    json!({"status":if done {"installed"} else {"running"},"downloadPercent":if done {100} else {42},"details":"PRIVATE"}),
                )
            }
            action => {
                self.writes.borrow_mut().push(args.clone());
                if self.lose_reply {
                    anyhow::bail!("PRIVATE");
                }
                match action {
                    "download" | "update" => Ok(
                        json!({"operationId":"OP","status":self.status.borrow()["initial_status"]}),
                    ),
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
    access::configure_access_mode_in(root, "full")?;
    let pending = call(apply.clone())?;
    assert_eq!(pending["operation_id"], "OP");
    assert_ne!(pending["digest"], plan["digest"]);
    assert!(require_settled(root).is_err());
    assert!(patrol::guard_raw(root, &api, &json!({})).is_err());
    assert!(call(apply).is_err());
    let waiting = call(json!({"action":"status"}))?;
    assert_eq!(waiting["state"], "running");
    assert_eq!(waiting["download_percent"], 42);
    assert_eq!(waiting["operation_status"], "running");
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
    assert_eq!(finished["state"], "completed");
    assert_eq!(finished["download_percent"], 100);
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
    access::configure_access_mode_in(dir.path(), "full")?;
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
    access::configure_access_mode_in(root, "full")?;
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
    access::configure_access_mode_in(dir.path(), "full")?;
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
    assert!(unknown["hint"].as_str().unwrap().contains("保留记录"));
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

#[test]
fn display_metadata_does_not_replace_ids_or_expose_args() -> Result<()> {
    let mut item = entry();
    item["entry"]["presets"][0] =
        json!({"presetId":"demo:daily","label":"执行每日任务","primary":true,"args":"PRIVATE"});
    let catalog = json!({"projects":[{"projectId":"demo","name":"示例助手","game":"示例","presets":[{"presetId":"demo:daily","label":"目录说明"}]}]});
    let data = plan::discover(
        &json!({"channels":[]}),
        &json!({"entries":[item],"tasks":[]}),
        Some(&catalog),
    )?;
    assert_eq!(data["projects"][0]["name"], "示例助手");
    assert_eq!(data["projects"][0]["presets"][0], "demo:daily");
    assert_eq!(
        data["projects"][0]["preset_details"][0]["label"],
        "目录说明"
    );
    assert_eq!(data["installed"][0]["preset_details"][0]["primary"], true);
    assert!(!data.to_string().contains("PRIVATE"));
    Ok(())
}

#[test]
fn controller_progress_never_implies_an_outcome() {
    for status in ["running", "installing", "cancelling"] {
        assert_eq!(
            operation_state(&json!({"status":status,"downloadPercent":100})),
            "running"
        );
    }
    for status in [
        "download_failed",
        "hash_mismatch",
        "cancelled",
        "manual_required",
        "rollback_failed",
    ] {
        assert_eq!(operation_state(&json!({"status":status})), "failed");
    }
    assert_eq!(operation_state(&json!({"state":"updated"})), "completed");
    assert_eq!(operation_state(&json!({"status":"PRIVATE"})), "unconfirmed");
}

#[test]
fn early_failure_keeps_the_receipt_and_never_retries() -> Result<()> {
    let dir = tempfile::tempdir()?;
    access::configure_access_mode_in(dir.path(), "full")?;
    let api = Fake::new();
    api.status.borrow_mut()["initial_status"] = json!("download_failed");
    api.status.borrow_mut()["inspect_reply"] =
        json!({"status":"download_failed","downloadPercent":114,"next":"PRIVATE"});
    let call = |args: Value| execute(&api, dir.path(), 23100, &args);
    let request = approve(preview(), &call(preview())?);
    let sent = call(request.clone())?;
    assert_eq!(sent["operation_id"], "OP");
    let status = call(json!({"action":"status"}))?;
    assert_eq!(status["operation_status"], "download_failed");
    assert!(status["download_percent"].is_null() && !status.to_string().contains("PRIVATE"));
    assert!(call(request).is_err());
    assert_eq!(api.writes.borrow().len(), 1);
    Ok(())
}

#[test]
fn picker_requires_exact_task_binding_not_just_a_game_name() -> Result<()> {
    let project =
        json!({"projectId":"demo","game":"Example","presets":[{"presetId":"demo:daily"}]});
    let catalog = json!({"projects":[project]});
    let mut inventory = json!({"entries":[entry()],"tasks":[task()]});
    let support = plan::catalog_games(&catalog, Some(&inventory))?;
    assert_eq!(support[0].name, "Example");
    assert!(support[0].preset);
    assert_eq!(support[0].enabled, Some(false));
    assert!(support[0].inventory_available);
    assert!(!plan::catalog_games(&catalog, None)?[0].inventory_available);
    assert!(!plan::catalog_games(&catalog, Some(&json!({"tasks":[]})))?[0].inventory_available);
    inventory["tasks"][0]["enabled"] = json!(true);
    assert_eq!(
        plan::catalog_games(&catalog, Some(&inventory))?[0].enabled,
        Some(true)
    );
    inventory["tasks"][0]["entryId"] = json!("other");
    assert_eq!(
        plan::catalog_games(&catalog, Some(&inventory))?[0].enabled,
        None
    );
    let duplicate = json!({"projects":[project,project]});
    assert!(!plan::catalog_games(&duplicate, None)?[0].preset);
    assert!(plan::catalog_games(&json!({"hasMore":true,"projects":[]}), None).is_err());
    Ok(())
}

#[test]
fn historical_input_does_not_block_preview_or_an_independent_binding() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    access::configure_access_mode_in(root, "full")?;
    let api = Fake::new();
    api.status.borrow_mut()["channels"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id":"two"}));
    let other = dispatch::input_pending_path(root, Some("two"));
    fs::create_dir_all(other.parent().unwrap())?;
    fs::write(&other, b"history")?;
    let call = |args: Value| execute(&api, root, 23100, &args);
    let shared = call(preview())?;
    assert!(call(approve(preview(), &shared)).is_err());
    api.inventory.borrow_mut()["entries"] = json!([entry()]);
    let own = dispatch::input_pending_path(root, Some("one"));
    fs::write(&own, [])?;
    let scoped = call(preview())?;
    assert_eq!(scoped["change"], "task_create");
    let req = approve(preview(), &scoped);
    assert!(call(req.clone()).is_err());
    fs::remove_file(own)?;
    let busy = dispatch::dispatch_lock_for(root, Some("two"))?;
    assert!(call(req.clone()).is_err());
    drop(busy);
    assert!(api.writes.borrow().is_empty());
    assert_eq!(call(req)?["verified"], true);
    assert_eq!(fs::read(other)?, b"history");
    Ok(())
}
