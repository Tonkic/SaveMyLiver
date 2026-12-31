//! Shared surface hierarchy. Paint depth inside fixed hit boxes, never move the layout.
use super::*;
use egui::{Align2, FontId, Rect, Response, Sense, Stroke, StrokeKind, Widget};

pub(super) const CONTROL: f32 = 40.;
pub(super) const INLINE: f32 = 34.;
pub(super) const ICON: f32 = 32.;
pub(super) const TILE: f32 = 68.;
pub(super) const GAP: f32 = 8.;
pub(super) const HALF_GAP: f32 = GAP * 0.5;
pub(super) const NAV_ITEM: f32 = 44.;
pub(super) const BODY: f32 = 16.;
pub(super) const CAPTION: f32 = 14.;
pub(super) const GLYPH: f32 = 20.;
pub(super) const RADIUS: u8 = 12;

pub(super) fn shadow(pal: Palette, lift: u8) -> egui::epaint::Shadow {
    egui::epaint::Shadow {
        offset: [0, lift as i8],
        blur: lift * 3 + 2,
        spread: 0,
        color: if pal.dark {
            Color32::from_black_alpha(90)
        } else {
            Color32::from_rgba_unmultiplied(35, 56, 98, 22)
        },
    }
}

pub(super) fn card(ui: &Ui, rect: Rect, fill: Color32, active: bool, pressed: bool) {
    let p = ui.painter();
    let pal = controls::palette(ui);
    if !pressed {
        p.add(shadow(pal, 2).as_shape(rect, 16));
    }
    p.rect_filled(rect, 16, fill);
    let edge = if active {
        pal.link_blue
    } else {
        pal.border.gamma_multiply(0.56)
    };
    p.rect_stroke(
        rect,
        16,
        Stroke::new(if active { 1.5_f32 } else { 1_f32 }, edge),
        StrokeKind::Inside,
    );
    if !pressed {
        p.hline(
            rect.left() + 15.0..=rect.right() - 15.0,
            rect.top() + 1.,
            Stroke::new(
                1_f32,
                Color32::from_white_alpha(if pal.dark { 19 } else { 120 }),
            ),
        );
    }
}

// A single soft ramp across the rounded face, rather than a stack of clipped strips.
fn face(p: &egui::Painter, rect: Rect, top: Color32, bottom: Color32) {
    let mut mesh = egui::Mesh::default();
    let radius = (RADIUS as f32 - 1.)
        .min(rect.width() * 0.5)
        .min(rect.height() * 0.5);
    let inner = rect.shrink(radius);
    let corners = [
        inner.right_top(),
        inner.right_bottom(),
        inner.left_bottom(),
        inner.left_top(),
    ];
    mesh.colored_vertex(rect.center(), top.lerp_to_gamma(bottom, 0.5));
    for (i, center) in corners.into_iter().enumerate() {
        for step in 0..=6 {
            let angle = (i as f32 - 1. + step as f32 / 6.) * std::f32::consts::FRAC_PI_2;
            let pos = center + vec2(angle.cos(), angle.sin()) * radius;
            let t = ((pos.y - rect.top()) / rect.height()).clamp(0., 1.);
            mesh.colored_vertex(pos, top.lerp_to_gamma(bottom, t));
        }
    }
    let count = mesh.vertices.len() as u32 - 1;
    for i in 1..=count {
        mesh.add_triangle(0, i, i % count + 1);
    }
    p.add(egui::Shape::mesh(mesh));
}

pub(super) struct Button {
    text: String,
    fill: Color32,
    hover: Color32,
    ink: Color32,
    edge: Color32,
    width: Option<f32>,
    height: f32,
    font: f32,
}

impl Button {
    pub(super) fn new(
        text: impl Into<String>,
        fill: Color32,
        hover: Color32,
        ink: Color32,
        edge: Color32,
    ) -> Self {
        Self {
            text: text.into(),
            fill,
            hover,
            ink,
            edge,
            width: None,
            height: INLINE,
            font: 14.5,
        }
    }
    pub(super) fn primary(ui: &Ui, text: impl Into<String>) -> Self {
        let pal = controls::palette(ui);
        Self::new(
            text,
            pal.apple_blue,
            pal.apple_blue.lerp_to_gamma(Color32::WHITE, 0.09),
            Color32::WHITE,
            pal.apple_blue.lerp_to_gamma(Color32::BLACK, 0.21),
        )
    }
    pub(super) fn secondary(ui: &Ui, text: impl Into<String>) -> Self {
        let pal = controls::palette(ui);
        Self::new(text, pal.card_bg, pal.active_tint, pal.ink, pal.border)
    }
    pub(super) fn sized(mut self, width: f32) -> Self {
        self.width = Some(width);
        self.height = CONTROL;
        self.font = BODY;
        self
    }
    pub(super) fn tool(ui: &Ui, symbol: &str) -> Self {
        let mut button = Self::secondary(ui, symbol).sized(CONTROL);
        button.font = GLYPH;
        button
    }
}

impl Widget for Button {
    fn ui(self, ui: &mut Ui) -> Response {
        let pal = controls::palette(ui);
        let enabled = ui.is_enabled();
        let max_width = self.width.unwrap_or_else(|| ui.available_width().max(64.));
        let pad = if self.width == Some(CONTROL) { 4. } else { 10. };
        let ink = if enabled { self.ink } else { pal.muted };
        let label = ui.painter().layout(
            self.text.clone(),
            FontId::proportional(self.font),
            ink,
            (max_width - 2. * pad).max(16.),
        );
        let width = self
            .width
            .unwrap_or_else(|| (label.size().x + 2. * pad).max(64.).min(max_width));
        let size = vec2(width, self.height.max(label.size().y + 8.));
        let (rect, response) = ui.allocate_exact_size(size, Sense::click());
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, &self.text)
        });
        if ui.is_rect_visible(rect) {
            let p = ui.painter();
            let down = enabled && response.is_pointer_button_down_on();
            let t = ui.ctx().animate_bool_with_time(
                response.id.with("button-hover"),
                enabled && (response.hovered() || response.has_focus()),
                0.12,
            );
            let tint = self.fill.lerp_to_gamma(self.hover, t);
            let mut fg = rect;
            if enabled && rect.width() > 8. {
                let primary = self.ink == Color32::WHITE && self.fill == pal.apple_blue;
                if primary && !down {
                    let mut glow = shadow(pal, 2);
                    glow.color = pal.apple_blue.gamma_multiply(0.15);
                    p.add(glow.as_shape(rect, RADIUS));
                } else if !down && self.width != Some(CONTROL) {
                    p.add(shadow(pal, 1).as_shape(rect, RADIUS));
                }
                let depth = if down {
                    0.
                } else if primary {
                    2.
                } else {
                    1.
                };
                if down {
                    fg.min.y += 2.;
                }
                let base = if down { fg } else { rect };
                p.rect_filled(base, RADIUS, self.edge);
                fg.max.y = rect.bottom() - depth;
                let fill = if down {
                    tint.lerp_to_gamma(Color32::BLACK, 0.09)
                } else {
                    tint
                };
                let shine = if down || !primary { 0. } else { 0.055 };
                face(
                    p,
                    fg.shrink(0.7),
                    fill.lerp_to_gamma(Color32::WHITE, shine),
                    fill.lerp_to_gamma(Color32::BLACK, 0.035),
                );
                p.rect_stroke(
                    fg.shrink(0.7),
                    RADIUS - 1,
                    Stroke::new(
                        1_f32,
                        Color32::from_white_alpha(if down {
                            0
                        } else if pal.dark {
                            18
                        } else {
                            55
                        }),
                    ),
                    StrokeKind::Inside,
                );
                if response.has_focus() {
                    p.rect_stroke(
                        rect.expand(1.),
                        RADIUS,
                        Stroke::new(1.5_f32, pal.link_blue),
                        StrokeKind::Outside,
                    );
                }
            } else {
                p.rect_filled(rect, RADIUS, pal.control_gray);
            }
            p.galley(
                Align2::CENTER_CENTER
                    .anchor_size(fg.center(), label.size())
                    .min,
                label,
                ink,
            );
        }
        if enabled {
            response.on_hover_cursor(egui::CursorIcon::PointingHand)
        } else {
            response
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn toolbar_and_footer_preserve_the_same_hit_box_when_pressed() {
        for dark in [false, true] {
            let ctx = egui::Context::default();
            theme_mode(&ctx, dark);
            let render = |events| {
                let mut boxes = Vec::new();
                let _ = ctx.run(
                    egui::RawInput {
                        events,
                        ..Default::default()
                    },
                    |ctx| {
                        boxes.clear();
                        egui::CentralPanel::default().show(ctx, |ui| {
                            boxes.push(ui.add(Button::tool(ui, icon::FOLDER)).rect);
                            boxes.push(ui.add(Button::primary(ui, "复制提示词").sized(240.)).rect);
                            boxes.push(ui.add(Button::secondary(ui, "手动配置").sized(116.)).rect);
                            boxes.push(
                                ui.add_enabled(false, Button::secondary(ui, "清空").sized(116.))
                                    .rect,
                            );
                        });
                    },
                );
                boxes
            };
            let before = render(vec![]);
            assert!(before.iter().all(|r| r.height() == CONTROL));
            assert_eq!(before[2].width(), before[3].width());
            let pos = before[1].center();
            let pressed = render(vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ]);
            assert_eq!(before, pressed);
        }
    }
}
