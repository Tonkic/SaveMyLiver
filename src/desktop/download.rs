// From Uiverse.io by vinodjangid07 - https://uiverse.io/vinodjangid07/wonderful-squid-57
// MIT License, Copyright (c) vinodjangid07 (Vinod Jangid)
use eframe::egui::{self, Align2, Color32, FontId, Rect, Sense, Shape, Stroke, Ui, vec2};

// CSS cubic-bezier: elapsed time is the x coordinate, not the curve parameter.
fn ease(x: f32, a: f32, b: f32, c: f32, d: f32) -> f32 {
    if x <= 0. || x >= 1. {
        return x.clamp(0., 1.);
    }
    let curve = |t: f32, p: f32, q: f32| 3. * t * (1. - t) * ((1. - t) * p + t * q) + t * t * t;
    let (mut lo, mut hi) = (0., 1.);
    for _ in 0..12 {
        let t = (lo + hi) * 0.5;
        if curve(t, a, c) < x {
            lo = t;
        } else {
            hi = t;
        }
    }
    curve((lo + hi) * 0.5, b, d)
}

pub(super) fn button(ui: &mut Ui, action: &str) -> bool {
    let (rect, response) = ui.allocate_exact_size(vec2(50., 50.), Sense::click());
    let label = format!("下载并{action}");
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), &label)
    });
    let active = response.hovered() || response.has_focus();
    let id = ui.id().with("download");
    let tween = |key, duration| {
        ease(
            ui.ctx()
                .animate_bool_with_time(id.with(key), active, duration),
            0.25,
            0.1,
            0.25,
            1.,
        )
    };
    let bg = tween("bg", 0.3);
    let tip = tween("tip", if active { 0.3 } else { 0.2 });
    let slide = if active {
        let now = ui.input(|i| i.time);
        let start = ui.data_mut(|data| *data.get_temp_mut_or_insert_with(id, || now));
        let elapsed = (now - start) as f32;
        if elapsed < 0.6 {
            ui.ctx().request_repaint();
        }
        ease(elapsed / 0.6, 0.25, 0.46, 0.45, 0.94)
    } else {
        ui.data_mut(|data| data.remove::<f64>(id));
        1.
    };
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let center = rect.center();
        let idle_bg = if ui.visuals().dark_mode {
            Color32::from_rgb(44, 44, 46)
        } else {
            Color32::from_rgb(245, 245, 247)
        };
        let apple_blue = Color32::from_rgb(0, 113, 227);
        let fill = idle_bg.lerp_to_gamma(apple_blue, bg);
        p.circle_filled(center, 22., fill);
        if bg < 0.05 {
            p.circle_stroke(
                center,
                22.,
                Stroke::new(
                    1_f32,
                    if ui.visuals().dark_mode {
                        Color32::from_rgb(56, 56, 58)
                    } else {
                        Color32::from_rgb(214, 214, 214)
                    },
                ),
            );
        }
        let tray = if active { Color32::WHITE } else { apple_blue };
        p.add(Shape::line(
            vec![
                center + vec2(-9., 3.5),
                center + vec2(-9., 9.),
                center + vec2(9., 9.),
                center + vec2(9., 3.5),
            ],
            Stroke::new(1.8_f32, tray),
        ));
        let arrow = if active {
            Color32::WHITE.linear_multiply(slide)
        } else {
            apple_blue
        };
        let at = |x, y| center + vec2(x, y - 9. * (1. - slide));
        let stroke = Stroke::new(1.8_f32, arrow);
        p.line_segment([at(0., -8.), at(0., 1.)], stroke);
        p.add(Shape::line(
            vec![at(-4., -2.5), at(0., 1.5), at(4., -2.5)],
            stroke,
        ));
        if tip > 0. {
            let side = if rect.right() + 108. <= ui.clip_rect().right() {
                1.
            } else {
                -1.
            };
            let bubble = Rect::from_center_size(center + vec2(83. * side, 0.), vec2(92., 29.));
            let color = Color32::from_rgb(29, 29, 31).linear_multiply(tip);
            p.rect_filled(bubble, 10., color);
            let edge = bubble.center() - vec2(46. * side, 0.);
            p.add(Shape::convex_polygon(
                vec![
                    edge - vec2(0., 6.),
                    edge - vec2(6. * side, 0.),
                    edge + vec2(0., 6.),
                ],
                color,
                Stroke::NONE,
            ));
            p.text(
                bubble.center(),
                Align2::CENTER_CENTER,
                label,
                FontId::proportional(13.),
                Color32::WHITE.linear_multiply(tip),
            );
        }
    }
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}

#[test]
fn hover_on_right_edge_fits_and_reverses() {
    let ctx = egui::Context::default();
    let frame = |i: i32, hover: bool| {
        let pointer = egui::pos2(if hover { 305. } else { 30. }, 33.);
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(340., 460.))),
            time: Some(i as f64 / 60.),
            events: vec![egui::Event::PointerMoved(pointer)],
            ..Default::default()
        };
        let out = ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.add_space(272.);
                    assert!(!button(ui, "安装"));
                });
            });
        });
        let mut fill = None;
        let mut tooltip = false;
        for shape in out.shapes {
            match shape.shape {
                Shape::Circle(c) if c.radius == 22. && c.fill != Color32::TRANSPARENT => {
                    fill = Some(c.fill)
                }
                Shape::Rect(r) if r.rect.width() == 92. => {
                    assert!(r.rect.left() > 0. && r.rect.right() < 280.);
                    tooltip = true;
                }
                _ => {}
            }
        }
        (fill.unwrap(), tooltip)
    };
    let idle = (Color32::from_rgb(44, 44, 46), false);
    assert_eq!(frame(0, false), idle);
    for i in 1..40 {
        frame(i, true);
    }
    assert_eq!(frame(40, true), (Color32::from_rgb(0, 113, 227), true));
    for i in 41..62 {
        frame(i, false);
    }
    assert_eq!(frame(62, false), idle);
}
