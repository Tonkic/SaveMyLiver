//! One foreground operation at a time. Re-read after writes, never repeat a submission.
use super::*;
use crate::queue;
use anyhow::{Context, ensure};

fn update(args: Value) -> Result<Value> {
    service::dispatch("daily_update", args)
}

fn patrol(args: Value) -> Result<Value> {
    service::dispatch("script_patrol", args)
}

fn inspect(channel: &str) -> Result<Value> {
    let status = update(json!({"action":"status"}))?;
    if status["pending"] == true {
        return Ok(status);
    }
    let status = patrol(json!({"action":"status","channel_id":channel}))?;
    ensure!(status["stop"] == false, "已暂停，请先核对停止原因");
    if !rows(&status["runs"]).is_empty() {
        return Ok(status);
    }
    let catalog = update(json!({"action":"discover"}))?;
    ensure!(
        catalog["next"] != "status"
            && rows(&catalog["channels"])
                .iter()
                .any(|c| c["channel_id"] == channel && c["connected"] == true),
        "连接或操作状态已变化，请重新检查"
    );
    Ok(catalog)
}

fn detail<'a>(row: &'a Value, preset: &Value) -> Option<&'a Value> {
    let mut items = rows(&row["preset_details"])
        .iter()
        .filter(|d| d["preset_id"] == *preset);
    items.next().filter(|_| items.next().is_none())
}

fn description(choice: &Value) -> &str {
    choice["label"]
        .as_str()
        .filter(|s| !s.is_empty())
        .unwrap_or("此方案没有说明，请先在 Yomori 核对用途")
}

fn source_name(choice: &Value) -> &str {
    choice["name"]
        .as_str()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| text(&choice["request"]["recipe"]["project_id"]))
}

fn badge(choice: &Value) -> &'static str {
    if choice["request"]["task_id"].is_string() {
        "已有任务"
    } else if choice["primary"] == true {
        "脚本默认"
    } else if choice["installed"] == true {
        "已安装"
    } else {
        "需下载"
    }
}
fn candidates(catalog: &Value, game: &str, channel: &str, titles: &titles::Titles) -> Vec<Value> {
    let mut choices = Vec::new();
    let query = titles::key(titles.canonical(game));
    for project in rows(&catalog["projects"]) {
        let id = &project["project_id"];
        let matches = project["game"]
            .as_str()
            .is_some_and(|s| titles::key(titles.canonical(s)) == query)
            || id
                .as_str()
                .is_some_and(|s| s.eq_ignore_ascii_case(game.trim()));
        if !matches
            || query.is_empty()
            || queue::id(id).is_err()
            || rows(&catalog["projects"])
                .iter()
                .filter(|p| p["project_id"] == *id)
                .count()
                != 1
        {
            continue;
        }
        let installed = rows(&catalog["installed"])
            .iter()
            .find(|e| e["project_id"] == *id);
        let source = installed.unwrap_or(project);
        for preset in rows(&source["presets"]) {
            if !preset.is_string() {
                continue;
            }
            let recipe = json!({"format":1,"project_id":id,"preset_id":preset});
            let metadata = detail(source, preset);
            let label = metadata
                .and_then(|d| d["label"].as_str())
                .filter(|s| !s.is_empty())
                .or_else(|| detail(project, preset).and_then(|d| d["label"].as_str()));
            let primary = metadata.is_some_and(|d| d["primary"] == true);
            let tasks: Vec<_> = rows(&catalog["tasks"])
                .iter()
                .filter(|t| t["channel_id"] == channel && t["recipe"] == recipe)
                .collect();
            let mut add = |task: Option<&Value>| {
                let mut request = json!({"action":"preview","channel_id":channel,"recipe":recipe});
                if let Some(t) = task {
                    request["task_id"] = t["task_id"].clone();
                }
                choices.push(
                    json!({"request":request,"game":project["game"],"name":project["name"],"label":label,"primary":primary,"installed":installed.is_some(),
                    "manual":installed.is_some() && source["needs_manual_setup"] != false}),
                );
            };
            if tasks.is_empty() {
                add(None);
            } else {
                for t in tasks {
                    add(Some(t));
                }
            }
        }
    }
    choices.sort_by_key(|c| {
        (
            c["request"]["task_id"].is_null(),
            c["primary"] != true,
            c["installed"] != true,
        )
    });
    choices
}

fn preview(request: Value) -> Result<Value> {
    let mut view = update(request)?;
    if view["change"] == "none" {
        let skills = service::dispatch(
            "script_tasks",
            json!({"skills":true,"game_name":view["recipe"]["project_id"],"channel_id":view["channel_id"]}),
        )?;
        let mut tasks = rows(&skills["tasks"])
            .iter()
            .filter(|t| t["task_id"] == view["task_id"] && t["channel_id"] == view["channel_id"]);
        let task = tasks
            .next()
            .context("未找到对应任务，请在 Yomori 核对绑定")?;
        ensure!(
            tasks.next().is_none()
                && task["source"] == "installed_preset"
                && task["project_id"] == view["recipe"]["project_id"]
                && task["preset_id"] == view["recipe"]["preset_id"]
                && task["enabled"] == view["enabled"]
                && queue::digest(&task["task_digest"]),
            "预设与本机任务不一致，请重新检查"
        );
        view["task"] = task.clone();
    }
    Ok(view)
}

fn current_run(status: &Value, expected: &Value) -> Result<Value> {
    let [run] = rows(&status["runs"]) else {
        anyhow::bail!("没有唯一的运行记录，请核对原分身，不要重复运行")
    };
    ensure!(
        status["stop"] == false
            && queue::id(&run["run_id"]).is_ok()
            && run["channel_id"] == expected["channel_id"]
            && run["task"] == expected["task"]
            && run["run_id"] == expected["run_id"],
        "运行记录已变化，请核对原任务"
    );
    Ok(run.clone())
}

fn ended(run: &Value) -> bool {
    run["reason"] == "ended_unverified" && run["seen_running"] == true
}

fn start(request: Value, view: &Value) -> Result<Value> {
    let ch = queue::id(&view["channel_id"])?;
    let task = queue::id(&view["task_id"])?;
    ensure!(
        view["change"] == "none" && view["enabled"] == true && preview(request)? == *view,
        "任务已变化，请重新核对"
    );
    let check = patrol(json!({"action":"check","channel_id":ch,"task":task}))?;
    ensure!(
        check["unresolved"] == false
            && check["queue_check_ok"] == true
            && check["dispatched"] == false,
        "请先处理上次运行"
    );
    let reply = patrol(json!({"action":"start","channel_id":ch,"task":task,"confirm_input":true}))?;
    let receipt = &reply["start_reply"];
    ensure!(
        reply["input_handed_off"] == true
            && reply["reason"] == "started"
            && receipt["channel_id"] == ch
            && receipt["task"] == task
            && queue::id(&receipt["run_id"]).is_ok(),
        "派发结果不明，请检查原分身"
    );
    Ok(receipt.clone())
}

fn perform(action: Action, channel: &str, request: Value, view: Value) -> Result<Value> {
    match action {
        Action::Install => install::install(),
        Action::Discover => inspect(channel),
        Action::Preview => preview(request),
        Action::Apply => {
            let mut args = request.clone();
            args["action"] = json!("apply");
            args["digest"] = view["digest"].clone();
            args["confirm_update"] = json!(true);
            let result = update(args)?;
            if result["pending"] == true {
                return update(json!({"action":"status"}));
            }
            ensure!(result["verified"] == true, "请核对操作结果");
            preview(request)
        }
        Action::Resolve => {
            ensure!(
                view["channel_id"] == channel
                    && matches!(view["state"].as_str(), Some("completed" | "failed")),
                "请核对原下载"
            );
            let current = update(json!({"action":"status"}))?;
            ensure!(
                progress::same_operation(&view, &current) && current["state"] == view["state"],
                "原操作状态已变化，请刷新后核对"
            );
            update(
                json!({"action":"resolve","digest":view["digest"],"confirm_update":true,"confirm_resolved":true}),
            )?;
            if view["state"] == "completed"
                && request.is_object()
                && request["recipe"] == view["recipe"]
            {
                preview(request)
            } else {
                inspect(channel)
            }
        }
        Action::Start => start(request, &view),
        Action::Check | Action::Finish | Action::Close => {
            let run = current_run(
                &patrol(json!({"action":"status","channel_id":channel}))?,
                &view,
            )?;
            if action == Action::Check {
                return Ok(run);
            }
            if action == Action::Finish {
                ensure!(
                    request.is_object() && ended(&view) && ended(&run),
                    "请先核对运行结果"
                );
            } else {
                ensure!(
                    run["handoff"] == true
                        && run["reason"].is_string()
                        && run["reason"] == view["reason"],
                    "请重新核对原巡检"
                );
            }
            let answer = patrol(
                json!({"action":"resolve","channel_id":channel,"task":run["task"],"run_id":run["run_id"],"confirm_input":true,"confirm_released":true,"confirm_resolved":true}),
            )?;
            ensure!(answer["resolved"] == true, "未能核对释放状态");
            Ok(answer)
        }
    }
}

impl Desktop {
    pub(super) fn daily_job(&mut self, action: Action) {
        if self.job.is_some() {
            return;
        }
        self.home.checked = false;
        self.home.error.clear();
        let channel = self.home.channel.clone();
        let request = self.home.request.clone();
        let review = self.home.review.clone();
        self.start_kind(JobKind::Setup(action), false, move || {
            perform(action, &channel, request, review)
        });
        self.message = match action {
            Action::Install => "正在下载并校验 Yomori…",
            Action::Apply => "正在应用本次变更…",
            Action::Start => "正在核对并提交任务…",
            _ => "正在核对任务状态…",
        }
        .into();
    }
    pub(in crate::desktop) fn setup_reply(&mut self, action: Action, result: Result<Value>) {
        self.message.clear();
        self.home.checked = false;
        let v = match result {
            Ok(v) => v,
            Err(e) => {
                self.result = Some(format!("{e:#}"));
                self.message = "需要核对，请查看详情".into();
                self.home.error = match action {
                    Action::Install => "未完成安装，请检查下载或已有目录。",
                    Action::Apply | Action::Resolve | Action::Start => {
                        self.home.reset(Step::Environment);
                        "结果待核对。请检查原分身，再查找方案，不要重复提交。"
                    }
                    Action::Check | Action::Finish | Action::Close => {
                        self.home.review["reason"] = json!("unknown");
                        "未确认结果或输入释放，请核查原任务。"
                    }
                    Action::Preview => {
                        self.home.step = Step::Plans;
                        "无法确认方案，请检查手动设置、任务绑定和队列状态。"
                    }
                    Action::Discover => "无法读取任务，请检查主控版本、连接和权限。",
                }
                .into();
                return;
            }
        };
        match action {
            Action::Install => {
                self.message = "已安装 Yomori，请启动并开启本机 MCP 服务".into();
            }
            Action::Start | Action::Check => {
                self.home.review = v;
                self.home.step = Step::Run;
                if action == Action::Start && self.page == HOME {
                    self.page = 0;
                }
            }
            Action::Finish if v["resolved"] == true => self.home.step = Step::Schedule,
            Action::Close if v["resolved"] == true => self.home.reset(Step::Environment),
            _ if v["pending"] == true => {
                self.home.progress = progress::Transfer::default();
                self.home.review = v;
                self.home.step = Step::Pending;
            }
            _ if v["runs"].is_array() => {
                if let [run] = rows(&v["runs"])
                    && run["channel_id"] == self.home.channel
                    && queue::id(&run["task"]).is_ok()
                    && queue::id(&run["run_id"]).is_ok()
                {
                    // A previously started run may be unrelated to the selected game.
                    self.home.request = Value::Null;
                    self.home.review = run.clone();
                    self.home.step = Step::Run;
                } else {
                    self.home.reset(Step::Environment);
                    self.home.error = "无法确认巡检归属，请检查原分身。".into();
                }
            }
            _ if v["projects"].is_array() => {
                self.home.catalog = v;
                self.home.request = Value::Null;
                self.home.step = Step::Plans;
            }
            _ if v["channel_id"] == self.home.channel
                && queue::digest(&v["digest"])
                && v["recipe"] == self.home.request["recipe"] =>
            {
                self.home.review = v;
                self.home.step = Step::Review;
            }
            _ => {
                self.home.reset(Step::Environment);
                self.home.error = "状态已变化，请重新检查。".into();
            }
        }
    }
}

fn text(v: &Value) -> &str {
    v.as_str().unwrap_or("—")
}

impl Desktop {
    pub(super) fn daily_page(&mut self, ui: &mut Ui) {
        let step = self.home.step;
        match step {
            Step::Plans => self.plans(ui),
            Step::Review => self.review_daily(ui),
            Step::Pending => self.pending_page(ui),
            Step::Run => {
                let v = &self.home.review;
                ui.heading("核对首跑结果");
                caption(
                    ui,
                    format!("分身 {} · 任务 {}", self.home.channel, text(&v["task"])),
                );
                caption(ui, format!("运行编号 {}", text(&v["run_id"])));
                let old = self.home.request.is_null();
                if old {
                    ui.label("发现此分身的原巡检，可能与所选游戏无关。不会重新派发。");
                }
                let handoff = v["handoff"] == true
                    && v["reason"].is_string()
                    && !matches!(
                        v["reason"].as_str(),
                        Some(
                            "dispatch_pending"
                                | "dispatch_unconfirmed"
                                | "observer_stale"
                                | "unknown"
                        )
                    );
                if ended(v) && !old {
                    ui.label("已观察到队列结束。请查看分身，确认实际完成情况。");
                    ui.checkbox(
                        &mut self.home.checked,
                        "已确认日常成功、脚本退出且键鼠已释放",
                    );
                    if self.home.checked
                        && self.can_manage_daily(ui)
                        && primary_action(ui, "确认结果并结束巡检")
                    {
                        self.daily_job(Action::Finish);
                    }
                } else if let Some(reason) = v["reason"].as_str() {
                    ui.label(format!(
                        "需要人工核对：{reason}。请检查原分身和输入释放，不要重复启动。"
                    ));
                } else {
                    ui.label("已提交任务。等待巡检观察到运行和结束后，再核对游戏结果。");
                }
                if handoff {
                    ui.collapsing("仅关闭巡检，不标记成功", |ui| {
                        ui.label("仅在确认原任务已处理、脚本已退出、队列空闲且输入已释放后关闭。此操作不会停止任务。");
                        if self.can_manage_daily(ui) && link(ui, "确认已处理并释放，关闭巡检") { self.daily_job(Action::Close); }
                    });
                }

                if link(ui, "刷新首跑状态") {
                    self.daily_job(Action::Check);
                }
                if link(ui, "查看监控") {
                    self.page = 0;
                }
                if link(ui, "退出引导，保留巡检记录") {
                    self.home.reset(Step::Welcome);
                }
            }
            Step::Schedule => {
                ui.heading("以后每天都运行吗？");
                ui.label("在 Yomori 中打开日历，先检查有没有重复的计划，再为刚才的分身和任务选择每天执行的时间并保存。");
                caption(
                    ui,
                    format!(
                        "分身 {} · 任务 {}",
                        self.home.channel,
                        text(&self.home.review["task"])
                    ),
                );
                caption(ui, "护肝酱不会替你打开定时开关。");
                if primary_action(ui, "已在 Yomori 设置好") || link(ui, "暂时不用") {
                    self.home.next_game();
                }
            }
            _ => (),
        }
    }

    fn plans(&mut self, ui: &mut Ui) {
        ui.heading("希望脚本做什么？");
        let game = self.home.games.first().cloned().unwrap_or_default();
        let choices = candidates(
            &self.home.catalog,
            &game,
            &self.home.channel,
            &self.home.directory.titles,
        );
        if self.home.catalog["catalog_available"] != true {
            ui.label("没有读到脚本目录。请检查 Yomori 的网络和版本，再刷新。");
        } else if choices.is_empty() {
            ui.label("没有找到可用预设。检查游戏名，或在 Yomori 查看该游戏是否需要手动配置。");
            if link(ui, "重新选择游戏") {
                self.home.reset(Step::Games);
            }
        } else {
            caption(ui, "先看执行范围，再预览配置。现在不会运行游戏。");
            let shown = choices
                .iter()
                .take_while(|c| c["primary"] == true || c["request"]["task_id"].is_string())
                .count();
            let shown = if shown == 0 { choices.len() } else { shown };
            for choice in &choices[..shown] {
                self.plan_card(ui, choice, shown == 1);
            }
            if shown < choices.len() {
                controls::disclosure(
                    ui,
                    ("alternatives", self.home.channel.clone(), game),
                    &format!("其他方案（{}）", choices.len() - shown),
                    None,
                    |ui| {
                        for choice in &choices[shown..] {
                            self.plan_card(ui, choice, false);
                        }
                    },
                );
            }
        }
        if link(ui, "刷新方案") {
            self.daily_job(Action::Discover);
        }
        if link(ui, "跳过这款游戏") {
            self.home.next_game();
        }
    }

    fn plan_card(&mut self, ui: &mut Ui, choice: &Value, prominent: bool) {
        let req = &choice["request"];
        let recipe = &req["recipe"];
        controls::card(ui, |ui| {
            let pal = controls::palette(ui);
            ui.horizontal_wrapped(|ui| {
                controls::status_chip(ui, pal.active_tint, pal.link_blue, badge(choice));
                ui.strong(source_name(choice));
            });
            ui.label(RichText::new(description(choice)).size(16.).color(pal.ink));
            if let Some(task) = req["task_id"].as_str() {
                caption(ui, format!("任务 {task}"));
            }
            if choice["manual"] == true {
                ui.label("先在 Yomori 完成脚本设置，再刷新方案。");
            } else {
                let action = if req["task_id"].is_string() {
                    "核对已有任务"
                } else if choice["installed"] == true {
                    "预览任务配置"
                } else {
                    "查看下载内容"
                };
                let selected = if prominent {
                    primary_action(ui, action)
                } else {
                    link(ui, action)
                };
                if selected {
                    self.home.request = req.clone();
                    self.daily_job(Action::Preview);
                }
            }
            let id = text(&recipe["preset_id"]);
            if choice["label"].as_str().is_none_or(str::is_empty) {
                caption(ui, format!("预设编号：{id}"));
            }
        });
    }

    pub(super) fn can_manage_daily(&mut self, ui: &mut Ui) -> bool {
        if self.full_access {
            return true;
        }
        ui.label("修改任务和巡检需要完全访问。此权限也允许本机 Agent 免审批操作。你也可以在 Yomori 中手动配置。");
        if link(ui, "查看访问设置") {
            self.page = 2;
        }
        false
    }

    fn review_daily(&mut self, ui: &mut Ui) {
        let view = &self.home.review;
        let (title, button) = match text(&view["change"]) {
            "download" => ("下载缺少的脚本", "确认下载脚本"),
            "task_create" => ("新建停用的日常任务", "确认创建任务"),
            "task_update" => ("更换原任务的预设", "确认修改任务"),
            "none" => ("核对首次运行", "确认并立即运行一次"),
            _ => {
                ui.label("未知变更，请返回重新核对。");
                return;
            }
        };
        ui.heading(title);
        controls::card(ui, |ui| {
            if let Some(choice) = candidates(
                &self.home.catalog,
                self.home.games.first().map_or("", String::as_str),
                &self.home.channel,
                &self.home.directory.titles,
            )
            .iter()
            .find(|c| c["request"] == self.home.request)
            {
                ui.strong(source_name(choice));
                ui.label(description(choice));
            }
            caption(
                ui,
                format!(
                    "分身 {} · 预设 {}",
                    self.home.channel,
                    text(&view["recipe"]["preset_id"])
                ),
            );
            if let Some(id) = view["task_id"].as_str() {
                caption(
                    ui,
                    format!(
                        "任务 {id} · {}",
                        if view["enabled"] == true {
                            "已启用"
                        } else {
                            "未启用"
                        }
                    ),
                );
            }
            if let Some(name) = view["task"]["name"].as_str() {
                ui.label(name);
            }
            if view["change"] == "task_update" {
                ui.label(format!(
                    "原预设：{}。保留启用状态，后续执行会使用新预设。",
                    text(&view["before_preset"])
                ));
            }
        });
        let ready = view["change"] == "none";
        if ready && view["enabled"] != true {
            ui.label("任务已绑定，尚未启用。请先在分身登录，核对脚本设置和资源预算，在 Yomori 启用后重新检查。");
            if primary_action(ui, "重新检查任务") {
                self.daily_job(Action::Preview);
            }
        } else {
            let warning = if ready {
                "我已核对分身画面、登录、完整日常队列和资源消耗，允许发送真实输入"
            } else {
                "我已核对脚本来源及变更，确认不与日历计划重复。此步不启动游戏"
            };
            if self.can_manage_daily(ui) {
                ui.checkbox(&mut self.home.checked, warning);
                ui.add_enabled_ui(self.home.checked, |ui| {
                    if primary_action(ui, button) {
                        self.daily_job(if ready { Action::Start } else { Action::Apply });
                    }
                });
            }
        }
        if ready && link(ui, "稍后运行，结束本项配置") {
            self.home.next_game();
        }
        if link(ui, "重新选择方案") {
            self.daily_job(Action::Discover);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn primary_and_labels_are_display_hints_not_authorization() {
        let catalog = json!({"projects":[{"game":"示例","name":"示例助手","project_id":"demo","presets":["demo:a","demo:b"],"preset_details":[{"preset_id":"demo:a","label":"只做一项"}]}],
            "installed":[{"project_id":"demo","needs_manual_setup":false,"presets":["demo:a","demo:b"],"preset_details":[{"preset_id":"demo:b","label":"按设置运行整套任务","primary":true}]}]});
        let choices = candidates(&catalog, "示例", "a", &titles::Titles::default());
        assert_eq!(choices[0]["label"], "按设置运行整套任务");
        assert_eq!(choices[1]["label"], "只做一项");
        assert_eq!(
            choices[0]["request"],
            json!({"action":"preview","channel_id":"a","recipe":{"format":1,"project_id":"demo","preset_id":"demo:b"}})
        );
    }

    #[test]
    fn unresolved_run_is_not_a_new_start_or_a_success() {
        let mut app = Desktop::initial();
        app.home.channel = "a".into();
        app.home.request = json!({"recipe":{}});
        app.setup_reply(
            Action::Discover,
            Ok(json!({"runs":[{"channel_id":"a","task":"t","run_id":"run","reason":"stopped"}]})),
        );
        assert_eq!(app.home.step, Step::Run);
        assert!(app.home.request.is_null() && app.job.is_none());
        app.setup_reply(Action::Close, Ok(json!({"resolved":true})));
        assert_eq!(app.home.step, Step::Environment);
        app.setup_reply(Action::Start, Err(anyhow::anyhow!("unconfirmed")));
        assert_eq!(app.home.step, Step::Environment);
        assert!(!app.home.checked && app.job.is_none());
    }
    #[test]
    fn prefer_installed_and_only_reuse_exact_binding_on_selected_channel() {
        let catalog = json!({"projects":[{"game":"例子","project_id":"one","presets":["catalog"]}],
            "installed":[{"project_id":"one","presets":["local"],"needs_manual_setup":false}],
            "tasks":[{"channel_id":"b","task_id":"wrong","recipe":{"format":1,"project_id":"one","preset_id":"local"}},
            {"channel_id":"a","task_id":"ok","recipe":{"format":1,"project_id":"one","preset_id":"local"}}]});
        let titles = titles::Titles::default();
        let found = candidates(&catalog, "例子", "a", &titles);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0]["request"]["task_id"], "ok");
        assert!(candidates(&catalog, "other", "a", &titles).is_empty());
        assert!(candidates(&catalog, "例", "a", &titles).is_empty());
        assert!(candidates(&catalog, "例子", "c", &titles)[0]["request"]["task_id"].is_null());
    }
    #[test]
    fn idle_stop_or_changed_run_never_offers_schedule() {
        let run = json!({"channel_id":"c","run_id":"r","task":"t","seen_running":true,"reason":"ended_unverified"});
        let mut status = json!({"stop":false,"runs":[run]});
        assert!(ended(&current_run(&status, &run).unwrap()));
        status["runs"][0]["reason"] = json!("stopped");
        assert!(!ended(&current_run(&status, &run).unwrap()));
        status["runs"][0]["run_id"] = json!("other");
        assert!(current_run(&status, &run).is_err());
        assert!(current_run(&json!({"stop":false,"runs":[]}), &run).is_err());
    }
}
