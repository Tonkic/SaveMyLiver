//! Daily setup for existing legacy channels. Only game choices are stored locally.
use super::*;
use welcome::{link, primary_action};
mod art;
mod daily;
mod directory;
mod progress;
mod quick;
mod scan;
mod titles;
mod welcome;

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, Hash)]
enum Step {
    #[default]
    Welcome,
    Games,
    Handoff,
    Quick,
    Environment,
    Plans,
    Review,
    Pending,
    Run,
    Schedule,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Action {
    Discover,
    Preview,
    Apply,
    Resolve,
    Start,
    Check,
    Finish,
    Close,
}

#[derive(Default)]
pub(super) struct Guide {
    step: Step,
    copied: bool,
    games: Vec<String>,
    query: String,
    directory: directory::Directory,
    progress: progress::Transfer,
    quick: quick::Quick,
    channel: String,
    catalog: Value,
    request: Value,
    review: Value,
    checked: bool,
    error: String,
}

fn rows(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}

fn valid_game(s: &str) -> bool {
    !s.trim().is_empty() && s.chars().count() <= 64 && !s.chars().any(char::is_control)
}

fn read_games(root: &std::path::Path) -> Result<Vec<String>> {
    let dir = root.join("local");
    let path = dir.join("desktop_games.json");
    if !path.try_exists()? {
        return Ok(vec![]);
    }
    anyhow::ensure!(packs::plain(&dir)?.is_dir(), "游戏选择目录无效");
    let meta = packs::plain(&path)?;
    anyhow::ensure!(meta.is_file() && meta.len() <= 8192, "游戏选择记录无效");
    let games: Vec<String> = serde_json::from_slice(&fs::read(path)?)?;
    anyhow::ensure!(
        games.len() <= 16 && games.iter().all(|s| valid_game(s)),
        "请重新选择游戏"
    );
    Ok(games)
}

impl Guide {
    pub(super) fn restore(&mut self) {
        self.directory.restore();
        match packs::home().and_then(|root| read_games(&root)) {
            Ok(games) => self.games = self.directory.titles.selected(&games),
            Err(e) => self.error = e.to_string(),
        }
    }
    fn save(&mut self) {
        let write = || -> Result<()> {
            let dir = packs::home()?.join("local");
            fs::create_dir_all(&dir)?;
            anyhow::ensure!(packs::plain(&dir)?.is_dir(), "游戏选择目录无效");
            plugins::atomic(
                &dir.join("desktop_games.json"),
                &serde_json::to_vec(&self.games)?,
            )
        };
        if let Err(e) = write() {
            self.error = format!("无法保存游戏选择：{e}");
        }
    }
    pub(super) fn is_welcome(&self) -> bool {
        self.step == Step::Welcome
    }
    pub(super) fn title(&self) -> &'static str {
        if self.step == Step::Games {
            "选择游戏"
        } else {
            "护肝酱"
        }
    }
    pub(super) fn scroll_id(&self) -> u8 {
        self.step as u8
    }
    fn reset(&mut self, step: Step) {
        *self = Self {
            step,
            games: std::mem::take(&mut self.games),
            directory: std::mem::take(&mut self.directory),
            ..Default::default()
        };
    }
    fn next_game(&mut self) {
        if !self.games.is_empty() {
            self.games.remove(0);
        }
        self.reset(if self.games.is_empty() {
            Step::Welcome
        } else {
            Step::Environment
        });
        self.save();
    }
    fn selected_ready(&self, state: &Value) -> bool {
        !self.channel.is_empty()
            && rows(&state["channels"])
                .iter()
                .any(|c| c["id"] == self.channel && assistance::is_channel_ready(c))
    }
}

impl Desktop {
    pub(super) fn setup_run_link(&mut self, ui: &mut Ui) {
        if self.home.step == Step::Run && link(ui, "核对首跑结果") {
            self.page = HOME;
            self.daily_job(Action::Check);
        }
    }

    pub(super) fn home_page(&mut self, ui: &mut Ui) {
        if self.home.step == Step::Welcome {
            self.welcome(ui);
            return;
        }
        if self.home.step == Step::Quick {
            self.review_quick(ui);
            return;
        }
        let state = self.connection_state.as_ref().unwrap_or(&Value::Null);
        if matches!(self.home.step, Step::Review | Step::Plans)
            && !self.home.selected_ready(state)
            && self.job.is_none()
        {
            self.home.reset(Step::Environment);
            self.home.error = "原分身已断开，请重新选择。".into();
        }
        let step = self.home.step;
        let previous = match step {
            Step::Handoff | Step::Environment if !self.home.games.is_empty() => Step::Games,
            Step::Review => Step::Plans,
            Step::Plans => Step::Environment,
            _ => Step::Welcome,
        };
        if !matches!(step, Step::Run | Step::Games) {
            ui.horizontal(|ui| {
                if ui
                    .add(surface::Button::secondary(ui, "返回").sized(80.))
                    .clicked()
                {
                    if previous == Step::Plans {
                        self.home.checked = false;
                        self.home.request = Value::Null;
                        self.home.review = Value::Null;
                        self.home.step = Step::Plans;
                    } else {
                        self.home.reset(previous);
                    }
                }
                if previous != Step::Welcome {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .add(surface::Button::tool(ui, icon::HOUSE))
                            .on_hover_text("回首页")
                            .clicked()
                        {
                            self.home.reset(Step::Welcome);
                        }
                    });
                }
            });
        }
        if self.home.step == Step::Handoff {
            self.ai_handoff(ui);
            return;
        }
        let stage = match self.home.step {
            Step::Games => 1,
            Step::Environment => 2,
            Step::Plans | Step::Pending | Step::Review => 3,
            _ => 4,
        };
        if !matches!(self.home.step, Step::Welcome | Step::Games) {
            let pal = controls::palette(ui);
            let (r, _) =
                ui.allocate_exact_size(vec2(ui.available_width(), 4.), egui::Sense::hover());
            for i in 0..4 {
                let x = r.left() + i as f32 * (r.width() + 5.) / 4.;
                ui.painter().rect_filled(
                    egui::Rect::from_min_size(
                        egui::pos2(x, r.top()),
                        vec2((r.width() - 15.) / 4., 4.),
                    ),
                    2.,
                    if i < stage {
                        pal.apple_blue
                    } else {
                        pal.control_gray
                    },
                );
            }
            ui.add_space(10.);
            if stage > 1
                && self.home.step != Step::Pending
                && !(self.home.step == Step::Run && self.home.request.is_null())
                && let Some(game) = self.home.games.first()
            {
                ui.label(RichText::new(game).size(16.).strong().color(pal.link_blue));
            }
        }
        if !self.home.error.is_empty() {
            ui.colored_label(controls::palette(ui).danger, &self.home.error);
        }
        match self.home.step {
            Step::Welcome => (),
            Step::Games => self.pick_games(ui),
            Step::Environment => self.environment(ui),
            _ => self.daily_page(ui),
        }
    }

    fn environment(&mut self, ui: &mut Ui) {
        ui.heading("选择已有分身");
        if self.checking || self.launching || self.connecting {
            caption(ui, "正在检查分身和控制服务…");
            return;
        }
        let state = self.connection_state.as_ref().unwrap_or(&Value::Null);
        let mut channels = rows(&state["channels"])
            .iter()
            .enumerate()
            .filter_map(|(i, c)| Some((i, c, crate::queue::id(&c["id"]).ok()?)))
            .peekable();
        if self.yomori_offline || channels.peek().is_none() {
            ui.strong("旧通道不可用");
            ui.label(
                "请先返回首页，再到「设置 → 分身方式」选择桌面分身，或在原通道恢复后重新检测。",
            );
        } else {
            if link(ui, "复制提示词") {
                self.home.copy_prompt(ui);
                self.home.step = Step::Handoff;
                return;
            }
            ui.add_space(4.);
            if state["control_allowed"] != true {
                ui.label("请在 Yomori 的设置中允许本机控制，再继续配置。");
            }
            let mut chosen = None;
            for (i, c, id) in channels {
                let ready = assistance::is_channel_ready(c);
                let connect =
                    c["state"] == "Disconnected" && state["capabilities"]["connect"] == true;
                let label = assistance::channel_label(c, i);
                let action = if ready {
                    if self.home.games.is_empty() {
                        "选择游戏"
                    } else {
                        "查找日常方案"
                    }
                } else if connect {
                    "连接分身"
                } else {
                    "请在 Yomori 中检查连接"
                };
                controls::card(ui, |ui| {
                    ui.strong(label);
                    caption(
                        ui,
                        format!("{} · {id}", if ready { "已连接" } else { "待连接" }),
                    );
                    if ready || connect {
                        if primary_action(ui, action) {
                            chosen = Some((id.to_owned(), ready));
                        }
                    } else {
                        ui.label(action);
                    }
                });
            }
            if let Some((id, ready)) = chosen {
                if !ready {
                    self.connect_channel(id);
                } else if self.home.games.is_empty() {
                    self.home.step = Step::Games;
                } else {
                    self.home.channel = id;
                    self.daily_job(Action::Discover);
                }
                return;
            }
        }
        if link(ui, "重新检测") {
            self.check_yomori(false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manual_setup_only_offers_existing_channels() {
        for (state, expected) in [
            (None, "旧通道不可用"),
            (Some(json!({"channels":[]})), "旧通道不可用"),
            (Some(json!({"channels":[{"id":""}]})), "旧通道不可用"),
            (
                Some(
                    json!({"channels":[{"id":"a","state":"Disconnected"}],"capabilities":{"connect":true},"control_allowed":true}),
                ),
                "连接分身",
            ),
            (
                Some(
                    json!({"channels":[{"id":"a","state":"Connected","ready":true,"online":true}],"control_allowed":true}),
                ),
                "查找日常方案",
            ),
        ] {
            let mut app = Desktop::initial();
            app.page = HOME;
            app.session.example_yomori();
            app.home.step = Step::Environment;
            app.home.games = vec!["示例游戏".into()];
            app.yomori_offline = state.is_none();
            app.connection_state = state;
            let ctx = egui::Context::default();
            theme_mode(&ctx, false);
            let out = ctx.run(egui::RawInput::default(), |ctx| app.panel(ctx));
            let has = |label: &str| {
                out.shapes
                    .iter()
                    .any(|s| matches!(&s.shape, egui::Shape::Text(t) if t.galley.text() == label))
            };
            assert!(has(expected) && has("重新检测"));
            assert_eq!(has("复制提示词"), expected != "旧通道不可用");
            assert!(!out.shapes.iter().any(|s| {
                matches!(&s.shape, egui::Shape::Text(t) if t.galley.text().contains("下载") || t.galley.text().contains("安装"))
            }));
            assert!(app.job.is_none() && app.home.channel.is_empty() && !app.home.checked);
        }
    }

    #[test]
    fn landing_action_fits_without_scrolling_and_never_starts_work() {
        for size in [vec2(340., 460.), vec2(420., 680.)] {
            for dark in [false, true] {
                let mut app = Desktop::initial();
                app.page = HOME;
                app.session.example_yomori();
                app.yomori_offline = true;
                let ctx = egui::Context::default();
                theme_mode(&ctx, dark);
                let mut anchor = None;
                for frame in 0..3 {
                    app.yomori_offline = frame != 1;
                    let out = ctx.run(
                        egui::RawInput {
                            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                            time: Some(frame as f64 * 0.25),
                            ..Default::default()
                        },
                        |ctx| app.panel(ctx),
                    );
                    assert!(!out.shapes.iter().any(|shape| matches!(&shape.shape, egui::Shape::Text(t) if t.galley.text().contains("怎样算配好了") || t.galley.text() == "手动配置")));
                    for label in [
                        "首页",
                        "监控",
                        "社区",
                        "设置",
                        "游戏日常",
                        "一键每日",
                        "发送给 AI 后可自动安装并试跑脚本",
                        "复制提示词",
                        "选择游戏",
                    ] {
                        let (center, clip) = out
                            .shapes
                            .iter()
                            .find_map(|s| match &s.shape {
                                egui::Shape::Text(t) if t.galley.text() == label => {
                                    Some((t.pos + t.galley.size() * 0.5, s.clip_rect))
                                }
                                _ => None,
                            })
                            .unwrap_or_else(|| panic!("missing {label} at {size:?} frame {frame}"));
                        if label == "一键每日" {
                            assert_eq!(*anchor.get_or_insert(center), center);
                        }
                        assert!(
                            clip.contains(center),
                            "{label}: {center:?} outside {clip:?} at {size:?} frame {frame}"
                        );
                    }
                    let has = |label: &str| {
                        out.shapes.iter().any(|s| {
                        matches!(&s.shape, egui::Shape::Text(t) if t.galley.text() == label && s.clip_rect.contains(t.pos + t.galley.size() * 0.5))
                    })
                    };
                    assert_eq!(has("启动 Yomori"), app.yomori_offline);
                    assert!(has(if app.yomori_offline {
                        "未连接 Yomori"
                    } else {
                        "正在检查每日配置…"
                    }));
                    assert!(app.job.is_none());
                }
            }
        }
    }

    #[test]
    fn narrow_home_keeps_game_picker_and_more_menu_separate() {
        for target in ["16 款", icon::DOTS_THREE] {
            let mut app = Desktop::initial();
            app.page = HOME;
            app.session.example_yomori();
            app.home.directory.example();
            let ctx = egui::Context::default();
            theme_mode(&ctx, true);
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(340., 460.));
            let frame = |app: &mut Desktop, events| {
                ctx.run(
                    egui::RawInput {
                        screen_rect: Some(screen),
                        events,
                        ..Default::default()
                    },
                    |ctx| app.panel(ctx),
                )
            };
            let bounds = |out: &egui::FullOutput, label: &str| {
                out.shapes
                    .iter()
                    .find_map(|s| match &s.shape {
                        egui::Shape::Text(t) if t.galley.text() == label => {
                            let rect = egui::Rect::from_min_size(t.pos, t.galley.size());
                            assert!(
                                screen.contains_rect(rect) && s.clip_rect.contains_rect(rect),
                                "{label}: {rect:?}"
                            );
                            Some(rect)
                        }
                        _ => None,
                    })
                    .unwrap_or_else(|| panic!("missing {label}"))
            };
            let _ = frame(&mut app, vec![]);
            let before = frame(&mut app, vec![]);
            let original = bounds(&before, "一键每日");
            app.home.games = (1..=16).map(|i| format!("长名称示例游戏{i}")).collect();
            let out = frame(&mut app, vec![]);
            assert!(bounds(&out, "16 款").right() < bounds(&out, icon::DOTS_THREE).left());
            assert!(bounds(&out, "16 款").bottom() < bounds(&out, "复制提示词").top());
            let run = bounds(&out, "一键每日");
            assert_eq!(run, original, "selecting games must not shift the actions");
            let copy = bounds(&out, "复制提示词");
            assert!(run.right() < copy.left() && (run.center().y - copy.center().y).abs() < 3.);
            let pos = bounds(&out, target).center();
            let button = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            let _ = frame(&mut app, vec![egui::Event::PointerMoved(pos), button(true)]);
            let _ = frame(&mut app, vec![button(false)]);
            if target == "16 款" {
                assert_eq!(app.home.step, Step::Games);
            } else {
                let _ = frame(&mut app, vec![]);
                let menu = frame(&mut app, vec![]);
                for label in ["查看提示词", "手动配置", "接入与确认"] {
                    bounds(&menu, label);
                }
                assert_eq!(app.home.step, Step::Welcome);
            }
            assert!(app.job.is_none() && !app.home.copied && app.home.channel.is_empty());
        }
    }

    #[test]
    fn copy_without_selecting_a_channel_only_sends_text_to_the_clipboard() {
        for step in [Step::Welcome, Step::Handoff, Step::Environment] {
            let mut app = Desktop::initial();
            app.page = HOME;
            app.session.example_yomori();
            app.home.step = step;
            if step != Step::Welcome {
                app.home.games = vec!["示例游戏".into()];
                app.connection_state = Some(
                    json!({"channels":[{"id":"private-a","name":"private-name","state":"Connected","ready":true,"online":true},{"id":"private-b","state":"Connected","ready":true,"online":true}]}),
                );
            }
            let ctx = egui::Context::default();
            theme_mode(&ctx, false);
            let render = |app: &mut Desktop, events| {
                ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            vec2(340., 460.),
                        )),
                        events,
                        ..Default::default()
                    },
                    |ctx| app.panel(ctx),
                )
            };
            let _ = render(&mut app, vec![]);
            let frame = render(&mut app, vec![]);
            let pos = frame
                .shapes
                .iter()
                .find_map(|s| match &s.shape {
                    egui::Shape::Text(t) if t.galley.text() == "复制提示词" => {
                        Some(t.pos + t.galley.size() * 0.5)
                    }
                    _ => None,
                })
                .expect("copy action visible before any setup");
            let click = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            let _ = render(&mut app, vec![egui::Event::PointerMoved(pos), click(true)]);
            let out = render(&mut app, vec![click(false)]);
            let copied = out
                .platform_output
                .commands
                .iter()
                .find_map(|c| match c {
                    egui::OutputCommand::CopyText(t) => Some(t),
                    _ => None,
                })
                .expect("copied prompt");
            assert_eq!(copied.contains("示例游戏"), step != Step::Welcome);
            assert!(
                copied.contains("daily_update")
                    && copied.contains("是否启用")
                    && copied.contains("一键每日")
                    && copied.contains("自动运行一次完整日常")
                    && copied.contains("不需要 Agent 参与")
                    && !copied.contains("private-")
            );
            assert!(app.job.is_none() && app.home.channel.is_empty() && !app.home.checked);
            assert_eq!(
                app.home.step,
                if step == Step::Environment {
                    Step::Handoff
                } else {
                    step
                }
            );
        }
    }

    #[test]
    fn changing_channels_drops_review_not_games() {
        let mut guide = Guide {
            step: Step::Review,
            games: vec!["示例".into()],
            channel: "a".into(),
            checked: true,
            review: json!({"digest":"stale"}),
            ..Default::default()
        };
        let state = json!({"channels":[{"id":"b","ready":true,"state":"Connected","online":true}]});
        assert!(!guide.selected_ready(&state));
        guide.reset(Step::Environment);
        assert_eq!(guide.games, ["示例"]);
        assert!(guide.review.is_null() && !guide.checked && guide.channel.is_empty());
    }
    #[test]
    fn restore_only_game_names() -> Result<()> {
        let dir = tempfile::tempdir()?;
        fs::create_dir(dir.path().join("local"))?;
        let path = dir.path().join("local/desktop_games.json");
        fs::write(&path, r#"["示例"]"#)?;
        assert_eq!(read_games(dir.path())?, ["示例"]);
        fs::write(&path, r#"{"confirm_input":true}"#)?;
        assert!(read_games(dir.path()).is_err());
        Ok(())
    }
    impl Guide {
        pub(in crate::desktop) fn example(&mut self, screen: &str) {
            self.channel = "ch1".into();
            self.games = vec!["示例游戏".into()];
            self.catalog = json!({"catalog_available":true,"projects":[{"game":"示例游戏","name":"日常小助手","project_id":"demo","presets":["demo:main","demo:power"]}],"installed":[{"project_id":"demo","needs_manual_setup":false,"presets":["demo:main","demo:power"],"preset_details":[{"preset_id":"demo:main","label":"按脚本设置完成已开启的日常和周常，结束后退出游戏。","primary":true},{"preset_id":"demo:power","label":"只消耗体力"}]}]});
            self.step = match screen {
                "games" => {
                    self.games = vec!["原神".into(), "鸣潮".into()];
                    self.directory.example();
                    Step::Games
                }
                "handoff" => {
                    self.copied = true;
                    Step::Handoff
                }
                "plans" => Step::Plans,
                "transfer" => {
                    self.review = json!({"state":"running","pending":true,"channel_id":"ch1","recipe":{"project_id":"demo"},"download_percent":47});
                    Step::Pending
                }
                _ => unreachable!(),
            };
        }
    }
}
