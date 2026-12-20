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
        let shadow = egui::epaint::Shadow {
            offset: [2, 2],
            blur: 10,
            spread: 0,
            color: Color32::from_black_alpha(28),
        };
        p.add(shadow.as_shape(rect, 25));
        let blend = |channel: f32| (27. + bg * (channel - 27.)).round() as u8;
        p.circle_filled(
            center,
            25.,
            Color32::from_rgb(blend(150.), blend(94.), blend(255.)),
        );
        let tray = if active {
            Color32::from_gray(235)
        } else {
            Color32::from_rgb(182, 143, 255)
        };
        p.add(Shape::line(
            vec![
                center + vec2(-10., 4.),
                center + vec2(-10., 10.),
                center + vec2(10., 10.),
                center + vec2(10., 4.),
            ],
            Stroke::new(2_f32, tray),
        ));
        let arrow = if active {
            Color32::WHITE.linear_multiply(slide)
        } else {
            Color32::from_rgb(214, 178, 255)
        };
        let at = |x, y| center + vec2(x, y - 10. * (1. - slide));
        let stroke = Stroke::new(1.8_f32, arrow);
        p.line_segment([at(0., -9.), at(0., 1.)], stroke);
        p.add(Shape::line(
            vec![at(-4.5, -3.), at(0., 1.5), at(4.5, -3.)],
            stroke,
        ));
        if tip > 0. {
            let side = if rect.right() + 108. <= ui.clip_rect().right() {
                1.
            } else {
                -1.
            };
            let bubble = Rect::from_center_size(center + vec2(83. * side, 0.), vec2(92., 29.));
            let color = Color32::from_gray(12).linear_multiply(tip);
            p.rect_filled(bubble, 5., color);
            let edge = bubble.center() - vec2(46. * side, 0.);
            p.add(Shape::convex_polygon(
                vec![
                    edge - vec2(0., 7.),
                    edge - vec2(7. * side, 0.),
                    edge + vec2(0., 7.),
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
                Shape::Circle(c) if c.radius == 25. => fill = Some(c.fill),
                Shape::Rect(r) if r.rect.width() == 92. => {
                    assert!(r.rect.left() > 0. && r.rect.right() < 280.);
                    tooltip = true;
                }
                _ => {}
            }
        }
        (fill.unwrap(), tooltip)
    };
    let idle = (Color32::from_gray(27), false);
    assert_eq!(frame(0, false), idle);
    for i in 1..40 {
        frame(i, true);
    }
    assert_eq!(frame(40, true), (Color32::from_rgb(150, 94, 255), true));
    for i in 41..62 {
        frame(i, false);
    }
    assert_eq!(frame(62, false), idle);
}
