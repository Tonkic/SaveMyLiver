use super::*;
use egui::{Align2, FontId, Rect, Sense, Stroke};

#[derive(Clone, Copy)]
pub(super) struct Palette {
    pub dark: bool,
    /// Apple Grouped Canvas `#f2f2f7` (light) / True Black `#000000` (dark)
    pub canvas: Color32,
    /// Elevated White Card `#ffffff` (light) / `#1c1c1e` (dark)
    pub card_bg: Color32,
    /// Header & Tab Bar `#ffffff` (light) / `#161618` (dark)
    pub nav_bg: Color32,
    /// Inset surface & subtle wash `#f2f2f7` (light) / `#2c2c2e` (dark)
    pub surface: Color32,
    /// System Gray 5 `#e5e5ea` (light) / `#3a3a3c` (dark)
    pub control_gray: Color32,
    /// Soft Apple Blue active pill tint `#e8f2ff` (light) / `#142a44` (dark)
    pub active_tint: Color32,
    /// Crisp 1px Hairline `#e0e0e6` (light) / `#38383a` (dark)
    pub border: Color32,
    /// Steel `#8e8e93` — secondary outlined controls & input edge
    pub steel: Color32,
    /// Primary Ink `#1d1d1f` (light) / `#f5f5f7` (dark)
    pub ink: Color32,
    /// Secondary Label `#6e6e73` (light) / `#98989d` (dark)
    pub muted: Color32,
    /// Link Blue `#0066cc` (light) / `#2997ff` (dark)
    pub link_blue: Color32,
    /// Apple Primary Blue `#0071e3`
    pub apple_blue: Color32,
    /// Launch Orange `#b64400` (light) / `#ff9f0a` (dark)
    pub launch_orange: Color32,
    pub orange_bg: Color32,
    pub green: Color32,
    pub green_bg: Color32,
    pub danger: Color32,
    pub danger_bg: Color32,
    pub danger_hover: Color32,
    pub danger_border: Color32,
    pub switch_off: Color32,
    pub switch_on: Color32,
}

impl Palette {
    pub(super) const fn light() -> Self {
        Self {
            dark: false,
            canvas: Color32::from_rgb(242, 242, 247),
            card_bg: Color32::WHITE,
            nav_bg: Color32::WHITE,
            surface: Color32::from_rgb(242, 242, 247),
            control_gray: Color32::from_rgb(229, 229, 234),
            active_tint: Color32::from_rgb(232, 242, 255),
            border: Color32::from_rgb(224, 224, 230),
            steel: Color32::from_rgb(142, 142, 147),
            ink: Color32::from_rgb(29, 29, 31),
            muted: Color32::from_rgb(110, 110, 115),
            link_blue: Color32::from_rgb(0, 102, 204),
            apple_blue: Color32::from_rgb(0, 113, 227),
            launch_orange: Color32::from_rgb(182, 68, 0),
            orange_bg: Color32::from_rgb(255, 243, 230),
            green: Color32::from_rgb(24, 134, 62),
            green_bg: Color32::from_rgb(232, 247, 237),
            danger: Color32::from_rgb(215, 0, 21),
            danger_bg: Color32::from_rgb(255, 241, 241),
            danger_hover: Color32::from_rgb(255, 228, 228),
            danger_border: Color32::from_rgb(245, 194, 194),
            switch_off: Color32::from_rgb(220, 220, 226),
            switch_on: Color32::from_rgb(0, 113, 227),
        }
    }

    pub(super) const fn dark() -> Self {
        Self {
            dark: true,
            canvas: Color32::from_rgb(0, 0, 0),
            card_bg: Color32::from_rgb(28, 28, 30),
            nav_bg: Color32::from_rgb(22, 22, 24),
            surface: Color32::from_rgb(44, 44, 46),
            control_gray: Color32::from_rgb(58, 58, 60),
            active_tint: Color32::from_rgb(20, 42, 68),
            border: Color32::from_rgb(56, 56, 58),
            steel: Color32::from_rgb(142, 142, 147),
            ink: Color32::from_rgb(245, 245, 247),
            muted: Color32::from_rgb(152, 152, 157),
            link_blue: Color32::from_rgb(41, 151, 255),
            apple_blue: Color32::from_rgb(0, 113, 227),
            launch_orange: Color32::from_rgb(255, 159, 10),
            orange_bg: Color32::from_rgb(54, 34, 14),
            green: Color32::from_rgb(48, 209, 88),
            green_bg: Color32::from_rgb(20, 46, 28),
            danger: Color32::from_rgb(255, 69, 58),
            danger_bg: Color32::from_rgb(52, 22, 22),
            danger_hover: Color32::from_rgb(72, 28, 28),
            danger_border: Color32::from_rgb(112, 42, 42),
            switch_off: Color32::from_rgb(58, 58, 60),
            switch_on: Color32::from_rgb(0, 113, 227),
        }
    }

    pub(super) const fn for_mode(dark: bool) -> Self {
        if dark { Self::dark() } else { Self::light() }
    }
}

pub(super) fn palette(ui: &Ui) -> Palette {
    Palette::for_mode(ui.visuals().dark_mode)
}

pub(super) fn dark_mode_enabled() -> Result<bool> {
    dark_mode_in(&packs::home()?)
}

fn dark_mode_in(root: &std::path::Path) -> Result<bool> {
    let dir = root.join("local");
    if !dir.try_exists()? {
        return Ok(false);
    }
    anyhow::ensure!(packs::plain(&dir)?.is_dir(), "invalid settings folder");
    let path = dir.join("desktop_theme.json");
    if !path.try_exists()? {
        return Ok(false);
    }
    let meta = packs::plain(&path)?;
    anyhow::ensure!(
        meta.is_file() && meta.len() < 64,
        "invalid desktop theme setting"
    );
    Ok(serde_json::from_slice(&fs::read(path)?)?)
}

pub(super) fn configure_dark_mode(dark: bool) -> Result<Value> {
    configure_dark_mode_in(&packs::home()?, dark)
}

fn configure_dark_mode_in(root: &std::path::Path, dark: bool) -> Result<Value> {
    let dir = root.join("local");
    fs::create_dir_all(&dir)?;
    anyhow::ensure!(packs::plain(&dir)?.is_dir(), "invalid settings folder");
    plugins::atomic(&dir.join("desktop_theme.json"), &serde_json::to_vec(&dark)?)?;
    Ok(json!({ "dark_mode": dark }))
}

const SKY: Color32 = Color32::from_rgb(227, 240, 255);
const MINT: Color32 = Color32::from_rgb(227, 246, 234);
const ROSE: Color32 = Color32::from_rgb(255, 235, 235);

/// Crisp flat card with 1px hairline separation and tight balanced margins.
pub(super) fn card(ui: &mut Ui, body: impl FnOnce(&mut Ui)) {
    let pal = palette(ui);
    egui::Frame::new()
        .fill(pal.card_bg)
        .stroke(Stroke::new(1_f32, pal.border))
        .corner_radius(16)
        .inner_margin(egui::Margin::symmetric(16, 12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            body(ui);
        });
}

/// Compact 1px hairline divider without egui's oversized separator padding.
pub(super) fn hairline(ui: &mut Ui) {
    let pal = palette(ui);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.), Sense::hover());
    ui.painter().hline(
        rect.x_range(),
        rect.center().y,
        Stroke::new(1_f32, pal.border),
    );
}

/// Game titles are the primary landmarks in the community and script lists.
pub(super) fn game_heading(ui: &mut Ui, name: &str) {
    let pal = palette(ui);
    ui.add_space(8.);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 9.;
        let (badge, _) = ui.allocate_exact_size(vec2(32., 32.), Sense::hover());
        let (glyph, fill, ink) = if name == "未分类" {
            (icon::FOLDER, pal.control_gray, pal.muted)
        } else {
            (icon::GAME_CONTROLLER, pal.active_tint, pal.link_blue)
        };
        ui.painter().rect_filled(badge, 10., fill);
        ui.painter().text(
            badge.center(),
            Align2::CENTER_CENTER,
            glyph,
            FontId::proportional(22.),
            ink,
        );
        let title = RichText::new(name).size(20.).strong().color(pal.ink);
        ui.add(egui::Label::new(title).truncate())
            .on_hover_text(name);
    });
    ui.add_space(2.);
}

/// Compact section heading for Monitor and Settings.
pub(super) fn group_heading(ui: &mut Ui, text: &str) {
    let pal = palette(ui);
    ui.horizontal(|ui| {
        ui.add_space(4.);
        ui.label(RichText::new(text).size(12.5).strong().color(pal.muted));
    });
}

/// Strictly left-aligned truncated label inside a bounded horizontal slot (never centered!).
pub(super) fn left_label(ui: &mut Ui, width: f32, height: f32, text: RichText) -> egui::Response {
    ui.allocate_ui_with_layout(
        vec2(width, height),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| ui.add(egui::Label::new(text).truncate()),
    )
    .inner
}

/// Compact status chip with dot + label (always 22px tall, immune to parent RTL layout).
pub(super) fn status_chip(ui: &mut Ui, bg: Color32, fg: Color32, text: &str) {
    let font = FontId::proportional(12.5);
    let galley = ui.painter().layout_no_wrap(text.to_owned(), font, fg);
    let width = galley.size().x + 26.;
    let (rect, _) = ui.allocate_exact_size(vec2(width, 22.), Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, 11., bg);
    p.circle_filled(rect.left_center() + vec2(10., 0.), 3.2, fg);
    p.galley(
        egui::pos2(rect.left() + 18., rect.center().y - galley.size().y * 0.5),
        galley,
        fg,
    );
}

/// Symmetrical Apple-style segmented control (50% / 50%).
pub(super) fn segmented(ui: &mut Ui, right_active: bool, left: &str, right: &str) -> Option<bool> {
    let pal = palette(ui);
    let width = ui.available_width();
    let (outer, _) = ui.allocate_exact_size(vec2(width, 34.), Sense::hover());
    ui.painter().rect_filled(outer, 10., pal.control_gray);
    let half = (width - 6.) * 0.5;
    let mut clicked = None;
    for (idx, (label, is_right)) in [(left, false), (right, true)].into_iter().enumerate() {
        let min_x = outer.left() + 3. + idx as f32 * half;
        let tab = Rect::from_min_size(egui::pos2(min_x, outer.top() + 3.), vec2(half, 28.));
        let resp = ui.interact(tab, ui.id().with(("seg", idx)), Sense::click());
        let active = right_active == is_right;
        if active {
            ui.painter().rect_filled(tab, 8., pal.card_bg);
            ui.painter().rect_stroke(
                tab,
                8.,
                Stroke::new(1_f32, pal.border),
                egui::StrokeKind::Inside,
            );
        }
        ui.painter().text(
            tab.center(),
            Align2::CENTER_CENTER,
            label,
            FontId::proportional(14.),
            if active { pal.ink } else { pal.muted },
        );
        if resp
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .clicked()
        {
            clicked = Some(is_right);
        }
    }
    clicked
}

/// Compact Apple-style disclosure row replacing raw egui CollapsingHeader.
pub(super) fn disclosure(
    ui: &mut Ui,
    id_salt: impl std::hash::Hash,
    title: &str,
    trailing: Option<&str>,
    body: impl FnOnce(&mut Ui),
) {
    let pal = palette(ui);
    let id = ui.make_persistent_id(("disclosure", id_salt));
    let mut open = ui.data(|d| d.get_temp::<bool>(id).unwrap_or(false));
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 32.), Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    if resp.clicked() {
        open = !open;
        ui.data_mut(|d| d.insert_temp(id, open));
    }
    let hover =
        ui.ctx()
            .animate_bool_with_time(id.with("hover"), resp.hovered() || resp.has_focus(), 0.12);
    let p = ui.painter();
    if hover > 0.01 {
        p.rect_filled(
            rect,
            8.,
            Color32::TRANSPARENT.lerp_to_gamma(pal.surface, hover),
        );
    }
    let t = ui.ctx().animate_bool_with_time(id.with("open"), open, 0.16);
    let center = rect.left_center() + vec2(8., 0.);
    let rotate = egui::emath::Rot2::from_angle(t * std::f32::consts::FRAC_PI_2);
    let pts = [vec2(-2., -4.5), vec2(2.5, 0.), vec2(-2., 4.5)].map(|v| center + rotate * v);
    p.add(egui::Shape::line(
        pts.to_vec(),
        Stroke::new(1.5_f32, pal.muted),
    ));
    let right_reserve = if trailing.is_some() { 96. } else { 8. };
    let clip = p.with_clip_rect(Rect::from_min_max(
        rect.min + vec2(18., 0.),
        egui::pos2(
            (rect.right() - right_reserve).max(rect.left() + 40.),
            rect.bottom(),
        ),
    ));
    clip.text(
        rect.left_center() + vec2(20., 0.),
        Align2::LEFT_CENTER,
        title,
        FontId::proportional(13.5),
        pal.ink,
    );
    if let Some(meta) = trailing {
        p.text(
            rect.right_center() - vec2(6., 0.),
            Align2::RIGHT_CENTER,
            meta,
            FontId::proportional(12.5),
            pal.muted,
        );
    }
    if open {
        egui::Frame::new()
            .fill(pal.surface)
            .corner_radius(10)
            .inner_margin(egui::Margin::symmetric(10, 8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 4.;
                ui.push_id(id, body);
            });
    }
}

/// Outlined Apple secondary pill (`transparent` fill, 1px border, full pill radius).
pub(super) fn outlined_pill(
    ui: &mut Ui,
    label: impl Into<String>,
    accent: bool,
    enabled: bool,
) -> egui::Response {
    let pal = palette(ui);
    let color = if accent { pal.link_blue } else { pal.ink };
    let edge = if accent { pal.link_blue } else { pal.steel };
    let text = label.into();
    let id = ui.make_persistent_id(("outlined-pill", &text));
    let hovered = ui.data(|d| d.get_temp::<bool>(id).unwrap_or(false));
    let t = ui
        .ctx()
        .animate_bool_with_time(id.with("t"), enabled && hovered, 0.12);
    let bg = Color32::TRANSPARENT.lerp_to_gamma(pal.surface, t);
    let btn = egui::Button::new(RichText::new(text).size(13.5).color(color))
        .fill(bg)
        .stroke(Stroke::new(1_f32, edge))
        .min_size(vec2(64., 32.))
        .corner_radius(255);
    let resp = ui.add_enabled(enabled, btn);
    let is_hovered = resp.hovered() || resp.has_focus();
    ui.data_mut(|d| d.insert_temp(id, is_hovered));
    if enabled {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    }
}

pub(super) fn pill(ui: &mut Ui, symbol: Option<&str>, text: &str, fill: Color32, ink: Color32) {
    let label = match symbol {
        Some(s) => format!("{s}  {text}"),
        None => text.to_owned(),
    };
    egui::Frame::new()
        .fill(fill)
        .corner_radius(255)
        .inner_margin(egui::Margin::symmetric(10, 3))
        .show(ui, |ui| {
            ui.label(RichText::new(label).size(13.).color(ink));
        });
}

pub(super) fn icon_btn(ui: &mut Ui, symbol: &str, tip: &str, enabled: bool) -> bool {
    let pal = palette(ui);
    let (rect, resp) = ui.allocate_exact_size(
        vec2(32., 32.),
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
            16.,
            Color32::TRANSPARENT.lerp_to_gamma(pal.control_gray, hover),
        );
    }
    let color = if enabled {
        pal.muted.lerp_to_gamma(pal.ink, hover)
    } else {
        pal.muted.linear_multiply(0.45)
    };
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        symbol,
        FontId::proportional(18.),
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
    let pal = palette(ui);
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
    let fill = pal
        .nav_bg
        .lerp_to_gamma(pal.surface, hover)
        .lerp_to_gamma(pal.active_tint, t);
    let pill_rect = Rect::from_center_size(rect.center(), vec2(width.min(112.), 40.));
    ui.painter().rect_filled(pill_rect, 14., fill);
    let color = pal
        .muted
        .lerp_to_gamma(pal.ink, hover)
        .lerp_to_gamma(pal.apple_blue, t);
    ui.painter().text(
        rect.center() + vec2(0., -8.),
        Align2::CENTER_CENTER,
        symbol,
        FontId::proportional(17.5 + t * 0.5),
        color,
    );
    ui.painter().text(
        rect.center() + vec2(0., 10.),
        Align2::CENTER_CENTER,
        name,
        FontId::proportional(12.),
        color,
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
    let pal = palette(ui);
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
    for (text, y, size, color) in [(title, -11., 16., pal.ink), (hint, 12., 14., pal.muted)] {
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
        pal.switch_off.lerp_to_gamma(pal.switch_on, t),
    );
    p.circle_filled(center + vec2(20. * t - 10., 0.), 11., Color32::WHITE);
    result
}

pub(super) fn section(ui: &mut Ui, title: &str, glyph: &str, body: impl FnOnce(&mut Ui)) {
    let pal = palette(ui);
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
            Color32::TRANSPARENT.lerp_to_gamma(pal.surface, hover),
        );
    }
    p.text(
        rect.left_center() + vec2(14., 0.),
        Align2::CENTER_CENTER,
        glyph,
        FontId::proportional(20.),
        pal.ink,
    );
    p.text(
        rect.left_center() + vec2(38., 0.),
        Align2::LEFT_CENTER,
        title,
        FontId::proportional(16.),
        pal.ink,
    );
    let t = ui.ctx().animate_bool_with_time(id.with("open"), open, 0.16);
    let center = rect.right_center() - vec2(14., 0.);
    let rotate = egui::emath::Rot2::from_angle(t * std::f32::consts::FRAC_PI_2);
    let points = [vec2(-2., -5.), vec2(3., 0.), vec2(-2., 5.)].map(|v| center + rotate * v);
    p.add(egui::Shape::line(
        points.to_vec(),
        Stroke::new(1.7_f32, pal.muted),
    ));
    if open {
        ui.add_space(4.);
        ui.push_id(id, body);
    }
}

pub(super) fn search(ui: &mut Ui, query: &mut String) {
    let pal = palette(ui);
    egui::Frame::new()
        .fill(pal.card_bg)
        .stroke(Stroke::new(1_f32, pal.border))
        .corner_radius(255)
        .inner_margin(egui::Margin::symmetric(14, 5))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(icon::MAGNIFYING_GLASS)
                        .size(18.)
                        .color(pal.muted),
                );
                let edit = ui.add(
                    egui::TextEdit::singleline(query)
                        .id(egui::Id::new("community-search"))
                        .hint_text("搜索游戏或活动…")
                        .frame(false)
                        .desired_width((ui.available_width() - 40.).max(50.)),
                );
                if !query.is_empty()
                    && ui
                        .add(
                            egui::Button::new(icon::X_CIRCLE)
                                .frame(false)
                                .min_size(vec2(32., 28.)),
                        )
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
    let pal = palette(ui);
    ui.vertical_centered(|ui| {
        let compact = ui.ctx().screen_rect().height() < 560.;
        ui.add_space(if compact { 4. } else { 44. });
        let (r, _) =
            ui.allocate_exact_size(vec2(214., if compact { 78. } else { 144. }), Sense::hover());
        let p = ui.painter();
        let k = if compact { 0.62 } else { 1. };
        let pt = |x, y| r.center() + vec2(x, y) * k;
        let line = Stroke::new(1.7_f32, pal.ink);
        let sky = if pal.dark { pal.surface } else { SKY };
        let mint = if pal.dark { pal.green_bg } else { MINT };
        let rose = if pal.dark { pal.danger_bg } else { ROSE };
        if symbol == icon::MAGNIFYING_GLASS {
            p.circle_filled(pt(-9., -9.), 34. * k, pal.surface);
            p.circle_stroke(pt(-9., -9.), 29. * k, line);
            p.line_segment([pt(12., 12.), pt(36., 36.)], Stroke::new(5_f32, pal.ink));
            p.circle_filled(pt(-17., -15.), 8. * k, sky);
        } else {
            // A miniature desktop with a floating check mark and a signal trace.
            let screen = Rect::from_center_size(pt(0., -1.), vec2(138., 84.) * k);
            p.rect_filled(screen, 12., sky);
            p.rect_stroke(screen, 12., line, egui::StrokeKind::Inside);
            p.line_segment([pt(-12., 41.), pt(-15., 54.)], line);
            p.line_segment([pt(12., 41.), pt(15., 54.)], line);
            p.line_segment([pt(-93., 54.), pt(93., 54.)], line);
            p.rect_filled(
                Rect::from_center_size(pt(40., -41.), vec2(78., 20.) * k),
                10.,
                mint,
            );
            p.line_segment([pt(12., -41.), pt(67., -41.)], line);
            p.circle_filled(pt(-63., -35.), 20. * k, rose);
            p.text(
                pt(-63., -35.),
                Align2::CENTER_CENTER,
                icon::CHECK,
                FontId::proportional(24. * k),
                pal.ink,
            );
            p.circle_filled(pt(73., 26.), 11. * k, Color32::from_rgb(255, 194, 56));
            p.text(
                pt(0., 3.),
                Align2::CENTER_CENTER,
                symbol,
                FontId::proportional(48. * k),
                pal.ink,
            );
        }
        ui.add_space(if compact { 0. } else { 12. });
        ui.label(RichText::new(title).size(20.).strong().color(pal.ink));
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
fn game_headings_fit_small_windows() {
    let ctx = egui::Context::default();
    super::theme(&ctx);
    for size in [vec2(340., 460.), vec2(420., 680.)] {
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, size)),
            ..Default::default()
        };
        let _ = ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let width = ui.available_width();
                game_heading(ui, &"Long game name ".repeat(3));
                game_heading(ui, "未分类");
                assert!(ui.min_rect().width() <= width + 1.);
            });
        });
    }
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

#[test]
fn desktop_theme_defaults_light_and_persists_atomically() {
    let dir = tempfile::tempdir().unwrap();
    assert!(!dark_mode_in(dir.path()).unwrap());
    configure_dark_mode_in(dir.path(), true).unwrap();
    assert!(dark_mode_in(dir.path()).unwrap());
    configure_dark_mode_in(dir.path(), false).unwrap();
    assert!(!dark_mode_in(dir.path()).unwrap());
}
