//! Goal-first landing page. The illustration scales with the viewport, not the DPI.
use super::*;
use egui::{Rect, Shape, Stroke};

fn handheld(ui: &mut Ui, height: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(height * 1.42, height), egui::Sense::hover());
    let p = ui.painter();
    let pal = controls::palette(ui);
    let s = height / 160.;
    let at = |x, y| rect.center() + vec2(x, y) * s;
    let rgb = Color32::from_rgb;
    let blue = if pal.dark {
        rgb(117, 168, 255)
    } else {
        rgb(61, 94, 215)
    };
    let mint = rgb(65, 207, 170);
    let ink = rgb(45, 66, 142);
    let rim = Stroke::new(2.6 * s, ink);
    p.circle_filled(at(-11., -5.), 72. * s, pal.active_tint);
    p.circle_filled(at(46., 15.), 51. * s, pal.green_bg);
    let panel = |x, y, w, h, r: f32, color| {
        let rect = Rect::from_center_size(at(x, y), vec2(w, h) * s);
        p.rect_filled(rect, r * s, color);
        p.rect_stroke(rect, r * s, rim, egui::StrokeKind::Inside);
    };
    panel(-3., 9., 162., 94., 24., blue);
    panel(-3., 3., 162., 94., 24., rgb(230, 235, 255));
    panel(-3., -1., 94., 68., 14., rgb(55, 83, 187));
    for x in [-17., 11.] {
        p.line_segment(
            [at(x, -10.), at(x, -4.)],
            Stroke::new(5. * s, Color32::WHITE),
        );
    }
    p.add(Shape::line(
        (0..=16)
            .map(|i| {
                let x = i as f32 - 8.;
                at(x * 1.6 - 3., 14. - 0.088 * x * x)
            })
            .collect(),
        Stroke::new(3.8 * s, Color32::WHITE),
    ));
    for axis in [vec2(1., 0.), vec2(0., 1.)] {
        let mid = at(-66., 1.);
        p.line_segment(
            [mid - axis * (7. * s), mid + axis * (7. * s)],
            Stroke::new(5. * s, ink),
        );
    }
    for (x, y, color) in [(55., 7., mint), (66., -4., rgb(255, 172, 95))] {
        p.circle_filled(at(x, y), 5. * s, color);
        p.circle_stroke(at(x, y), 5. * s, Stroke::new(1.6 * s, ink));
    }
    p.circle_filled(at(58., -39.), 23. * s, pal.nav_bg);
    p.circle_filled(at(58., -39.), 19. * s, rgb(19, 166, 130));
    p.add(Shape::line(
        vec![at(49., -39.), at(56., -32.), at(68., -46.)],
        Stroke::new(4. * s, Color32::WHITE),
    ));
    for (x, y, r, c) in [
        (-85., -45., 9., blue),
        (89., 39., 8., mint),
        (-55., -62., 5., mint),
    ] {
        for sign in [-1., 1.] {
            p.add(Shape::convex_polygon(
                vec![
                    at(x - r * 0.65, y),
                    at(x, y + sign * r),
                    at(x + r * 0.65, y),
                ],
                c,
                Stroke::NONE,
            ));
        }
    }
}

pub(super) fn primary_action(ui: &mut Ui, text: &str) -> bool {
    let pal = controls::palette(ui);
    let button = egui::Button::new(RichText::new(text).size(17.).strong().color(Color32::WHITE))
        .fill(pal.apple_blue)
        .stroke(Stroke::NONE)
        .corner_radius(24);
    ui.add_sized([ui.available_width().min(380.), 46.], button)
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}

pub(super) fn link(ui: &mut Ui, text: &str) -> bool {
    let label = RichText::new(text)
        .size(15.)
        .color(controls::palette(ui).link_blue);
    ui.add(
        egui::Button::new(label)
            .frame(false)
            .min_size(vec2(32., 34.)),
    )
    .on_hover_cursor(egui::CursorIcon::PointingHand)
    .clicked()
}

impl Desktop {
    pub(super) fn welcome(&mut self, ui: &mut Ui) {
        let pal = controls::palette(ui);
        let state = self.connection_state.as_ref();
        let running = assistance::queue_banner(state).is_some()
            || state.is_some_and(|v| {
                rows(&v["channels"])
                    .iter()
                    .any(|c| c["running_task"].is_object())
            });
        let resume = !self.home.games.is_empty();
        let (title, subtitle, action) = if running {
            (
                "日常正在运行",
                "到监控页查看进度或停止任务。",
                "查看运行进度",
            )
        } else if resume {
            (
                "接着配置日常吧",
                "已保留你的游戏选择，继续前会重新检查。",
                "继续配置",
            )
        } else {
            (
                "把游戏日常交给我",
                "游戏在独立桌面运行，不占用你的键鼠。",
                "一键配置每日任务",
            )
        };
        let height = ui.available_height();
        let art = ((height - 192.) * 0.56).clamp(84., 182.);
        ui.vertical_centered(|ui| {
            ui.spacing_mut().item_spacing.y = 4.;
            ui.add_space(((height - art - 195.) * 0.35).max(0.));
            handheld(ui, art);
            ui.add_space(6.);
            ui.label(RichText::new(title).strong().size(24.).color(pal.ink));
            caption(ui, subtitle);
            ui.add_space((ui.available_height() - 124.).clamp(6., 135.));
            if primary_action(ui, action) {
                if running {
                    self.page = 0;
                } else {
                    self.home.step = if resume {
                        Step::Environment
                    } else {
                        Step::Games
                    };
                }
            }
            if link(ui, "探索限时活动") {
                self.mine = false;
                self.filter.clear();
                self.page = 1;
            }
            let status = match state {
                Some(v)
                    if rows(&v["channels"])
                        .iter()
                        .any(assistance::is_channel_ready) =>
                {
                    "运行环境 · 分身已连接"
                }
                Some(_) => "运行环境 · 待连接分身",
                None if self.yomori_offline => "运行环境 · 待配置",
                None => "运行环境 · 检测中",
            };
            if link(ui, status) {
                self.home.step = Step::Environment;
            }
        });
    }

    pub(super) fn pick_games(&mut self, ui: &mut Ui) {
        ui.heading("想自动化哪些游戏？");
        caption(ui, "可多选，按顺序配置。实际方案以分身中的脚本为准。");
        ui.add_space(8.);
        let mut names = std::collections::BTreeSet::new();
        for row in self.guides.iter().chain(&self.rows).chain(&self.online) {
            if let Some(name) = row["game_name"]
                .as_str()
                .map(str::trim)
                .filter(|s| valid_game(s))
            {
                names.insert(name.to_owned());
            }
        }
        let mut games = self.home.games.clone();
        let query = &mut self.home.query;
        let response = ui.add(
            egui::TextEdit::singleline(query)
                .hint_text("搜索或输入游戏名")
                .char_limit(64)
                .desired_width(f32::INFINITY)
                .margin(egui::Margin::same(10)),
        );
        let entered = response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        let text = query.trim().to_owned();
        if valid_game(&text)
            && !games.contains(&text)
            && games.len() < 16
            && (entered || link(ui, "添加输入的游戏"))
        {
            games.push(text);
            query.clear();
        }
        let filter = query.trim().to_lowercase();
        let mut options = games.clone();
        options.extend(
            names
                .into_iter()
                .filter(|n| !games.contains(n) && n.to_lowercase().contains(&filter))
                .take(12),
        );
        ui.add_space(6.);
        for name in options {
            let mut selected = games.contains(&name);
            let before = selected;
            ui.add_enabled_ui(selected || games.len() < 16, |ui| {
                ui.spacing_mut().interact_size.y = 36.;
                ui.checkbox(&mut selected, RichText::new(&name).size(16.));
            });
            if selected != before {
                if selected {
                    games.push(name);
                } else {
                    games.retain(|s| s != &name);
                }
            }
        }
        if self.home.games != games {
            self.home.games = games;
            self.home.save();
        }
        ui.add_space(12.);
        ui.add_enabled_ui(!self.home.games.is_empty(), |ui| {
            if primary_action(ui, "下一步 · 准备分身") {
                self.home.step = Step::Environment;
            }
        });
    }
}
