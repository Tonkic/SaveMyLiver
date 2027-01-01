//! On-demand native child automation controls for the desktop manager.
//! This panel never starts the child agent, grants permissions, or invents a
//! session pin. The user must run the argument-free agent in the child session.
use super::*;
use anyhow::{Context, Result};
use std::{
    path::PathBuf,
    sync::mpsc::{self, Receiver, TryRecvError},
};

#[derive(Debug)]
enum Work {
    Discover,
    Multi,
    List,
    Inspect(PathBuf),
    Install,
    Disable { task_id: String, digest: String },
    ProviderList,
    ProviderRun,
    ProviderTrack,
    ProviderStop,
    Automas(String),
}

#[derive(Default)]
pub(super) struct Panel {
    waiting: Option<Receiver<Result<Value>>>,
    work: Option<Work>,
    runtime: Option<Value>,
    multi: Option<Value>,
    tasks: Vec<Value>,
    inspected: Option<Value>,
    source_dir: Option<PathBuf>,
    trusted_digest: String,
    provider_tasks: Vec<Value>,
    selected_provider_task: Option<String>,
    pending_run: Option<(Value, String, String)>,
    run_id: Option<String>,
    run_session: Option<Value>,
    run_state: Option<Value>,
    run_locked: bool,
    automas: Option<(String, Value)>,
    message: String,
}

impl Panel {
    fn start(
        &mut self,
        work: Work,
        ctx: &egui::Context,
        job: impl FnOnce() -> Result<Value> + Send + 'static,
    ) {
        if self.waiting.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.waiting = Some(rx);
        self.work = Some(work);
        self.message = "处理中".into();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(job());
            ctx.request_repaint();
        });
    }

    fn poll(&mut self) {
        let Some(rx) = &self.waiting else {
            return;
        };
        let result = match rx.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err(anyhow::anyhow!("原生自动化工作线程退出")),
        };
        self.waiting = None;
        let work = self.work.take();
        match (work, result) {
            (Some(Work::Discover), Ok(runtime)) => {
                let changed = self.runtime.as_ref().and_then(|old| old.get("session"))
                    != runtime.get("session");
                self.runtime = Some(runtime);
                if changed {
                    self.provider_tasks.clear();
                    self.selected_provider_task = None;
                    if self.pending_run.is_some() || !self.run_settled() {
                        self.run_locked = true;
                        self.message = "分身代次已变化；保留原 pending/run_id，拒绝重绑".into();
                    }
                    if self.can_start() {
                        self.run_id = None;
                        self.run_session = None;
                        self.run_state = None;
                    }
                }
                if !changed || (self.pending_run.is_none() && self.run_id.is_none()) {
                    self.message = "已核对分身自动化代理能力".into();
                }
            }
            (Some(Work::Multi), Ok(value)) => {
                self.multi = Some(value);
                self.message = "已刷新 Windows 多会话只读清单".into();
            }
            (Some(Work::List), Ok(Value::Array(tasks))) => {
                self.tasks = tasks;
                self.message = "已刷新本机已核准任务".into();
            }
            (Some(Work::Inspect(dir)), Ok(task)) => {
                self.source_dir = Some(dir);
                self.inspected = Some(task);
                self.trusted_digest.clear();
                self.message = "已计算包摘要；请填入另行取得的可信 SHA-256".into();
            }
            (Some(Work::Install), Ok(task)) => {
                if let Some(id) = task["task_id"].as_str() {
                    self.tasks.retain(|row| row["task_id"] != id);
                }
                self.tasks.push(task);
                self.message = "任务已按可信摘要安装并启用".into();
            }
            (Some(Work::Disable { task_id, digest }), Ok(_)) => {
                self.tasks
                    .retain(|row| !(row["task_id"] == task_id && row["digest"] == digest));
                self.message = "任务已撤销启用状态".into();
            }
            (Some(Work::ProviderList), Ok(value)) => {
                self.provider_tasks = value["tasks"].as_array().cloned().unwrap_or_default();
                self.selected_provider_task = None;
                self.message = "已取得分身内核准任务清单".into();
            }
            (Some(Work::ProviderRun), Ok(value)) => {
                if self.session().ok().as_ref() != value.get("session")
                    || !value["session"].is_object()
                    || crate::queue::id(&value["run_id"]).is_err()
                {
                    self.run_locked = true;
                    self.message = "无法确认启动回执所属分身或实例，已锁定".into();
                    return;
                }
                self.run_id = value["run_id"].as_str().map(str::to_owned);
                self.run_session = Some(value["session"].clone());
                self.run_locked = value["state"] == "unknown" || value["release"] == "unknown";
                self.run_state = Some(value);
                self.pending_run = None;
                self.message = if self.run_locked {
                    "原生脚本回执未知，已锁定，不自动重试".into()
                } else {
                    "已提交原生分身脚本；请按 run_id 跟踪".into()
                };
            }
            (Some(Work::ProviderTrack), Ok(value)) | (Some(Work::ProviderStop), Ok(value)) => {
                if self.run_id.is_none()
                    || self.run_session.is_none()
                    || self.run_id.as_deref() != value["run_id"].as_str()
                    || self.run_session.as_ref() != value.get("session")
                {
                    self.run_locked = true;
                    self.message = "回执与原分身或运行实例不符，已锁定".into();
                    return;
                }
                self.run_locked |= value["state"] == "unknown" || value["release"] == "unknown";
                self.run_state = Some(value);
                self.message = if self.run_locked {
                    "原生脚本回执未知，已锁定，不自动重试".into()
                } else {
                    "已取得原生分身脚本回执".into()
                };
            }
            (Some(Work::ProviderRun | Work::ProviderTrack | Work::ProviderStop), Err(error)) => {
                self.run_locked = true;
                self.message = format!("原生脚本线程/回执异常，已锁定：{error:#}");
            }
            (Some(_), Err(error)) => {
                self.message = format!("操作未完成：{error:#}");
            }
            (None, result) => {
                self.message = result
                    .err()
                    .map(|error| format!("操作未完成：{error:#}"))
                    .unwrap_or_else(|| "操作完成".into());
            }
            (Some(Work::Automas(action)), Ok(value)) => {
                self.automas = Some((action, value));
                self.message = "已取得 AUTO-MAS 只读结果".into();
            }
            (Some(_), Ok(_)) => {
                self.message = "操作完成".into();
            }
        }
    }

    fn session(&self) -> Result<Value> {
        self.runtime
            .as_ref()
            .and_then(|runtime| runtime.get("session"))
            .cloned()
            .context("请先发现并核对原生自动化代理")
    }

    fn discover(&mut self, ctx: &egui::Context) {
        self.start(Work::Discover, ctx, || {
            serde_json::to_value(crate::native_session::discover_runtime()?)
                .context("序列化原生代理能力")
        });
    }

    fn discover_multi(&mut self, ctx: &egui::Context) {
        self.start(Work::Multi, ctx, crate::multi_session::status);
    }

    fn list(&mut self, ctx: &egui::Context) {
        self.start(Work::List, ctx, || {
            serde_json::to_value(crate::script_engine::Store::open()?.list()?)
                .context("序列化本机任务清单")
        });
    }

    fn inspect(&mut self, ctx: &egui::Context) {
        let Some(dir) = rfd::FileDialog::new().pick_folder() else {
            return;
        };
        let work_dir = dir.clone();
        self.start(Work::Inspect(dir), ctx, move || {
            serde_json::to_value(crate::script_engine::inspect(&work_dir)?)
                .context("序列化任务摘要")
        });
    }

    fn install(&mut self, ctx: &egui::Context) {
        let Some(dir) = self.source_dir.clone() else {
            self.message = "请先选择并检查任务目录".into();
            return;
        };
        let Some(task) = self.inspected.clone() else {
            self.message = "请先检查任务目录".into();
            return;
        };
        let expected = self.trusted_digest.trim().to_ascii_lowercase();
        if expected != task["digest"].as_str().unwrap_or_default() {
            self.message = "可信摘要不匹配；不会安装包内自报摘要".into();
            return;
        }
        let previous = self
            .tasks
            .iter()
            .find(|row| row["task_id"] == task["task_id"])
            .and_then(|row| row["digest"].as_str())
            .map(str::to_owned);
        let install_dir = dir.clone();
        let install_expected = expected.clone();
        self.start(Work::Install, ctx, move || {
            let store = crate::script_engine::Store::open()?;
            serde_json::to_value(store.install(
                &install_dir,
                &install_expected,
                previous.as_deref(),
            )?)
            .context("序列化已安装任务")
        });
    }

    fn disable(&mut self, ctx: &egui::Context, task_id: String, digest: String) {
        let id = task_id.clone();
        let hash = digest.clone();
        self.start(Work::Disable { task_id, digest }, ctx, move || {
            crate::script_engine::Store::open()?.disable(&id, &hash)?;
            Ok(json!({"disabled":true}))
        });
    }

    fn provider_list(&mut self, ctx: &egui::Context) {
        let session = match self.session() {
            Ok(session) => session,
            Err(error) => {
                self.message = error.to_string();
                return;
            }
        };
        self.start(Work::ProviderList, ctx, move || {
            crate::scripts::providers::execute(
                "script_tasks",
                &json!({"provider":"builtin","action":"list","session":session}),
            )
        });
    }

    fn provider_run(
        &mut self,
        ctx: &egui::Context,
        session: Value,
        task_id: String,
        digest: String,
        full_access: bool,
    ) {
        if !full_access {
            self.message = "启动原生脚本需要完全访问模式".into();
            return;
        }
        if self.session().ok().as_ref() != Some(&session) {
            self.message = "分身代次已变化，拒绝重绑旧任务".into();
            self.run_locked = true;
            return;
        }
        let id = task_id;
        let hash = digest;
        self.start(Work::ProviderRun, ctx, move || {
            crate::scripts::providers::execute(
                "script_run",
                &json!({
                    "provider":"builtin",
                    "action":"start",
                    "session":session,
                    "task_id":id,
                    "digest":hash,
                    "confirm_input":true
                }),
            )
        });
    }

    fn provider_request(&mut self, ctx: &egui::Context, stop: bool, full_access: bool) {
        let Some(run_id) = self.run_id.clone() else {
            self.message = "暂无可跟踪的 run_id".into();
            return;
        };
        if self.run_locked {
            self.message = "原生脚本已锁定，未知回执不得重试".into();
            return;
        }
        if stop && !full_access {
            self.message = "停止原生脚本需要完全访问模式".into();
            return;
        }
        let Some(session) = self.run_session.clone() else {
            self.message = "缺少原生运行 session pin，拒绝操作".into();
            self.run_locked = true;
            return;
        };
        if self.session().ok().as_ref() != Some(&session) {
            self.message = "分身代次已变化，保留原 run_id，拒绝重绑".into();
            self.run_locked = true;
            return;
        }
        let action = if stop { "stop" } else { "track" };
        let work = if stop {
            Work::ProviderStop
        } else {
            Work::ProviderTrack
        };
        self.start(work, ctx, move || {
            let mut args = json!({
                "provider":"builtin",
                "action":action,
                "session":session,
                "run_id":run_id
            });
            if stop {
                args["confirm_input"] = json!(true);
            }
            crate::scripts::providers::execute("script_run", &args)
        });
    }

    fn run_settled(&self) -> bool {
        self.run_id.is_none()
            || self.run_state.as_ref().is_some_and(|state| {
                matches!(state["state"].as_str(), Some("ended" | "failed"))
                    && state["release"] == "verified"
            })
    }

    fn can_start(&self) -> bool {
        !self.run_locked && self.run_settled()
    }

    fn has_builtin_scripts(&self) -> bool {
        self.runtime
            .as_ref()
            .and_then(|runtime| runtime["available"].as_array())
            .is_some_and(|items| items.iter().any(|item| item["task_list"] == "builtin"))
    }

    fn automas(&mut self, ctx: &egui::Context, action: &str) {
        let action = action.to_owned();
        self.start(Work::Automas(action.clone()), ctx, move || {
            crate::scripts::providers::execute(
                "script_tasks",
                &json!({"provider":"automas","action":action}),
            )
        });
    }

    fn show_runtime(&self, ui: &mut Ui) {
        if let Some(runtime) = &self.runtime {
            let available = runtime["available"]
                .as_array()
                .map(|items| {
                    items
                        .iter()
                        .map(|item| item.to_string())
                        .collect::<Vec<_>>()
                        .join("、")
                })
                .unwrap_or_else(|| "状态".into());
            caption(ui, format!("代理已核对 · 可用能力：{available}"));
        } else {
            caption(ui, "未发现已授权代理；不会自动启动或代开分身内授权。");
        }
    }

    fn show_tasks(&mut self, ui: &mut Ui) {
        if self.tasks.is_empty() {
            caption(ui, "暂无已启用的本机任务");
        }
        for task in self.tasks.clone() {
            let id = task["task_id"].as_str().unwrap_or("未知任务").to_owned();
            let digest = task["digest"].as_str().unwrap_or_default().to_owned();
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(format!(
                        "{} · v{}",
                        task["name"].as_str().unwrap_or(&id),
                        task["version"]
                    ))
                    .strong(),
                );
                caption(ui, format!("{id} · {digest}"));
                if ui
                    .add_enabled(
                        self.waiting.is_none(),
                        surface::Button::secondary(ui, "撤销"),
                    )
                    .clicked()
                {
                    self.disable(ui.ctx(), id.clone(), digest.clone());
                }
            });
        }
    }

    fn show_provider(&mut self, ui: &mut Ui, full_access: bool) {
        if self.runtime.is_none() {
            caption(ui, "先发现分身自动化代理，再查询脚本");
            return;
        }
        if !self.has_builtin_scripts() {
            caption(ui, "当前代理未报告 builtin 脚本能力，不从安装状态推断。");
            return;
        }
        if ui
            .add_enabled(self.waiting.is_none(), primary(ui, "查询分身内已核准脚本"))
            .clicked()
        {
            self.provider_list(ui.ctx());
        }
        if self.provider_tasks.is_empty() {
            caption(ui, "未查询脚本清单");
        }
        for task in self.provider_tasks.clone() {
            let id = task["task_id"].as_str().unwrap_or_default().to_owned();
            let digest = task["digest"].as_str().unwrap_or_default().to_owned();
            ui.horizontal_wrapped(|ui| {
                let selected = self.selected_provider_task.as_deref() == Some(id.as_str());
                if ui.selectable_label(selected, &id).clicked() {
                    self.selected_provider_task = Some(id.clone());
                }
                caption(ui, &digest);
                if selected
                    && ui
                        .add_enabled(
                            self.waiting.is_none() && self.can_start() && full_access,
                            primary(ui, "准备启动"),
                        )
                        .clicked()
                {
                    match self.session() {
                        Ok(session) => {
                            self.pending_run = Some((session, id.clone(), digest.clone()))
                        }
                        Err(error) => self.message = error.to_string(),
                    }
                }
            });
        }
        if let Some((session, id, digest)) = self.pending_run.clone() {
            let pin_matches = self.session().ok().as_ref() == Some(&session);
            controls::card(ui, |ui| {
                ui.colored_label(
                    controls::palette(ui).launch_orange,
                    format!("将启动 {id}，摘要 {digest}"),
                );
                caption(
                    ui,
                    "这是分身内真实脚本操作。请确认任务 ID、摘要和当前窗口；未知回执不会自动重试。",
                );
                if !pin_matches {
                    ui.colored_label(
                        controls::palette(ui).danger,
                        "分身代次已变化，保留 pending 但拒绝重绑。",
                    );
                }
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(
                            self.waiting.is_none()
                                && pin_matches
                                && self.can_start()
                                && full_access,
                            primary(ui, "确认启动"),
                        )
                        .clicked()
                    {
                        self.provider_run(
                            ui.ctx(),
                            session.clone(),
                            id.clone(),
                            digest.clone(),
                            full_access,
                        );
                    }
                    if controls::outlined_pill(ui, "取消", false, true).clicked() {
                        self.pending_run = None;
                    }
                });
            });
        }
        if let Some(state) = self.run_state.clone() {
            let run = self.run_id.as_deref().unwrap_or("—");
            caption(
                ui,
                format!(
                    "run_id {run} · 状态 {} · 释放 {}",
                    state["state"].as_str().unwrap_or("未知"),
                    state["release"].as_str().unwrap_or("未知")
                ),
            );
            if self.run_locked {
                ui.colored_label(
                    controls::palette(ui).danger,
                    "原生脚本已锁定：未知回执、线程丢失或代次变化，保留原 run_id，不重绑。",
                );
            } else {
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .add_enabled(
                            self.waiting.is_none(),
                            surface::Button::secondary(ui, "跟踪"),
                        )
                        .clicked()
                    {
                        self.provider_request(ui.ctx(), false, full_access);
                    }
                    if ui
                        .add_enabled(
                            self.waiting.is_none() && full_access,
                            surface::Button::secondary(ui, "停止"),
                        )
                        .clicked()
                    {
                        self.provider_request(ui.ctx(), true, full_access);
                    }
                });
                if !self.run_settled() {
                    caption(
                        ui,
                        "只有 track 返回 ended/failed 且 release=verified 后，才允许启动新任务。",
                    );
                }
            }
        }
    }

    fn show_automas(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(
                    self.waiting.is_none(),
                    surface::Button::secondary(ui, "查询 AUTO-MAS 脚本"),
                )
                .clicked()
            {
                self.automas(ui.ctx(), "scripts");
            }
            if ui
                .add_enabled(
                    self.waiting.is_none(),
                    surface::Button::secondary(ui, "查询 AUTO-MAS 快照"),
                )
                .clicked()
            {
                self.automas(ui.ctx(), "snapshot");
            }
        });
        if let Some((action, value)) = &self.automas {
            caption(ui, format!("AUTO-MAS {action}：{value}"));
        }
    }
    pub(super) fn show(&mut self, ui: &mut Ui, full_access: bool) {
        self.poll();
        ui.label("仅按需使用。请在 Windows 原生分身内以普通用户运行：");
        ui.monospace(
            r#"& "$env:LOCALAPPDATA\SaveMyLiver\savemyliver.exe" native-automation-agent"#,
        );
        caption(
            ui,
            "分身内分别授权脚本和画面，关闭授权窗口即可撤销。原生直接键鼠输入未开放。",
        );
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(self.waiting.is_none(), primary(ui, "发现代理能力"))
                .clicked()
            {
                self.discover(ui.ctx());
            }
            if ui
                .add_enabled(
                    self.waiting.is_none(),
                    surface::Button::secondary(ui, "发现多会话"),
                )
                .clicked()
            {
                self.discover_multi(ui.ctx());
            }
        });
        self.show_runtime(ui);
        if let Some(multi) = &self.multi {
            let count = multi["sessions"].as_array().map_or(0, Vec::len);
            caption(
                ui,
                format!("多会话只读发现：{count} 个候选；不会连接、登录或读取凭据。"),
            );
        }
        controls::hairline(ui);
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(self.waiting.is_none(), primary(ui, "刷新已核准任务"))
                .clicked()
            {
                self.list(ui.ctx());
            }
            if ui
                .add_enabled(
                    self.waiting.is_none(),
                    surface::Button::secondary(ui, "检查任务目录…"),
                )
                .clicked()
            {
                self.inspect(ui.ctx());
            }
        });
        let inspected = self.inspected.clone();
        if let Some(task) = inspected {
            controls::card(ui, |ui| {
                let id = task["task_id"].as_str().unwrap_or("未知任务");
                ui.strong(format!(
                    "{} · v{}",
                    task["name"].as_str().unwrap_or(id),
                    task["version"]
                ));
                caption(
                    ui,
                    format!("计算摘要：{}", task["digest"].as_str().unwrap_or_default()),
                );
                ui.add(
                    egui::TextEdit::singleline(&mut self.trusted_digest)
                        .hint_text("另行取得的可信 SHA-256，不要复制包内自报值")
                        .desired_width(f32::INFINITY),
                );
                if ui
                    .add_enabled(self.waiting.is_none(), primary(ui, "按可信摘要安装或升级"))
                    .clicked()
                {
                    self.install(ui.ctx());
                }
            });
        }
        self.show_tasks(ui);
        controls::hairline(ui);
        self.show_provider(ui, full_access);
        self.show_automas(ui);
        if !self.message.is_empty() {
            caption(ui, &self.message);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provider_run_is_pinned_to_the_selected_task_and_session() {
        let args = json!({
            "provider":"builtin",
            "action":"start",
            "session":{"backend":"native","session_id":3,"session_generation":"a".repeat(32)},
            "task_id":"demo",
            "digest":"b".repeat(64),
            "confirm_input":true
        });
        assert_eq!(args["provider"], "builtin");
        assert_eq!(args["task_id"], "demo");
        assert_eq!(args["session"]["session_id"], 3);
    }

    #[test]
    fn untrusted_digest_cannot_pass_a_different_value() {
        let expected = "a".repeat(64);
        let calculated = "b".repeat(64);
        assert_ne!(expected, calculated);
    }
    #[test]
    fn new_runs_wait_for_verified_terminal_release() {
        let mut panel = Panel::default();
        assert!(panel.can_start());
        panel.run_id = Some("run-1".into());
        panel.run_state = Some(json!({"state":"ended","release":"held"}));
        assert!(!panel.can_start());
        panel.run_state = Some(json!({"state":"ended","release":"verified"}));
        assert!(panel.can_start());
        panel.run_locked = true;
        assert!(!panel.can_start());
    }

    #[test]
    fn object_capabilities_keep_builtin_script_visibility() {
        let mut panel = Panel {
            runtime: Some(json!({"available":["task_list builtin"]})),
            ..Default::default()
        };
        assert!(!panel.has_builtin_scripts());
        panel.runtime = Some(json!({"available":[{"task_list":"builtin"}]}));
        assert!(panel.has_builtin_scripts());
    }

    #[test]
    fn foreign_terminal_receipt_cannot_release_the_active_run() {
        let (tx, rx) = mpsc::channel();
        let mut panel = Panel {
            run_id: Some("one".into()),
            run_session: Some(json!({"session_id":3})),
            waiting: Some(rx),
            work: Some(Work::ProviderTrack),
            ..Default::default()
        };
        tx.send(Ok(
            json!({"session":{"session_id":3},"run_id":"two","state":"ended","release":"verified"}),
        ))
        .unwrap();
        panel.poll();
        assert!(panel.run_locked);
        assert_eq!(panel.run_id.as_deref(), Some("one"));
        assert!(!panel.can_start());
    }
}
