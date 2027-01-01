//! The home screen observes configuration. Only an explicit, reviewed launch hands off input.
use super::*;
use crate::scripts::daily_start::{self, Item};
use std::collections::BTreeSet;

#[derive(Default)]
pub(super) struct Quick {
    reading: Option<Receiver<Result<Vec<Item>>>>,
    checked: Option<Instant>,
    items: Vec<Item>,
    error: Option<String>,
    picked: BTreeSet<String>,
}

impl Quick {
    fn poll(&mut self) {
        let Some(rx) = &self.reading else {
            return;
        };
        let result = match rx.try_recv() {
            Err(mpsc::TryRecvError::Empty) => return,
            Err(_) => Err(anyhow::anyhow!("检查中断，请刷新")),
            Ok(result) => result,
        };
        self.reading = None;
        self.checked = Some(Instant::now());
        self.items.clear();
        self.error = None;
        match result {
            Ok(items) => self.items = items,
            Err(e) => self.error = Some(e.to_string()),
        }
    }
}

impl Guide {
    fn game_key(&self, name: &str) -> String {
        titles::key(self.directory.titles.canonical(name))
    }

    fn matching(&self) -> Vec<&Item> {
        let selected: BTreeSet<_> = self.games.iter().map(|g| self.game_key(g)).collect();
        self.quick
            .items
            .iter()
            .filter(|item| selected.is_empty() || selected.contains(&self.game_key(&item.game)))
            .collect()
    }

    fn open_review(&mut self) {
        // Freeze the displayed list. New inventory must never replace a checkbox target.
        let items = self.matching();
        let ready: Vec<_> = items
            .into_iter()
            .filter(|item| item.blocked.is_none())
            .collect();
        let mut picked = BTreeSet::new();
        if let [only] = ready.as_slice() {
            picked.insert(only.id.clone());
        }
        self.quick.reading = None;
        self.quick.picked = picked;
        self.step = Step::Quick;
    }
}

impl Desktop {
    pub(in crate::desktop) fn daily_running(&self) -> bool {
        let state = self.connection_state.as_ref();
        assistance::queue_banner(state).is_some()
            || state.is_some_and(|v| {
                rows(&v["channels"])
                    .iter()
                    .any(|c| c["running_task"].is_object())
            })
    }

    // Called from the manager update loop, not from layout or offline snapshots.
    pub(in crate::desktop) fn check_daily_if_due(&mut self, ctx: &egui::Context) {
        if !matches!(self.home.step, Step::Welcome | Step::Handoff) || self.job.is_some() {
            return;
        }
        if self.connection_state.is_none() || self.daily_running() {
            self.home.quick = Quick::default();
            return;
        }
        if ctx.input(|i| i.pointer.any_down() || i.pointer.any_released()) {
            return;
        }
        let quick = &mut self.home.quick;
        quick.poll();
        if quick.reading.is_none()
            && quick
                .checked
                .is_none_or(|at| at.elapsed() >= Duration::from_secs(5))
        {
            let (tx, rx) = mpsc::channel();
            quick.reading = Some(rx);
            std::thread::spawn(move || {
                let _ = tx.send(daily_start::check());
            });
        }
        if quick.reading.is_some() {
            ctx.request_repaint_after(Duration::from_millis(180));
        }
    }

    fn daily_status(&self) -> (String, bool) {
        if self.yomori_offline {
            return ("未连接 Yomori".into(), false);
        }
        let quick = &self.home.quick;
        if let Some(reason) = &quick.error {
            return (reason.clone(), false);
        }
        if quick.checked.is_none() || self.connection_state.is_none() {
            return ("正在检查每日配置…".into(), false);
        }
        let items = self.home.matching();
        if items.is_empty() {
            return (
                if self.home.games.is_empty() {
                    "未发现脚本任务"
                } else {
                    "所选游戏未查到匹配任务"
                }
                .into(),
                false,
            );
        }
        let ready = items.iter().filter(|i| i.blocked.is_none()).count();
        if ready == 0 {
            return (items[0].blocked.unwrap_or("待核对").into(), false);
        }
        if !self.full_access {
            return (format!("已绑定 {ready} 项 · 启动需完全访问"), false);
        }
        let games = &self.home.games;
        if !games.is_empty() {
            let keys: BTreeSet<_> = items
                .iter()
                .filter(|t| t.blocked.is_none())
                .map(|t| self.home.game_key(&t.game))
                .collect();
            let matched = games
                .iter()
                .filter(|g| keys.contains(&self.home.game_key(g)))
                .count();
            return (
                format!("已启用 {matched}/{} 款 · {ready} 项待确认", games.len()),
                true,
            );
        }
        (format!("已绑定并启用 {ready} 项"), true)
    }

    pub(super) fn daily_header(&mut self, ui: &mut Ui, running: bool) -> bool {
        let (summary, ready) = if running {
            ("队列运行中".to_owned(), false)
        } else {
            self.daily_status()
        };
        let pal = controls::palette(ui);
        let landing = self.home.is_welcome();
        let large =
            landing && ui.available_width() >= 320. && ui.ctx().screen_rect().height() >= 560.;
        ui.horizontal(|ui| {
            let height = if large {
                88.
            } else if landing {
                56.
            } else {
                surface::ICON
            };
            let width = ui.available_width() - surface::ICON - surface::GAP;
            let (rect, status) = ui.allocate_exact_size(vec2(width, height), egui::Sense::hover());
            let mut left = rect.left_center();
            if large {
                let avatar = self.brand_avatar(ui.ctx()).id();
                let image = egui::Rect::from_min_size(rect.min, vec2(height, height));
                ui.painter().image(
                    avatar,
                    image,
                    egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
                    Color32::WHITE,
                );
                left.x = image.right() + surface::GAP;
            }
            if landing {
                ui.painter().text(
                    left - vec2(0., 13.),
                    egui::Align2::LEFT_CENTER,
                    "游戏日常",
                    egui::FontId::proportional(if large { 26. } else { 22. }),
                    pal.ink,
                );
                left.y += 15.;
            }
            controls::single_line(
                ui,
                left,
                rect.right() - left.x,
                &summary,
                surface::CAPTION,
                if ready { pal.link_blue } else { pal.muted },
            );
            status.on_hover_text(&summary);
            let idle = self.job.is_none() && self.home.quick.reading.is_none();
            if controls::icon_btn(
                ui,
                icon::ARROW_CLOCKWISE,
                "重新检查每日配置",
                idle && !running,
            ) {
                self.home.quick = Quick::default();
                self.last_overview = Instant::now() - Duration::from_secs(5);
            }
        });
        ready
    }

    pub(super) fn daily_actions(&mut self, ui: &mut Ui, running: bool, ready: bool) {
        ui.horizontal(|ui| {
            let width = (ui.available_width() - surface::GAP) * 0.5;
            let run = if running {
                primary(ui, "查看运行进度")
            } else {
                primary(ui, "一键每日")
            };
            let enabled =
                running || (ready && self.home.quick.checked.is_some() && self.job.is_none());
            if ui.add_enabled(enabled, run.sized(width)).clicked() {
                if running {
                    self.page = 0;
                } else {
                    self.home.open_review();
                }
            }
            let copy = if ready || running {
                surface::Button::secondary(ui, "复制提示词")
            } else {
                primary(ui, "复制提示词")
            };
            if ui.add(copy.sized(width)).clicked() {
                self.home.copy_prompt(ui);
            }
        });
    }

    pub(super) fn review_quick(&mut self, ui: &mut Ui) {
        if link(ui, "返回首页") {
            self.home.reset(Step::Welcome);
            return;
        }
        ui.heading("确认每日任务");
        ui.label("只启动所选分身中勾选的任务。请核对分身画面、完整日常和资源消耗，启动后会发送真实输入。");
        if self.daily_running() {
            if link(ui, "查看运行进度") {
                self.page = 0;
            }
            return;
        }
        if self.connection_state.is_none() || !self.full_access {
            caption(ui, "请检查 Yomori 连接和完全访问权限，再返回首页刷新。");
            return;
        }
        let mut groups: BTreeMap<String, Vec<Item>> = BTreeMap::new();
        let matches = self.home.matching();
        let missing: Vec<_> = self
            .home
            .games
            .iter()
            .filter(|g| {
                !matches
                    .iter()
                    .any(|item| self.home.game_key(g) == self.home.game_key(&item.game))
            })
            .cloned()
            .collect();
        if !missing.is_empty() {
            caption(ui, format!("未匹配，不会启动：{}", missing.join("、")));
        }
        for item in matches {
            groups
                .entry(item.channel.clone())
                .or_default()
                .push(item.clone());
        }
        for (ch, items) in groups {
            let online = self.connection_state.as_ref().is_some_and(|s| {
                let mut channels = rows(&s["channels"]).iter().filter(|c| c["id"] == ch);
                s["control_allowed"] == true
                    && channels.next().is_some_and(|c| {
                        assistance::is_channel_ready(c) && c["task_uncertain"] != true
                    })
                    && channels.next().is_none()
            });
            let mut launch = None;
            controls::card(ui, |ui| {
                let name = &items[0].channel_name;
                ui.strong(if name.is_empty() || name == &ch {
                    format!("分身 {ch}")
                } else {
                    format!("{name} · {ch}")
                });
                for item in &items {
                    let mut selected = self.home.quick.picked.contains(&item.id);
                    let text = format!("{} · {}", item.game, item.name);
                    if ui
                        .add_enabled(
                            online && item.blocked.is_none(),
                            egui::Checkbox::new(&mut selected, text),
                        )
                        .changed()
                    {
                        if selected {
                            self.home.quick.picked.insert(item.id.clone());
                        } else {
                            self.home.quick.picked.remove(&item.id);
                        }
                    }
                    let detail = item.blocked.unwrap_or(item.label.as_str());
                    caption(
                        ui,
                        format!(
                            "{} · {}",
                            item.id,
                            if detail.is_empty() {
                                "请核对脚本范围"
                            } else {
                                detail
                            }
                        ),
                    );
                }
                let tasks: Vec<_> = items
                    .iter()
                    .filter(|item| {
                        item.blocked.is_none() && self.home.quick.picked.contains(&item.id)
                    })
                    .cloned()
                    .collect();
                let n = tasks.len();
                let label = if !online {
                    "分身或控制未就绪".into()
                } else {
                    match n {
                        0 => "请选择任务".into(),
                        1..=16 => format!("确认启动（{n} 项）"),
                        _ => "一次最多 16 项".into(),
                    }
                };
                if ui
                    .add_enabled(
                        online && (1..=16).contains(&n) && self.job.is_none(),
                        primary(ui, label).sized(ui.available_width()),
                    )
                    .clicked()
                {
                    launch = Some(tasks);
                }
            });
            if let Some(tasks) = launch {
                self.start_kind(JobKind::DailyStart, false, move || {
                    daily_start::launch_confirmed(&tasks)
                });
                self.message = "正在复核并启动每日…".into();
                break;
            }
        }
    }

    pub(in crate::desktop) fn daily_started(&mut self, result: Result<Value>) {
        self.home.reset(Step::Welcome);
        self.last_overview = Instant::now() - Duration::from_secs(5);
        match result {
            Ok(v) => {
                self.message = format!("已提交 {} 项 · 请核对运行进度", v["submitted"]);
                if self.page == HOME {
                    self.page = 0;
                }
            }
            Err(e) => {
                self.message = e.to_string();
                self.result = Some(format!("{e:#}"));
            }
        }
    }
}

#[cfg(test)]
impl Desktop {
    pub(in crate::desktop) fn daily_example(&mut self, review: bool) {
        self.page = HOME;
        self.session.example_yomori();
        self.full_access = true;
        self.connection_state = Some(
            json!({"control_allowed":true,"queue_running":false,"channels":[{"id":"ch1","state":"Connected","ready":true,"online":true}]}),
        );
        self.home.games = vec!["鸣潮".into()];
        self.home.quick.checked = Some(Instant::now());
        self.home.quick.items = vec![Item::example("daily-01", "鸣潮")];
        if review {
            self.home.open_review();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selection_and_refresh_never_authorize_other_games_or_old_results() {
        let mut app = Desktop::initial();
        app.daily_example(false);
        app.home.directory.titles = titles::Titles::bundled();
        app.home.games = vec!["WuWa".into(), "原神".into()];
        app.home.quick.items.push(Item::example("b", "异环"));
        assert_eq!(app.home.matching().len(), 1);
        assert!(app.daily_status().0.contains("1/2"));
        app.home.quick.items[0].blocked = Some("任务未启用");
        assert_eq!(app.daily_status(), ("任务未启用".into(), false));
        app.home.games.clear();
        app.full_access = false;
        assert!(!app.daily_status().1);
        app.full_access = true;
        assert!(app.daily_status().1);
        let (tx, rx) = mpsc::channel();
        app.home.quick.reading = Some(rx);
        tx.send(Err(anyhow::anyhow!("主控断开"))).unwrap();
        app.home.quick.poll();
        assert!(app.home.quick.items.is_empty() && !app.daily_status().1);
    }

    #[test]
    fn multiple_tasks_require_selection_and_late_inventories_cannot_change_review() {
        let mut app = Desktop::initial();
        app.daily_example(false);
        let mut other = Item::example("b", "鸣潮");
        other.channel = "ch2".into();
        app.home.quick.items.push(other);
        let (tx, rx) = mpsc::channel();
        app.home.quick.reading = Some(rx);
        app.home.open_review();
        assert_eq!(app.home.step, Step::Quick);
        assert!(app.home.quick.picked.is_empty() && tx.send(Ok(vec![])).is_err());
        app.daily_started(Err(anyhow::anyhow!("核对原分身")));
        assert_eq!(app.home.step, Step::Welcome);
        assert!(app.home.quick.checked.is_none() && app.job.is_none());
        assert_eq!(app.home.games, ["鸣潮"]);
    }

    #[test]
    fn home_click_reviews_without_dispatch_and_running_click_only_opens_monitor() {
        for running in [false, true] {
            let mut app = Desktop::initial();
            app.daily_example(false);
            app.connection_state.as_mut().unwrap()["queue_running"] = json!(running);
            let ctx = egui::Context::default();
            theme_mode(&ctx, false);
            let frame = |app: &mut Desktop, events| {
                ctx.run(
                    egui::RawInput {
                        events,
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            vec2(340., 460.),
                        )),
                        ..Default::default()
                    },
                    |ctx| app.panel(ctx),
                )
            };
            let _ = frame(&mut app, vec![]);
            let out = frame(&mut app, vec![]);
            let label = if running {
                "查看运行进度"
            } else {
                "一键每日"
            };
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
            let button = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            let _ = frame(&mut app, vec![egui::Event::PointerMoved(pos), button(true)]);
            let _ = frame(&mut app, vec![button(false)]);
            assert!(app.job.is_none() && !app.home.copied);
            if running {
                assert_eq!(app.page, 0);
            } else {
                assert_eq!(app.home.step, Step::Quick);
                assert!(app.home.quick.picked.contains("daily-01"));
            }
        }
    }
}
