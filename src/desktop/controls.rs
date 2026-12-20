use super::*;
use egui::{Align2, FontId, Rect, Sense, Stroke};

pub(super) const BLUE: Color32 = Color32::from_rgb(37, 94, 193);
pub(super) const BLUE_BG: Color32 = Color32::from_rgb(234, 242, 255);
pub(super) const CANVAS: Color32 = Color32::from_rgb(245, 247, 250);
pub(super) const BORDER: Color32 = Color32::from_rgb(228, 232, 240);
pub(super) const GREEN: Color32 = Color32::from_rgb(21, 128, 68);
pub(super) const GREEN_BG: Color32 = Color32::from_rgb(233, 249, 240);
pub(super) const AMBER: Color32 = Color32::from_rgb(168, 74, 14);
pub(super) const AMBER_BG: Color32 = Color32::from_rgb(255, 243, 230);
pub(super) const DANGER: Color32 = Color32::from_rgb(180, 35, 24);
pub(super) const DANGER_BG: Color32 = Color32::from_rgb(254, 238, 236);
pub(super) const DANGER_HOVER: Color32 = Color32::from_rgb(252, 222, 218);
pub(super) const DANGER_BORDER: Color32 = Color32::from_rgb(243, 198, 193);
const SKY: Color32 = Color32::from_rgb(197, 231, 255);
const MINT: Color32 = Color32::from_rgb(199, 239, 215);
const ROSE: Color32 = Color32::from_rgb(255, 224, 220);

pub(super) fn card(ui: &mut Ui, body: impl FnOnce(&mut Ui)) {
    egui::Frame::new()
        .fill(Color32::WHITE)
        .stroke(Stroke::new(1_f32, BORDER))
        .shadow(egui::epaint::Shadow {
            offset: [0, 2],
            blur: 10,
            spread: 0,
            color: Color32::from_black_alpha(10),
        })
        .corner_radius(16)
        .inner_margin(egui::Margin::symmetric(14, 12))
        .show(ui, body);
}

pub(super) fn pill(ui: &mut Ui, symbol: Option<&str>, text: &str, fill: Color32, ink: Color32) {
    let label = match symbol {
        Some(s) => format!("{s}  {text}"),
        None => text.to_owned(),
    };
    egui::Frame::new()
        .fill(fill)
        .corner_radius(10)
        .inner_margin(egui::Margin::symmetric(9, 3))
        .show(ui, |ui| {
            ui.label(RichText::new(label).size(14.).color(ink));
        });
}

pub(super) fn icon_badge(ui: &mut Ui, symbol: &str, fill: Color32, ink: Color32, tip: &str) {
    let (rect, resp) = ui.allocate_exact_size(vec2(32., 32.), Sense::hover());
    let p = ui.painter();
    p.circle_filled(rect.center(), 15., fill);
    p.text(
        rect.center(),
        Align2::CENTER_CENTER,
        symbol,
        FontId::proportional(18.),
        ink,
    );
    resp.on_hover_text(tip);
}

pub(super) fn icon_btn(ui: &mut Ui, symbol: &str, tip: &str, enabled: bool) -> bool {
    let (rect, resp) = ui.allocate_exact_size(
        vec2(34., 34.),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    let hover = ui.ctx().animate_bool_with_time(
        resp.id.with("hover"),
        enabled && (resp.hovered() || resp.has_focus()),
        0.12,
    );
    if hover > 0.01 {
        ui.painter().rect_filled(
            rect,
            10.,
            Color32::TRANSPARENT.lerp_to_gamma(SURFACE, hover),
        );
    }
    let color = if enabled {
        MUTED.lerp_to_gamma(INK, hover)
    } else {
        Color32::from_gray(185)
    };
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        symbol,
        FontId::proportional(19.),
        color,
    );
    let resp = resp.on_hover_text(tip);
    if enabled {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
            .clicked()
    } else {
        false
    }
}

pub(super) fn action_pill(
    ui: &mut Ui,
    label: impl Into<String>,
    fill: Color32,
    hover_fill: Color32,
    ink: Color32,
    border: Option<Color32>,
    enabled: bool,
) -> egui::Response {
    let text = label.into();
    let id = ui.make_persistent_id(("action-pill", &text));
    let hovered = ui.data(|d| d.get_temp::<bool>(id).unwrap_or(false));
    let t = ui
        .ctx()
        .animate_bool_with_time(id.with("t"), enabled && hovered, 0.12);
    let bg = fill.lerp_to_gamma(hover_fill, t);
    let mut btn = egui::Button::new(RichText::new(text).size(14.5).color(ink))
        .fill(bg)
        .min_size(vec2(66., 34.))
        .corner_radius(17);
    if let Some(stroke_color) = border {
        btn = btn.stroke(Stroke::new(1_f32, stroke_color));
    }
    let resp = ui.add_enabled(enabled, btn);
    let is_hovered = resp.hovered() || resp.has_focus();
    ui.data_mut(|d| d.insert_temp(id, is_hovered));
    if enabled {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    }
}

pub(super) fn glyph(symbol: &'static str) -> egui::Button<'static> {
    egui::Button::new(RichText::new(symbol).size(20.))
        .frame(false)
        .min_size(vec2(32., 32.))
}

pub(super) fn nav_item(ui: &mut Ui, width: f32, symbol: &str, name: &str, active: bool) -> bool {
    let (rect, response) = ui.allocate_exact_size(vec2(width, 46.), Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::SelectableLabel,
            ui.is_enabled(),
            active,
            name,
        )
    });
    let t = ui.ctx().animate_bool_with_time(response.id, active, 0.16);
    let hover = ui.ctx().animate_bool_with_time(
        response.id.with("hover"),
        response.hovered() || response.has_focus(),
        0.12,
    );
    let fill = Color32::WHITE
        .lerp_to_gamma(SURFACE, hover)
        .lerp_to_gamma(Color32::from_rgb(226, 237, 255), t);
    ui.painter().rect_filled(
        Rect::from_center_size(rect.center(), vec2(width.min(88.), 40.)),
        20.,
        fill,
    );
    ui.painter().text(
        rect.center() - vec2(0., t),
        Align2::CENTER_CENTER,
        symbol,
        FontId::proportional(24. + t * 2.),
        MUTED.lerp_to_gamma(BLUE, t),
    );
    response
        .on_hover_text(name)
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}

pub(super) fn toggle(
    ui: &mut Ui,
    title: &str,
    hint: &str,
    value: &mut bool,
    save: impl FnOnce(bool) -> Result<Value>,
) -> Option<Result<Value>> {
    let id = ui.make_persistent_id(("settings-toggle", title));
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 64.), Sense::click());
    let changed = resp
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked();
    let result = changed.then(|| save(!*value));
    if matches!(result, Some(Ok(_))) {
        *value = !*value;
    }
    let p = ui.painter();
    for (text, y, size, color) in [(title, -11., 16., INK), (hint, 12., 14., MUTED)] {
        p.text(
            rect.left_center() + vec2(0., y),
            Align2::LEFT_CENTER,
            text,
            FontId::proportional(size),
            color,
        );
    }
    let center = rect.right_center() - vec2(24., 0.);
    let t = ui.ctx().animate_bool_with_time(id, *value, 0.16);
    let t = t * t * (3. - 2. * t);
    p.rect_filled(
        Rect::from_center_size(center, vec2(48., 28.)),
        14.,
        Color32::from_gray(204).lerp_to_gamma(Color32::from_rgb(53, 181, 93), t),
    );
    p.circle_filled(center + vec2(20. * t - 10., 0.), 11., Color32::WHITE);
    result
}

pub(super) fn section(ui: &mut Ui, title: &str, glyph: &str, body: impl FnOnce(&mut Ui)) {
    let id = ui.make_persistent_id(title);
    let mut open = ui.data(|d| d.get_temp::<bool>(id).unwrap_or(false));
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 44.), Sense::click());
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    if response.clicked() {
        open = !open;
        ui.data_mut(|d| d.insert_temp(id, open));
    }
    let p = ui.painter();
    let hover = ui.ctx().animate_bool_with_time(
        id.with("hover"),
        response.hovered() || response.has_focus(),
        0.12,
    );
    if hover > 0.01 {
        p.rect_filled(
            rect,
            10.,
            Color32::TRANSPARENT.lerp_to_gamma(SURFACE, hover),
        );
    }
    p.text(
        rect.left_center() + vec2(14., 0.),
        Align2::CENTER_CENTER,
        glyph,
        FontId::proportional(20.),
        INK,
    );
    p.text(
        rect.left_center() + vec2(38., 0.),
        Align2::LEFT_CENTER,
        title,
        FontId::proportional(16.),
        INK,
    );
    let t = ui.ctx().animate_bool_with_time(id.with("open"), open, 0.16);
    let center = rect.right_center() - vec2(14., 0.);
    let rotate = egui::emath::Rot2::from_angle(t * std::f32::consts::FRAC_PI_2);
    let points = [vec2(-2., -5.), vec2(3., 0.), vec2(-2., 5.)].map(|v| center + rotate * v);
    p.add(egui::Shape::line(
        points.to_vec(),
        Stroke::new(1.7_f32, MUTED),
    ));
    if open {
        ui.add_space(4.);
        ui.push_id(id, body);
    }
}

pub(super) fn search(ui: &mut Ui, query: &mut String) {
    egui::Frame::new()
        .fill(Color32::WHITE)
        .stroke(Stroke::new(1_f32, BORDER))
        .corner_radius(22)
        .inner_margin(egui::Margin::symmetric(12, 3))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(icon::MAGNIFYING_GLASS).size(20.).color(MUTED));
                let edit = ui.add(
                    egui::TextEdit::singleline(query)
                        .id(egui::Id::new("community-search"))
                        .hint_text("搜索游戏或活动")
                        .frame(false)
                        .desired_width((ui.available_width() - 52.).max(50.)),
                );
                if !query.is_empty()
                    && ui
                        .add(egui::Button::new(icon::X_CIRCLE).frame(false))
                        .on_hover_text("清空搜索")
                        .clicked()
                {
                    query.clear();
                    edit.request_focus();
                }
            });
        });
}

pub(super) fn empty(ui: &mut Ui, symbol: &str, title: &str, hint: &str) {
    ui.vertical_centered(|ui| {
        let compact = ui.ctx().screen_rect().height() < 560.;
        ui.add_space(if compact { 4. } else { 54. });
        let (r, _) =
            ui.allocate_exact_size(vec2(214., if compact { 78. } else { 144. }), Sense::hover());
        let p = ui.painter();
        let k = if compact { 0.62 } else { 1. };
        let pt = |x, y| r.center() + vec2(x, y) * k;
        let line = Stroke::new(1.7_f32, INK);
        if symbol == icon::MAGNIFYING_GLASS {
            p.circle_filled(pt(-9., -9.), 34. * k, SURFACE);
            p.circle_stroke(pt(-9., -9.), 29. * k, line);
            p.line_segment([pt(12., 12.), pt(36., 36.)], Stroke::new(5_f32, INK));
            p.circle_filled(pt(-17., -15.), 8. * k, SKY);
        } else {
            // A miniature desktop with a floating check mark and a signal trace.
            let screen = Rect::from_center_size(pt(0., -1.), vec2(138., 84.) * k);
            p.rect_filled(screen, 12., SKY);
            p.rect_stroke(screen, 12., line, egui::StrokeKind::Inside);
            p.line_segment([pt(-12., 41.), pt(-15., 54.)], line);
            p.line_segment([pt(12., 41.), pt(15., 54.)], line);
            p.line_segment([pt(-93., 54.), pt(93., 54.)], line);
            p.rect_filled(
                Rect::from_center_size(pt(40., -41.), vec2(78., 20.) * k),
                10.,
                MINT,
            );
            p.line_segment([pt(12., -41.), pt(67., -41.)], line);
            p.circle_filled(pt(-63., -35.), 20. * k, ROSE);
            p.text(
                pt(-63., -35.),
                Align2::CENTER_CENTER,
                icon::CHECK,
                FontId::proportional(24. * k),
                INK,
            );
            p.circle_filled(pt(73., 26.), 11. * k, Color32::from_rgb(255, 194, 56));
            p.text(
                pt(0., 3.),
                Align2::CENTER_CENTER,
                symbol,
                FontId::proportional(48. * k),
                INK,
            );
        }
        ui.add_space(if compact { 0. } else { 12. });
        ui.label(RichText::new(title).size(20.).strong());
        caption(ui, hint);
    });
}

pub(super) fn game(row: &Value) -> &str {
    row["game_name"].as_str().unwrap_or("未分类")
}
pub(super) fn activities(rows: &[Value], query: &str) -> Vec<Value> {
    let query = query.trim().to_lowercase();
    let mut result: Vec<_> = rows
        .iter()
        .filter(|r| {
            r["activity_name"].as_str().is_some_and(|name| {
                query.is_empty()
                    || name.to_lowercase().contains(&query)
                    || game(r).to_lowercase().contains(&query)
            })
        })
        .cloned()
        .collect();
    result.sort_by(|a, b| {
        (game(a) == "未分类", game(a))
            .cmp(&(game(b) == "未分类", game(b)))
            .then_with(|| b["start_date"].as_str().cmp(&a["start_date"].as_str()))
            .then_with(|| {
                a["activity_name"]
                    .as_str()
                    .cmp(&b["activity_name"].as_str())
            })
    });
    result
}

#[test]
fn group_search_and_sort() {
    let rows = json!([{"activity_name":"春游","game_name":"ABC","start_date":"2026-04-05"},{"activity_name":"旧包"},{"game_name":"ABC"},{"activity_name":"待定","game_name":"ABC"},{"activity_name":"秋游","game_name":"ABC","start_date":"2026-09-01"},{"activity_name":"夏日","game_name":"XYZ"}]);
    let rows = rows.as_array().unwrap();
    let names = |q| {
        activities(rows, q)
            .into_iter()
            .map(|v| v["activity_name"].clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(names(""), ["秋游", "春游", "待定", "夏日", "旧包"]);
    assert_eq!(names(" abc "), ["秋游", "春游", "待定"]);
    assert_eq!(names("游"), ["秋游", "春游"]);
    assert!(names("无匹配").is_empty());
}

#[test]
fn search_accepts_text_and_clears_with_one_click() {
    let ctx = egui::Context::default();
    super::theme(&ctx);
    let mut query = String::new();
    let mut render = |events| {
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(340., 460.))),
            events,
            ..Default::default()
        };
        let _ = ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| search(ui, &mut query));
        });
        query.clone()
    };
    render(vec![]);
    ctx.memory_mut(|m| m.request_focus(egui::Id::new("community-search")));
    assert_eq!(render(vec![egui::Event::Text("春游".into())]), "春游");
    render(vec![]);
    let pos = egui::pos2(296., 26.);
    let press = |pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    };
    render(vec![egui::Event::PointerMoved(pos), press(true)]);
    assert_eq!(render(vec![press(false)]), "");
}

#[test]
fn settings_switches_are_independent_and_commit_only_on_success() {
    let ctx = egui::Context::default();
    let mut values = [true, false];
    let mut frame = |events, fail: bool| {
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(340., 460.))),
            events,
            ..Default::default()
        };
        let _ = ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                for (value, title) in values.iter_mut().zip(["AI", "Full"]) {
                    let _ = toggle(ui, title, "", value, |v| {
                        anyhow::ensure!(!fail, "write failed");
                        Ok(json!(v))
                    });
                }
            });
        });
        values
    };
    frame(vec![], false);
    for (y, fail, expected) in [
        (105., false, [true, true]),
        (40., true, [true, true]),
        (40., false, [false, true]),
    ] {
        let pos = egui::pos2(300., y);
        let press = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        frame(vec![egui::Event::PointerMoved(pos), press(true)], fail);
        assert_eq!(frame(vec![press(false)], fail), expected);
    }
}
