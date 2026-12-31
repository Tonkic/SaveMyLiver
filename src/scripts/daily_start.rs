//! Desktop-only handoff of a reviewed subset of one channel's legacy tasks.
//! No name/ordinal resolution, automatic connection, scheduling or queue edits.
use super::*;
use std::collections::BTreeSet;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Item {
    pub channel: String,
    pub channel_name: String,
    pub game: String,
    pub name: String,
    pub label: String,
    pub id: String,
    pub blocked: Option<&'static str>,
    // Only a digest crosses into the UI; no script arguments or local paths.
    task_digest: String,
    pin: String,
}

#[cfg(all(test, windows))]
impl Item {
    pub(crate) fn example(id: &str, game: &str) -> Self {
        Self {
            channel: "ch1".into(),
            channel_name: "分身 1".into(),
            game: game.into(),
            name: "每日任务".into(),
            label: "完成日常后退出".into(),
            id: id.into(),
            blocked: None,
            pin: "fixture".into(),
            task_digest: "fixture".into(),
        }
    }
}

fn guards(root: &Path) -> Result<()> {
    ensure!(!root.join("STOP").try_exists()?, "已暂停");
    claims::require_settled(root)?;
    daily_update::require_settled(root).context("请先核对上次配置")?;
    dispatch::require_daily_settled(root).context("请先核对未完成的每日任务")?;
    ensure!(
        !dispatch::input_pending_path(root, None).try_exists()?,
        "全局输入待核对"
    );
    Ok(())
}

fn lane_block(root: &Path, ch: &str) -> Result<Option<&'static str>> {
    Ok(
        if dispatch::input_pending_path(root, Some(ch)).try_exists()? {
            Some("此分身上次操作待核对")
        } else if dispatch::patrol_path(root, ch).try_exists()? {
            Some("此分身有巡检或交接")
        } else {
            None
        },
    )
}

fn mark_local(root: &Path, items: &mut [Item]) -> Result<()> {
    for item in items.iter_mut().filter(|i| i.blocked.is_none()) {
        item.blocked = lane_block(root, &item.channel)?;
    }
    Ok(())
}

#[cfg(windows)]
fn local() -> Result<Local> {
    let api = Local::new()?;
    let protocol = api.protocol().context("请检查 Yomori 连接")?;
    ensure!(protocol.tasks && protocol.scripts, "请更新 Yomori 后再检查");
    Ok(api)
}

#[cfg(windows)]
pub(crate) fn check() -> Result<Vec<Item>> {
    let root = packs::home()?;
    guards(&root)?;
    let api = local()?;
    let mut items = inspect(&api, api.port).context("无法核对任务，请检查 Yomori")?;
    mark_local(&root, &mut items)?;
    Ok(items)
}

fn inspect(api: &impl Backend, port: u16) -> Result<Vec<Item>> {
    let catalog = daily_update::scripts(api, json!({"action":"catalog"}))?;
    let inventory = daily_update::scripts(api, json!({"action":"installed"}))?;
    let list = api.call("yomori_tasks", json!({"action":"list"}))?;
    let status = api.call("yomori_status", json!({"log_lines":0}))?;
    let channels = status["channels"].as_array().context("missing channels")?;
    let rows = assist::inventory(&list)?;
    let cards = skills::cards_with_limit(
        &list,
        Some(&inventory),
        Some(&catalog),
        &json!({}),
        None,
        rows.len(),
    )?;
    let tasks = cards["tasks"].as_array().context("missing tasks")?;
    ensure!(
        cards["task_count"] == tasks.len()
            && cards["bindings_available"] == true
            && cards["catalog_available"] == true,
        "incomplete inventory"
    );
    let mut unique = BTreeSet::new();
    for row in rows {
        ensure!(
            unique.insert(queue::id(&row["taskId"])?.to_ascii_lowercase()),
            "ambiguous task ID"
        );
    }
    let mut items = Vec::new();
    for card in tasks {
        let ch = queue::id(&card["channel_id"])?;
        let id = queue::id(&card["task_id"])?;
        let mut matches = channels
            .iter()
            .filter(|c| c["id"].as_str().is_some_and(|s| s.eq_ignore_ascii_case(ch)));
        let channel = matches.next().context("unknown channel")?;
        ensure!(
            matches.next().is_none() && channel["id"] == ch,
            "ambiguous channel"
        );
        let game = card["game"].as_str().unwrap_or_default().trim();
        let blocked = if card["source"] != "installed_preset"
            || game.is_empty()
            || !queue::digest(&card["task_digest"])
            || id.parse::<i32>().is_ok()
        {
            Some("绑定待核对")
        } else if card["enabled"] != true {
            Some("任务未启用")
        } else if card["needs_manual_setup"] != false {
            Some("脚本待设置")
        } else if frames::check_gpu_channel(&status, ch).is_err() {
            Some("分身未就绪")
        } else if status["controlAllowed"] != true {
            Some("未允许本机控制")
        } else if list["isRunning"] != false
            || require_idle(&status, Some(ch)).is_err()
            || !channel["inputLocked"].is_boolean()
            || rows
                .iter()
                .filter(|r| r["channelId"] == ch)
                .any(|r| r["badge"] != "空闲" || r.get("isRunning").is_some_and(|v| v != false))
        {
            Some("队列空闲待核对")
        } else {
            None
        };
        let entry = inventory["entries"].as_array().and_then(|entries| {
            entries
                .iter()
                .find(|e| e["projectId"] == card["project_id"])
        });
        let binding = inventory["tasks"]
            .as_array()
            .and_then(|tasks| tasks.iter().find(|t| t["taskId"] == id));
        let field = |v: &Value| v.as_str().unwrap_or_default().trim().to_owned();
        items.push(Item {
            channel: ch.into(),
            channel_name: field(&channel["name"]),
            game: game.into(),
            id: id.into(),
            name: field(&card["name"]),
            label: field(&card["label"]),
            blocked,
            task_digest: field(&card["task_digest"]),
            pin: crate::plugins::hash(&serde_json::to_vec(&(port, card, entry, binding))?),
        });
    }
    Ok(items)
}

#[cfg(windows)]
pub(crate) fn launch_confirmed(tasks: &[Item]) -> Result<Value> {
    let api = local()?;
    submit(&api, &packs::home()?, api.port, tasks)
}

fn submit(api: &impl Backend, root: &Path, port: u16, review: &[Item]) -> Result<Value> {
    ensure!(
        (1..=MAX_TASKS_PER_RUN).contains(&review.len()),
        "请核对任务数量"
    );
    let ch = &review[0].channel;
    let mut ids = BTreeSet::new();
    ensure!(
        review
            .iter()
            .all(|t| t.channel == *ch && t.blocked.is_none() && ids.insert(t.id.as_str())),
        "请核对同一分身的任务"
    );
    let _queue_lock =
        dispatch::dispatch_guard_for(root, None).context("正在核对其他任务，请稍后重试")?;
    let (_lock, marker) =
        dispatch::dispatch_guard_for(root, Some(ch)).context("请先核对未决操作或运行中的任务")?;
    guards(root)?;
    ensure!(
        lane_block(root, ch)?.is_none(),
        "请核对当前分身的操作或巡检"
    );
    ensure!(repair::is_full_access_in(root)?, "启动需要完全访问");
    let latest = inspect(api, port).context("未能复核任务，未启动")?;
    let selected: Vec<_> = latest
        .iter()
        .filter(|t| ids.contains(t.id.as_str()))
        .cloned()
        .collect();
    ensure!(selected == review, "任务、分身或顺序已变化，请重新检查");
    window::channel_ready(
        api,
        ch,
        Access::Input {
            allow_parallel: false,
        },
    )
    .context("分身未就绪或队列忙")?;
    let last_list = api
        .call("yomori_tasks", json!({"action":"list"}))
        .context("无法复核任务，未启动")?;
    let last_rows = assist::inventory(&last_list)?;
    let mut seen = BTreeSet::new();
    for row in last_rows {
        ensure!(
            seen.insert(queue::id(&row["taskId"])?.to_ascii_lowercase()),
            "任务编号冲突"
        );
    }
    let mut selected = last_rows
        .iter()
        .filter(|r| r["taskId"].as_str().is_some_and(|id| ids.contains(id)));
    ensure!(
        last_list["isRunning"] == false
            && review
                .iter()
                .all(
                    |item| selected.next().is_some_and(|row| row["taskId"] == item.id
                        && row["channelId"] == *ch
                        && row["enabled"] == true
                        && row["badge"] == "空闲"
                        && assist::fingerprint(row) == item.task_digest)
                ),
        "任务已变化，未启动"
    );
    let status = api
        .call("yomori_status", json!({"log_lines":0}))
        .context("无法复核队列，未启动")?;
    frames::check_gpu_channel(&status, ch).context("分身状态已变化")?;
    ensure!(
        status["channels"]
            .as_array()
            .is_some_and(|channels| channels
                .iter()
                .filter(|c| c["id"]
                    .as_str()
                    .is_some_and(|id| id.eq_ignore_ascii_case(ch)))
                .count()
                == 1),
        "分身编号冲突"
    );
    require_idle(&status, Some(ch)).context("队列状态已变化")?;
    ensure!(repair::is_full_access_in(root)?, "访问权限已变化");
    guards(root)?;
    ensure!(
        lane_block(root, ch)?.is_none(),
        "当前分身状态已变化，请重新检查"
    );
    let tasks = review.iter().map(|t| &t.id).collect::<Vec<_>>();
    let ids: Vec<_> = tasks.iter().map(|id| id.as_str()).collect();
    let guard = claims::preflight(root, ch, &ids, None)?;
    ensure!(
        guard["guard_ok"] == true,
        "内存不足或无法采样，请核对上一个游戏已退出后重试"
    );
    let logs = diagnosis::baseline(root, ch, &ids);
    let req = json!({"action":"start","channel":ch,"tasks":tasks});
    // This local operation ID is not a controller request ID. Publish a complete
    // record before submission, never replacing an existing receipt.
    dispatch::record_pending(
        &marker,
        json!({"format":2,"kind":"daily_start","channel_id":ch,"task_ids":tasks}),
    )?;
    let reply = patrol::submit_start(api, req).context("启动回执待核对，勿重复启动")?;
    ensure!(reply["started"] == true, "启动回执不明，请核对原分身");
    std::fs::remove_file(marker).context("已提交，请核对未决标记")?;
    diagnosis::save(root, ch, &reply, logs);
    Ok(
        json!({"channel_id":ch,"submitted":review.len(),"batch_id":reply["batchId"],"rewards_verified":false}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    struct Fake {
        list: RefCell<Value>,
        status: RefCell<Value>,
        writes: RefCell<Vec<Value>>,
        lost: bool,
    }
    impl Fake {
        fn new() -> Self {
            let rows:Vec<_>=["A","B","C"].into_iter().map(|id|json!({"taskId":id,"name":"daily","kind":"script","badge":"空闲","channelId":"one","enabled":id!="C","entryId":"e","projectId":"demo","presetId":"demo:daily","args":"private"})).collect();
            Self {
                list: RefCell::new(json!({"isRunning":false,"tasks":rows})),
                status: RefCell::new(
                    json!({"controlAllowed":true,"queue":{"isRunning":false,"hasAbnormal":false},"channels":[{"id":"one","state":"Connected","agentOnline":true,"mcpReady":true,"clientMode":"direct_gpu","inputLocked":true}]}),
                ),
                writes: RefCell::default(),
                lost: false,
            }
        }
    }
    impl Backend for Fake {
        fn call(&self, name: &str, args: Value) -> Result<Value> {
            match (name, args["action"].as_str()) {
                ("yomori_status", _) => Ok(self.status.borrow().clone()),
                ("yomori_tasks", Some("list")) => Ok(self.list.borrow().clone()),
                ("yomori_scripts", Some("catalog")) => {
                    Ok(json!({"projects":[{"projectId":"demo","game":"Demo"}]}))
                }
                ("yomori_scripts", Some("installed")) => Ok(
                    json!({"entries":[{"projectId":"demo","entry":{"entryId":"e","needsManualSetup":false,"presets":[{"presetId":"demo:daily","label":"完整日常"}]}}],"tasks":self.list.borrow()["tasks"]}),
                ),
                ("yomori_tasks", Some("start")) => {
                    self.writes.borrow_mut().push(args);
                    ensure!(!self.lost, "lost");
                    Ok(json!({"started":true}))
                }
                _ => bail!("unexpected call"),
            }
        }
    }
    #[test]
    fn review_is_read_only_and_launch_pins_the_exact_subset() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let api = Fake::new();
        let items = inspect(&api, 23100)?;
        assert_eq!(items[2].blocked, Some("任务未启用"));
        assert!(!format!("{items:?}").contains("private"));
        let launch = |items: &[Item]| submit(&api, root, 23100, items);
        assert!(launch(&items[..2]).is_err());
        repair::configure_access_mode_in(root, "full")?;
        assert!(launch(&items).is_err() && launch(&[]).is_err());
        assert!(submit(&api, root, 23101, &items[..2]).is_err());
        let rows = api.list.borrow().clone();
        for (key, value) in [
            ("enabled", json!(false)),
            ("args", json!("changed")),
            ("taskId", json!("other")),
            ("badge", json!("运行中")),
        ] {
            api.list.borrow_mut()["tasks"][0][key] = value;
            assert!(launch(&items[..2]).is_err());
            *api.list.borrow_mut() = rows.clone();
        }
        api.status.borrow_mut()["queue"]["isRunning"] = json!(true);
        assert!(launch(&items[..2]).is_err());
        api.status.borrow_mut()["queue"]["isRunning"] = json!(false);
        for file in ["STOP", dispatch::UPDATE_PENDING] {
            let file = root.join(file);
            std::fs::write(&file, [])?;
            assert!(launch(&items[..2]).is_err());
            std::fs::remove_file(file)?;
        }
        assert!(api.writes.borrow().is_empty());
        launch(&items[..2])?;
        assert_eq!(
            *api.writes.borrow(),
            [json!({"action":"start","channel":"one","tasks":["A","B"]})]
        );
        assert!(!dispatch::has_any_input_pending(root)?);
        Ok(())
    }
    #[test]
    fn incomplete_inventory_and_ambiguous_ids_never_become_ready() -> Result<()> {
        let api = Fake::new();
        api.list.borrow_mut()["hasMore"] = json!(true);
        assert!(inspect(&api, 23100).is_err());
        api.list.borrow_mut()["hasMore"] = json!(false);
        api.list.borrow_mut()["tasks"][0]["taskId"] = json!("b");
        assert!(inspect(&api, 23100).is_err());
        api.list.borrow_mut()["tasks"][0]["taskId"] = json!("1");
        assert_eq!(inspect(&api, 23100)?[0].blocked, Some("绑定待核对"));
        api.status.borrow_mut()["channels"][0]["mcpReady"] = json!(false);
        assert_eq!(inspect(&api, 23100)?[1].blocked, Some("分身未就绪"));
        assert!(api.writes.borrow().is_empty());
        Ok(())
    }
    #[test]
    fn history_only_blocks_the_affected_lane_not_the_whole_picker() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        repair::configure_access_mode_in(root, "full")?;
        let api = Fake::new();
        let mut items = inspect(&api, 23100)?;
        items[1].channel = "two".into();
        let other = dispatch::input_pending_path(root, Some("two"));
        std::fs::create_dir_all(other.parent().unwrap())?;
        std::fs::write(&other, [])?;
        mark_local(root, &mut items)?;
        assert!(items[0].blocked.is_none());
        assert!(items[1].blocked.is_some());
        for global in [
            "runs/rust-daily/input.pending",
            "runs/rust-daily/pending.json",
            "runs/daily/pending-scope.json",
            dispatch::UPDATE_PENDING,
        ] {
            let path = root.join(global);
            std::fs::create_dir_all(path.parent().unwrap())?;
            std::fs::write(&path, b"history")?;
            assert!(submit(&api, root, 23100, &items[..1]).is_err());
            assert_eq!(std::fs::read(&path)?, b"history");
            std::fs::remove_file(path)?;
        }
        assert!(api.writes.borrow().is_empty());
        submit(&api, root, 23100, &items[..1])?;
        assert_eq!(api.writes.borrow().len(), 1);
        assert_eq!(std::fs::metadata(other)?.len(), 0);
        std::fs::write(dispatch::input_pending_path(root, Some("one")), [])?;
        assert!(submit(&api, root, 23100, &items[..1]).is_err());
        assert_eq!(api.writes.borrow().len(), 1);
        Ok(())
    }
    #[test]
    fn lost_receipt_blocks_another_launch() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        repair::configure_access_mode_in(root, "full")?;
        let api = Fake {
            lost: true,
            ..Fake::new()
        };
        let items = inspect(&api, 23100)?;
        for _ in 0..2 {
            assert!(submit(&api, root, 23100, &items[..1]).is_err());
        }
        assert_eq!(api.writes.borrow().len(), 1);
        assert!(dispatch::has_any_input_pending(root)?);
        let record = std::fs::read(dispatch::input_pending_path(root, Some("one")))?;
        let saved: Value = serde_json::from_slice(&record)?;
        assert_eq!(saved["kind"], "daily_start");
        assert_eq!(saved["channel_id"], "one");
        assert_eq!(saved["task_ids"], json!(["A"]));
        assert!(saved["created_at"].as_u64().is_some());
        assert!(!saved.to_string().contains("private"));
        Ok(())
    }
}
