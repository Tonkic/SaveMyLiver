//! Home preference only: switching never connects, disconnects, or routes input.
use super::*;
use crate::backend::BackendKind;
use crate::native_session::{Activation, Direction};
use anyhow::ensure;
use serde::{Deserialize, Serialize};
use std::path::Path;
#[derive(Default)]
struct Snapshot {
    waiting: Option<Receiver<Result<Value>>>,
    shown: Option<(Instant, Result<Value>)>,
}

impl Snapshot {
    fn start(&mut self, id: u32, ctx: &egui::Context) {
        if self.waiting.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.waiting = Some(rx);
        self.shown = None;
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(crate::native_session::windows_for(id));
            ctx.request_repaint();
        });
    }

    fn poll(&mut self, id: u32) {
        let Some(rx) = &self.waiting else {
            return;
        };
        let result = match rx.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(_) => Err(anyhow::anyhow!("窗口检查中断")),
        };
        self.waiting = None;
        self.shown = Some((
            Instant::now(),
            result.and_then(|v| {
                ensure!(
                    v["session_id"] == id
                        && v["state"] == "active"
                        && v["input_authorized"] == false
                        && v["windows"].is_array(),
                    "窗口清单与当前分身不符"
                );
                Ok(v)
            }),
        ));
    }

    fn show(&mut self, ui: &mut Ui, id: u32) {
        let label = if self.waiting.is_some() {
            "正在查询…"
        } else if self.shown.is_some() {
            "重新查询"
        } else {
            "查看窗口"
        };
        ui.horizontal(|ui| {
            let width = if self.shown.is_some() {
                (ui.available_width() - surface::GAP) / 2.
            } else {
                ui.available_width()
            };
            if ui
                .add_enabled(self.waiting.is_none(), primary(ui, label).sized(width))
                .clicked()
            {
                self.start(id, ui.ctx());
            }
            if self.shown.is_some()
                && ui
                    .add(surface::Button::secondary(ui, "收起").sized(width))
                    .clicked()
            {
                self.shown = None;
            }
        });
        match &self.shown {
            Some((at, Ok(v))) => {
                let windows = v["windows"].as_array().expect("validated inventory");
                caption(
                    ui,
                    format!(
                        "{} 个窗口 · {} 秒前查询",
                        windows.len(),
                        at.elapsed().as_secs()
                    ),
                );
                if windows.is_empty() {
                    caption(ui, "未发现可列出的窗口，请检查是否已最小化。");
                }
                for row in windows {
                    controls::hairline(ui);
                    let name = row["process_exe"].as_str().unwrap_or_default();
                    ui.add(egui::Label::new(RichText::new(name).size(15.).strong()).truncate())
                        .on_hover_text(name);
                    let front = if row["foreground"] == true {
                        "前台 · "
                    } else {
                        ""
                    };
                    caption(
                        ui,
                        format!(
                            "{front}{} × {} · PID {}",
                            row["size"][0], row["size"][1], row["pid"]
                        ),
                    );
                }
            }
            Some((_, Err(e))) => {
                ui.colored_label(controls::palette(ui).danger, format!("{e:#}"));
                caption(ui, "请在分身里双击护肝酱，选「仅查看窗口」后重试。");
            }
            None => (),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Mode {
    Yomori,
    Multi,
    #[default]
    Native,
}

const FILE: &str = "desktop_session.json";

impl Mode {
    fn read(root: &Path) -> Result<Self> {
        Ok(match crate::migration::home_backend(root)? {
            BackendKind::Native => Self::Native,
            BackendKind::Yomori => Self::Yomori,
            BackendKind::Multi => Self::Multi,
        })
    }

    fn save(self, root: &Path) -> Result<()> {
        let dir = root.join("local");
        fs::create_dir_all(&dir)?;
        ensure!(packs::plain(&dir)?.is_dir(), "分身设置目录无效");
        let path = dir.join(FILE);
        if path.try_exists()? {
            ensure!(packs::plain(&path)?.is_file(), "分身设置文件无效");
        }
        let value = match self {
            Self::Native => "native",
            Self::Yomori => "yomori",
            Self::Multi => "multi",
        };
        plugins::atomic(&path, serde_json::to_string(value)?.as_bytes())
    }
}

#[derive(Default)]
pub(super) struct Choice {
    mode: Mode,
    pub(super) choosing: bool,
    activation: Activation,
    viewer: Option<std::process::Child>,
    reading: Option<Receiver<Result<Value>>>,
    sampled: Option<Instant>,
    state: Option<Result<Value>>,
    snapshot: Snapshot,
}

impl Choice {
    pub(super) fn restore(&mut self) -> Result<()> {
        self.restore_from(&packs::home()?)
    }

    fn restore_from(&mut self, root: &Path) -> Result<()> {
        self.mode = Mode::read(root)?;
        self.choosing = !root.join("local").join(FILE).try_exists()?;
        Ok(())
    }

    pub(super) fn native(&self) -> bool {
        self.mode == Mode::Native
    }
    pub(super) fn legacy(&self) -> bool {
        self.mode == Mode::Yomori
    }
    pub(super) fn multi(&self) -> bool {
        self.mode == Mode::Multi
    }
    pub(super) fn choose_route(&mut self, multi: bool) -> Result<()> {
        self.select(
            &packs::home()?,
            if multi { Mode::Multi } else { Mode::Native },
        )
    }
    pub(super) fn use_legacy(&mut self) -> Result<()> {
        self.select(&packs::home()?, Mode::Yomori)
    }

    pub(super) fn active_id(&self) -> Option<u32> {
        let state = self.state.as_ref()?.as_ref().ok()?;
        if state["state"] != "active" || state["enabled"] != true {
            return None;
        }
        u32::try_from(state["session_id"].as_u64()?)
            .ok()
            .filter(|id| *id != 0 && *id != u32::MAX)
    }

    fn accept_status(&mut self, result: Result<Value>) {
        let old = self.active_id();
        self.state = Some(result);
        if old.is_none() || self.active_id() != old {
            self.snapshot = Snapshot::default();
        }
    }

    pub(super) fn leave_home(&mut self) {
        if self.native() {
            self.invalidate();
        }
    }

    fn invalidate(&mut self) {
        self.snapshot = Snapshot::default();
        self.sampled = None;
        self.state = None;
        self.reading = None;
    }

    fn select(&mut self, root: &Path, next: Mode) -> Result<()> {
        next.save(root)?;
        self.mode = next;
        self.choosing = false;
        self.invalidate();
        Ok(())
    }

    pub(super) fn selector(&mut self, ui: &mut Ui) -> Result<bool> {
        let mut next = self.mode;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = surface::GAP;
            let width = (ui.available_width() - surface::GAP) * 0.5;
            for (mode, label) in [(Mode::Native, "桌面分身"), (Mode::Multi, "多开")] {
                let selected = self.mode == mode;
                let pal = controls::palette(ui);
                let button = if selected {
                    surface::Button::new(
                        label,
                        pal.active_tint,
                        pal.active_tint,
                        pal.link_blue,
                        pal.link_blue,
                    )
                } else {
                    surface::Button::secondary(ui, label)
                };
                if ui.add(button.sized(width)).clicked() {
                    next = mode;
                }
            }
        });
        if next == self.mode {
            return Ok(false);
        }
        self.select(&packs::home()?, next)?;
        Ok(true)
    }

    // Called only by the live UI, never during synthetic rendering.
    pub(super) fn tick(&mut self, ctx: &egui::Context) {
        if let Some(viewer) = &mut self.viewer {
            match viewer.try_wait() {
                Ok(Some(_)) => {
                    self.viewer = None;
                    self.invalidate();
                }
                Err(e) => {
                    self.accept_status(Err(e.into()));
                    return;
                }
                Ok(None) => (),
            }
        }
        if let Some(rx) = &self.reading {
            let result = match rx.try_recv() {
                Ok(result) => result,
                Err(mpsc::TryRecvError::Empty) => return,
                Err(_) => Err(anyhow::anyhow!("桌面分身状态检查中断")),
            };
            self.reading = None;
            self.accept_status(result);
            self.sampled = Some(Instant::now());
        }
        if let Some(id) = self.active_id() {
            self.snapshot.poll(id);
        }
        if self
            .sampled
            .is_none_or(|t| t.elapsed() >= Duration::from_secs(5))
        {
            let (tx, rx) = mpsc::channel();
            self.reading = Some(rx);
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                let _ = tx.send(crate::native_session::status());
                ctx.request_repaint();
            });
        }
    }

    fn phase(&self) -> Option<&str> {
        self.state.as_ref()?.as_ref().ok()?["environment_phase"].as_str()
    }

    fn transition(&self) -> Option<Direction> {
        let state = self.state.as_ref()?.as_ref().ok()?;
        if self.viewer.is_some() || state["state"] != "absent" {
            return None;
        }
        match self.phase()? {
            "original" if self.wrapper_conflict() => Some(Direction::Native),
            "backed_up" if state["rdp_provider"] == "termsrv" => Some(Direction::Restore),
            _ => None,
        }
    }

    pub(super) fn refresh_environment(&mut self) {
        self.invalidate();
    }

    fn wrapper_conflict(&self) -> bool {
        self.state
            .as_ref()
            .and_then(|r| r.as_ref().ok())
            .is_some_and(|v| {
                v["native_connect_blocker"] == "rdp_wrapper"
                    && matches!(v["state"].as_str(), Some("absent" | "disconnected"))
            })
    }

    pub(super) fn requires_attention(&self) -> bool {
        self.wrapper_conflict()
            || self
                .phase()
                .is_some_and(|p| matches!(p, "review_required" | "restart_required" | "conflict"))
    }

    fn action(&self) -> (&'static str, Option<&'static str>) {
        match self.state.as_ref() {
            _ if self.active_id().is_some() => ("分身已连接", None),
            Some(Err(_)) => ("无法确认分身状态", None),
            _ if self.viewer.is_some() => ("请在分身窗口确认或等待连接", None),
            _ if self.phase() == Some("review_required") => ("上次切换未完成", None),
            _ if self.phase() == Some("restart_required") => ("配置已保存 · 待重启", None),
            _ if self.phase() == Some("conflict") => ("配置与备份不一致", None),
            _ if self.wrapper_conflict() => ("分身环境冲突", None),
            Some(Ok(v)) if v["state"] == "absent" => ("尚未打开", Some("打开桌面分身")),
            Some(Ok(v)) if v["state"] == "disconnected" && v["enabled"] == true => {
                ("分身已断开", Some("重新连接"))
            }
            Some(_) => ("分身暂不可用，请稍后刷新", None),
            None => ("正在检查分身…", None),
        }
    }

    fn activation_choice(&mut self, ui: &mut Ui, enabled: bool) {
        ui.add_enabled_ui(enabled, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.radio_value(&mut self.activation, Activation::Service, "重启服务");
                ui.radio_value(&mut self.activation, Activation::Reboot, "手动重启电脑");
            });
        });
        ui.add_space(10.);
        ui.colored_label(
            controls::palette(ui).launch_orange,
            match self.activation {
                Activation::Service => "重启服务会中断远程桌面连接。",
                Activation::Reboot => "只保存配置，重启电脑后生效。",
            },
        );
    }

    pub(super) fn native_card(
        &mut self,
        ui: &mut Ui,
        allow_change: bool,
    ) -> Result<Option<(Direction, Activation)>> {
        let mut change = None;
        let (status, action) = self.action();
        let mut launch = false;
        controls::card(ui, |ui| {
            ui.horizontal(|ui| {
                let width = ui.available_width() - surface::ICON - surface::GAP;
                let hint = controls::left_label(
                    ui,
                    width,
                    surface::ICON,
                    RichText::new(status).size(surface::BODY).strong(),
                );
                if let Some(Err(e)) = &self.state {
                    hint.on_hover_text(format!("{e:#}"));
                }
                if controls::icon_btn(
                    ui,
                    icon::ARROW_CLOCKWISE,
                    "刷新分身状态",
                    self.reading.is_none(),
                ) {
                    self.invalidate();
                }
            });
            if self.active_id().is_none() {
                match self.phase() {
                    Some("review_required") => {
                        ui.add_space(16.);
                        let Some(Ok(state)) = &self.state else {
                            return;
                        };
                        let (direction, label) = match state["rdp_provider"].as_str() {
                            Some("termsrv") => (Direction::Native, "重试切换到桌面分身"),
                            Some("rdp_wrapper") => (Direction::Restore, "重试恢复多开"),
                            _ => {
                                ui.label("无法识别当前设置，请刷新。");
                                return;
                            }
                        };
                        if ui
                            .add_enabled(
                                allow_change,
                                primary(ui, label).sized(ui.available_width()),
                            )
                            .clicked()
                        {
                            change = Some((direction, Activation::Service));
                        }
                        return;
                    }
                    Some("restart_required") => {
                        caption(
                            ui,
                            "请保存工作并重启 Windows 后再检查。仅重启护肝酱不会生效。",
                        );
                        return;
                    }
                    Some("conflict") => {
                        caption(
                            ui,
                            "已保留备份，请由管理员核对远程桌面配置。不会覆盖现有设置。",
                        );
                        return;
                    }
                    _ => (),
                }
            }
            ui.add_space(16.);
            if let Some(id) = self.active_id() {
                self.snapshot.show(ui, id);
            }
            if let Some(direction) = self.transition() {
                let mut expanded = false;
                section(ui, "环境设置", icon::FADERS_HORIZONTAL, |ui| {
                    expanded = true;
                    let label = match direction {
                        Direction::Native => {
                            ui.label("切换后，依赖当前配置的多开将不可用。");
                            "备份并切换到原生环境…"
                        }
                        Direction::Restore => "恢复原多开配置…",
                    };
                    self.activation_choice(ui, allow_change);
                    ui.add_space(12.);
                    if ui
                        .add_enabled(
                            allow_change,
                            surface::Button::secondary(ui, label).sized(ui.available_width()),
                        )
                        .clicked()
                    {
                        change = Some((direction, self.activation));
                    }
                });
                if expanded {
                    return;
                }
                ui.add_space(16.);
            } else if self.wrapper_conflict() {
                ui.colored_label(
                    controls::palette(ui).danger,
                    "请先结束已断开的分身，再切换环境。",
                );
            }
            if let Some(label) = action {
                launch = ui
                    .add(primary(ui, label).sized(ui.available_width()))
                    .on_hover_text("分身与主桌面共享账户和文件")
                    .clicked();
            }
        });
        if launch && self.action().1.is_some() {
            self.viewer = Some(crate::native_session::launch()?);
            self.invalidate();
        }
        Ok(change)
    }

    pub(super) fn clear_windows(&mut self) {
        self.snapshot = Snapshot::default();
    }

    #[cfg(test)]
    pub(super) fn example_multi(&mut self) {
        self.mode = Mode::Multi;
        self.invalidate();
    }

    #[cfg(test)]
    pub(super) fn example_yomori(&mut self) {
        self.mode = Mode::Yomori;
        self.invalidate();
    }

    #[cfg(test)]
    pub(super) fn example_transition(&mut self, phase: &str) {
        self.mode = Mode::Native;
        self.accept_status(Ok(json!({"state":"absent","enabled":true,"rdp_provider":"termsrv","environment_phase":phase})));
    }

    #[cfg(test)]
    pub(super) fn example_wrapper(&mut self, state: &str) {
        self.mode = Mode::Native;
        self.accept_status(Ok(json!({"state":state,"enabled":true,"session_id":3,"native_connect_blocker":"rdp_wrapper","rdp_provider":"rdp_wrapper","environment_phase":"original"})));
    }

    #[cfg(test)]
    pub(super) fn example(&mut self, state: &str) {
        self.mode = Mode::Native;
        self.accept_status(Ok(json!({"state":state, "enabled":true,"session_id":3})));
    }

    #[cfg(test)]
    pub(super) fn example_windows(&mut self) {
        self.example("active");
        self.snapshot.shown = Some((
            Instant::now(),
            Ok(
                json!({"session_id":3,"state":"active","input_authorized":false,"windows":[
                    {"process_exe":"Sample.exe","pid":42,"size":[1280,720],"foreground":true},
                    {"process_exe":"Example.exe","pid":88,"size":[960,540],"foreground":false}
                ]}),
            ),
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn switching_and_restoring_have_different_home_buttons() {
        for (phase, label) in [
            ("original", "备份并切换到原生环境…"),
            ("backed_up", "恢复原多开配置…"),
            ("restart_required", "配置已保存 · 待重启"),
            ("review_required", "重试切换到桌面分身"),
        ] {
            let mut app = Desktop::initial();
            app.page = HOME;
            if phase == "original" {
                app.session.example_wrapper("absent");
            } else {
                app.session.example_transition(phase);
            }
            let ctx = egui::Context::default();
            theme_mode(&ctx, matches!(phase, "backed_up" | "review_required"));
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        vec2(340., 460.),
                    )),
                    ..Default::default()
                },
                |ctx| app.panel(ctx),
            );
            let has = |text: &str| {
                output.shapes.iter().any(
                    |shape| matches!(&shape.shape,egui::Shape::Text(t) if t.galley.text()==text),
                )
            };
            let configurable = matches!(phase, "original" | "backed_up");
            assert_eq!(has("环境设置"), configurable);
            assert_eq!(has(label), !configurable);
            assert_eq!(has("打开桌面分身"), phase == "backed_up");
            assert!(!has("重启服务") && !has("手动重启电脑"));
            if configurable {
                let pos = output
                    .shapes
                    .iter()
                    .find_map(|s| match &s.shape {
                        egui::Shape::Text(t) if t.galley.text() == "环境设置" => {
                            Some(t.pos + t.galley.size() * 0.5)
                        }
                        _ => None,
                    })
                    .unwrap();
                let mut expanded = false;
                for pressed in [true, false] {
                    let frame = ctx.run(
                        egui::RawInput {
                            screen_rect: Some(egui::Rect::from_min_size(
                                egui::Pos2::ZERO,
                                vec2(340., 460.),
                            )),
                            events: vec![
                                egui::Event::PointerMoved(pos),
                                egui::Event::PointerButton {
                                    pos,
                                    pressed,
                                    button: egui::PointerButton::Primary,
                                    modifiers: egui::Modifiers::NONE,
                                },
                            ],
                            ..Default::default()
                        },
                        |ctx| app.panel(ctx),
                    );
                    if !pressed {
                        assert!(!frame.shapes.iter().any(|s| matches!(&s.shape, egui::Shape::Text(t) if t.galley.text()=="打开桌面分身")));
                    }
                    expanded = [label, "重启服务", "手动重启电脑"].iter().all(|text| {
                        frame.shapes.iter().any(
                            |s| matches!(&s.shape,egui::Shape::Text(t) if t.galley.text()==*text),
                        )
                    });
                }
                assert!(expanded, "missing {label}");
            }
            assert_eq!(app.session.activation, Activation::Service);
            assert!(app.job.is_none());
        }
    }

    #[test]
    fn only_safe_home_states_offer_a_separate_confirmed_transition() {
        assert_eq!(Activation::default(), Activation::Service);
        let mut choice = Choice::default();
        choice.example_wrapper("absent");
        assert_eq!(choice.transition(), Some(Direction::Native));
        for state in ["disconnected", "active", "busy"] {
            choice.example_wrapper(state);
            assert!(choice.transition().is_none());
        }
        for phase in ["restart_required", "review_required", "conflict"] {
            choice.accept_status(Ok(json!({"state":"absent","environment_phase":phase})));
            assert!(choice.action().1.is_none() && choice.transition().is_none());
        }
        choice.accept_status(Ok(
            json!({"state":"absent","rdp_provider":"termsrv","environment_phase":"backed_up"}),
        ));
        assert_eq!(choice.transition(), Some(Direction::Restore));
        choice.refresh_environment();
        assert!(choice.transition().is_none());
    }

    #[test]
    fn retry_button_only_returns_one_request_for_an_explicit_click() {
        for (provider, label, direction) in [
            ("termsrv", "重试切换到桌面分身", Direction::Native),
            ("rdp_wrapper", "重试恢复多开", Direction::Restore),
        ] {
            let mut choice = Choice {
                activation: Activation::Reboot,
                ..Default::default()
            };
            choice.accept_status(Ok(json!({"state":"absent","rdp_provider":provider,"environment_phase":"review_required"})));
            let ctx = egui::Context::default();
            theme(&ctx);
            let mut render = |events, enabled| {
                let mut request = None;
                let out = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            vec2(340., 460.),
                        )),
                        events,
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default().show(ctx, |ui| {
                            request = choice.native_card(ui, enabled).unwrap();
                        });
                    },
                );
                let pos = out
                    .shapes
                    .iter()
                    .find_map(|s| match &s.shape {
                        egui::Shape::Text(t) if t.galley.text() == label => {
                            Some(t.pos + t.galley.size() * 0.5)
                        }
                        _ => None,
                    })
                    .unwrap();
                (request, pos)
            };
            let (request, pos) = render(vec![], true);
            assert!(request.is_none());
            let click = |pressed| {
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        pressed,
                        button: egui::PointerButton::Primary,
                        modifiers: egui::Modifiers::NONE,
                    },
                ]
            };
            assert!(render(click(true), true).0.is_none());
            assert_eq!(
                render(click(false), true).0,
                Some((direction, Activation::Service))
            );
            assert!(render(vec![], false).0.is_none());
            assert!(render(click(true), false).0.is_none());
            assert!(render(click(false), false).0.is_none());
            assert!(render(vec![], true).0.is_none());
        }
    }

    #[test]
    fn environment_results_require_an_explicit_outcome() {
        for (reply, expected) in [
            (
                json!({"changed":false,"activation":"service_verified"}),
                "已生效",
            ),
            (
                json!({"changed":true,"activation":"service_verified"}),
                "已生效",
            ),
            (
                json!({"changed":true,"activation":"restart_required"}),
                "重启 Windows",
            ),
            (json!({"changed":false}), "已取消"),
            (json!({"changed":true}), "未确认"),
            (json!({"changed":true,"activation":"unexpected"}), "未确认"),
        ] {
            let mut app = Desktop::initial();
            let (tx, rx) = mpsc::channel();
            app.job = Some(rx);
            app.job_kind = JobKind::Environment;
            tx.send(Ok(reply)).unwrap();
            app.poll();
            assert!(app.message.contains(expected));
            assert_eq!(app.result.is_some(), expected == "未确认");
            assert!(app.detail.is_none());
            assert!(!app.blocks_close());
        }
    }

    #[test]
    fn wrapper_blocks_only_new_connections_and_clears_on_refresh() {
        let mut choice = Choice::default();
        for state in ["absent", "disconnected"] {
            choice.example_wrapper(state);
            assert!(choice.wrapper_conflict());
            assert!(choice.action().1.is_none());
            choice.example(state);
            assert!(choice.action().1.is_some());
        }
        choice.example_wrapper("active");
        assert!(!choice.wrapper_conflict());
        assert_eq!(choice.active_id(), Some(3));
        assert!(choice.action().1.is_none());
    }

    #[test]
    fn window_list_is_on_demand_and_bound_to_visible_child() {
        let mut choice = Choice::default();
        choice.example("active");
        assert!(choice.snapshot.waiting.is_none() && choice.snapshot.shown.is_none());
        let reply =
            || Ok(json!({"session_id":3,"state":"active","windows":[],"input_authorized":false}));
        let (tx, rx) = mpsc::channel();
        choice.snapshot.waiting = Some(rx);
        tx.send(reply()).unwrap();
        choice.snapshot.poll(3);
        assert!(matches!(choice.snapshot.shown, Some((_, Ok(_)))));
        choice.example("active");
        assert!(choice.snapshot.shown.is_some());
        choice.accept_status(Ok(json!({"state":"active","enabled":true,"session_id":4})));
        assert!(choice.snapshot.shown.is_none());
        for state in ["disconnected", "absent", "busy"] {
            choice.example("active");
            let (tx, rx) = mpsc::channel();
            choice.snapshot.waiting = Some(rx);
            choice.example(state);
            assert!(tx.send(reply()).is_err());
            assert!(choice.active_id().is_none());
        }
        choice.example("active");
        choice.snapshot.shown = Some((Instant::now(), reply()));
        choice.leave_home();
        assert!(choice.active_id().is_none() && choice.snapshot.shown.is_none());
    }

    #[test]
    fn wrong_session_or_closed_worker_never_displays_old_rows() {
        let mut choice = Choice::default();
        choice.example_windows();
        let (tx, rx) = mpsc::channel();
        choice.snapshot.waiting = Some(rx);
        tx.send(Ok(
            json!({"session_id":4,"state":"active","input_authorized":false,"windows":[]}),
        ))
        .unwrap();
        choice.snapshot.poll(3);
        assert!(matches!(choice.snapshot.shown, Some((_, Err(_)))));
        choice.example_windows();
        let (tx, rx) = mpsc::channel();
        choice.snapshot.waiting = Some(rx);
        drop(tx);
        choice.snapshot.poll(3);
        assert!(matches!(choice.snapshot.shown, Some((_, Err(_)))));
        choice.accept_status(Err(anyhow::anyhow!("status unavailable")));
        assert!(choice.snapshot.shown.is_none());
    }

    #[test]
    fn first_visit_and_home_keep_scripts_on_their_own_page() {
        for (size, dark) in [(vec2(340., 460.), true), (vec2(420., 680.), false)] {
            let ctx = egui::Context::default();
            theme_mode(&ctx, dark);
            let mut app = Desktop::initial();
            app.page = HOME;
            app.session.choosing = true;
            for stage in 0..4 {
                match stage {
                    1 => {
                        app.session.choosing = false;
                        app.session.example("absent");
                    }
                    2 => {
                        app.session.mode = Mode::Multi;
                        app.session.invalidate();
                    }
                    3 => {
                        app.page = SCRIPTS;
                        app.session.example("active");
                    }
                    _ => (),
                }
                let mut paint = || {
                    ctx.run(
                        egui::RawInput {
                            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                            ..Default::default()
                        },
                        |ctx| app.panel(ctx),
                    )
                };
                let _ = paint();
                let frame = paint();
                let visible = |label: &str| {
                    frame.shapes.iter().any(|shape| matches!(&shape.shape,egui::Shape::Text(t) if t.galley.text()==label && shape.clip_rect.expand(1.).contains_rect(egui::Rect::from_min_size(t.pos,t.galley.size()))))
                };
                for label in ["首页", "脚本", "监控", "社区", "设置"] {
                    assert!(visible(label), "{size:?} {label}");
                }
                if stage < 3 {
                    assert!(visible("桌面分身") && visible("多开"));
                    for shape in &frame.shapes {
                        if let egui::Shape::Text(text) = &shape.shape {
                            for internal in [
                                "我的脚本",
                                "添加脚本",
                                "一键每日",
                                "Yomori",
                                "PowerShell",
                                "run_id",
                                "共享账户",
                                "代理",
                                "native-",
                            ] {
                                assert!(!text.galley.text().contains(internal), "{internal}");
                            }
                        }
                    }
                }
                assert_eq!(visible("选择分身方式"), stage == 0);
                assert_eq!(visible("打开桌面分身"), stage == 1);
                if stage == 3 {
                    assert!(visible("我的脚本") && visible("添加脚本"));
                    assert_eq!(frame.shapes.iter().filter(|shape|matches!(&shape.shape,egui::Shape::Text(t) if t.galley.text()=="添加脚本")).count(),1);
                }
                assert!(
                    app.job.is_none() && app.session.viewer.is_none() && app.overview.is_none()
                );
            }
        }
    }

    #[test]
    fn selection_is_persistent_and_does_not_start_or_reuse_a_session() -> Result<()> {
        let root = tempfile::tempdir()?;
        let mut choice = Choice::default();
        assert_eq!(Mode::read(root.path())?, Mode::Native);
        assert!(choice.native() && !root.path().join("local").exists());
        choice.restore_from(root.path())?;
        assert!(choice.choosing);
        choice.select(root.path(), Mode::Multi)?;
        let mut restored = Choice::default();
        restored.restore_from(root.path())?;
        assert!(restored.multi() && !restored.choosing && restored.active_id().is_none());
        choice.select(root.path(), Mode::Yomori)?;
        assert_eq!(Mode::read(root.path())?, Mode::Yomori);
        assert_eq!(
            fs::read_to_string(root.path().join("local").join(FILE))?,
            "\"yomori\""
        );
        choice.select(root.path(), Mode::Native)?;
        assert_eq!(Mode::read(root.path())?, Mode::Native);
        assert!(choice.viewer.is_none());
        choice.example("absent");
        assert_eq!(choice.action().1, Some("打开桌面分身"));
        choice.example("disconnected");
        assert_eq!(choice.action().1, Some("重新连接"));
        for state in ["active", "busy", "unknown"] {
            choice.example(state);
            assert!(choice.action().1.is_none());
        }
        choice.select(root.path(), Mode::Yomori)?;
        assert!(choice.state.is_none());
        assert_eq!(Mode::read(root.path())?, Mode::Yomori);
        let file = root.path().join("local").join(FILE);
        fs::write(&file, b"bad")?;
        assert!(Mode::read(root.path()).is_err());
        assert!(choice.select(&file, Mode::Native).is_err());
        assert!(!choice.native());
        Ok(())
    }
}
