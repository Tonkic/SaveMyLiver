//! Original dusk landscapes for the welcome banner and missing local artwork.
//! A name is only a stable visual seed, never a capability or a remote lookup.
use super::*;
use egui::{Align2, FontId, Mesh, Painter, Pos2, Rect, Shape, Stroke};

const SCHEMES: [[u32; 4]; 7] = [
    [0x342d83, 0x8971ed, 0xffb4ad, 0x26215a],
    [0x124567, 0x20a6ac, 0xffe69b, 0x103d53],
    [0x7c3059, 0xe87686, 0xffce90, 0x582641],
    [0x28459c, 0x528eef, 0x8df0f5, 0x1a2863],
    [0x592c98, 0xba75de, 0xffcdec, 0x3e1c68],
    [0x185a61, 0x60b489, 0xffe7ae, 0x163e45],
    [0x95402f, 0xef8061, 0xffdeaa, 0x572b40],
];

fn rgb(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}
fn seed(name: &str) -> u32 {
    name.bytes()
        .fold(2166136261, |h, c| (h ^ u32::from(c)).wrapping_mul(16777619))
}

fn sparkle(p: &Painter, c: Pos2, r: f32, color: Color32) {
    let mut mesh = Mesh::default();
    mesh.colored_vertex(c, color);
    for i in 0..8 {
        let a = i as f32 * std::f32::consts::FRAC_PI_4;
        let ray = if i % 2 == 0 { r } else { r * 0.28 };
        mesh.colored_vertex(c + vec2(a.cos() * 0.78, a.sin()) * ray, color);
    }
    for i in 0..8 {
        mesh.add_triangle(0, 1 + i, 1 + (i + 1) % 8);
    }
    p.add(Shape::mesh(mesh));
}

// Share the outer contour across the sky and the three silhouettes so the rounded
// corners stay clean without a stencil or a new offscreen texture per game.
fn landscape(p: &Painter, rect: Rect, colors: [Color32; 4], variant: u32, wide: bool) {
    let [night, blue, peach, ink] = colors;
    let (w, h) = (rect.width(), rect.height());
    let radius = if wide { 20. } else { 10. };
    let steps = if wide { 96 } else { 24 };
    let at = |x: f32, y: f32| rect.left_top() + vec2(w * x, h * y);
    let phase = (variant % 29) as f32 * 0.27;
    let mut sky = Mesh::default();
    let mut land = Mesh::default();
    for i in 0..=steps {
        let x = i as f32 / steps as f32;
        let edge = (radius - w * x.min(1. - x)).max(0.);
        let inset = radius - (radius * radius - edge * edge).max(0.).sqrt();
        let glow = if wide {
            (1. - ((x - 0.78) * 1.48).abs()).max(0.).powi(2)
        } else {
            0.8
        };
        let horizon = blue.lerp_to_gamma(peach, glow);
        let top = night.lerp_to_gamma(blue, 0.42 * glow);
        let bottom = at(x, 1.) - vec2(0., inset);
        sky.colored_vertex(at(x, 0.) + vec2(0., inset), top);
        sky.colored_vertex(at(x, 0.46), top.lerp_to_gamma(horizon, 0.65));
        sky.colored_vertex(bottom, horizon);
        for layer in 0..3 {
            let k = layer as f32;
            let y = 0.64
                + 0.103 * k
                + 0.06 * (x * 7. + phase + k * 2.).sin()
                + 0.031 * (x * 15. + k + phase).cos()
                + 0.009 * (x * 53. + k * 3.).sin();
            let color = horizon.lerp_to_gamma(ink, 0.38 + k * 0.29);
            land.colored_vertex(egui::pos2(bottom.x, at(x, y).y.min(bottom.y)), color);
            land.colored_vertex(bottom, color.lerp_to_gamma(ink, 0.72));
        }
        if i > 0 {
            for j in 0..2 {
                let a = (i - 1) * 3 + j;
                sky.add_triangle(a, a + 3, a + 1);
                sky.add_triangle(a + 1, a + 3, a + 4);
            }
            for j in 0..3 {
                let a = (i - 1) * 6 + j * 2;
                land.add_triangle(a, a + 6, a + 1);
                land.add_triangle(a + 1, a + 6, a + 7);
            }
        }
    }
    p.add(Shape::mesh(sky));
    let sun = if wide {
        at(0.74, 0.49)
    } else {
        at(0.30 + (variant % 5) as f32 * 0.10, 0.39)
    };
    let r = if wide {
        (h * 0.35).min(w * 0.187)
    } else {
        h * 0.166
    };
    for i in (1..=5).rev() {
        p.circle_filled(
            sun,
            r * (1. + i as f32 * 0.06),
            Color32::from_white_alpha(12),
        );
    }
    p.circle_filled(
        sun,
        r,
        if wide {
            Color32::from_white_alpha(62)
        } else {
            rgb(0xfff0c7)
        },
    );
    if !wide && variant.is_multiple_of(3) {
        p.circle_filled(
            sun + vec2(r * 0.44, -r * 0.33),
            r * 0.87,
            blue.lerp_to_gamma(peach, 0.26),
        );
    }
    for i in 0..if wide { 46 } else { 5 } {
        let n = variant.wrapping_add(i * 127).wrapping_mul(2654435761);
        let x = 0.055 + (n % 997) as f32 / 997. * 0.89;
        let y = 0.08 + ((n >> 14) % 991) as f32 / 991. * 0.44;
        if wide && x < 0.52 && y > 0.23 {
            continue;
        }
        p.circle_filled(
            at(x, y),
            if wide {
                0.65 + (n % 4) as f32 * 0.16
            } else {
                0.65
            },
            Color32::from_white_alpha(165),
        );
    }
    if wide {
        for (x, y, size) in [
            (0.1, 0.18, 4.),
            (0.49, 0.27, 6.),
            (0.93, 0.34, 4.),
            (0.58, 0.12, 3.),
        ] {
            sparkle(p, at(x, y), size, rgb(0xffe5a6));
        }
        for (x, y) in [(0.26, 0.22), (0.48, 0.15)] {
            let start = at(x, y);
            let mut tail = Mesh::default();
            tail.colored_vertex(start, Color32::WHITE);
            tail.colored_vertex(start + vec2(0., 1.8), Color32::from_white_alpha(145));
            tail.colored_vertex(at(x + 0.094, y - 0.11), Color32::TRANSPARENT);
            tail.add_triangle(0, 1, 2);
            p.add(Shape::mesh(tail));
        }
    } else {
        sparkle(p, at(0.77, 0.18), 3., Color32::WHITE);
    }
    p.add(Shape::mesh(land));
    if wide {
        for i in 0..46 {
            let x = 0.05 + 0.90 * ((i * 37) % 47) as f32 / 47.;
            let y = 0.81 + 0.14 * ((i * 7) % 17) as f32 / 17.;
            let c = at(x, y);
            p.rect_filled(
                Rect::from_center_size(c, vec2(1.6 + (i % 3) as f32, 1.4)),
                0.7,
                Color32::from_rgba_unmultiplied(255, 215, 145, 130),
            );
        }
    }
}

pub(super) fn cover(p: &Painter, rect: Rect, name: &str) {
    let id = seed(name);
    let colors = SCHEMES[id as usize % SCHEMES.len()].map(rgb);
    landscape(p, rect, colors, id, false);
    p.rect_stroke(
        rect,
        10.,
        Stroke::new(1_f32, Color32::from_white_alpha(58)),
        egui::StrokeKind::Inside,
    );
}

pub(super) fn banner(ui: &mut Ui, avatar: egui::TextureId, height: f32) {
    let (rect, _) =
        ui.allocate_exact_size(vec2(ui.available_width(), height), egui::Sense::hover());
    let p = ui.painter();
    let pal = controls::palette(ui);
    p.add(surface::shadow(pal, 3).as_shape(rect, 20));
    let sky = if pal.dark {
        [0x171638, 0x4945aa, 0xec91bc, 0x171733]
    } else {
        [0x2e2879, 0x6455cc, 0xffada9, 0x292653]
    };
    landscape(p, rect, sky.map(rgb), 9, true);
    let size = (rect.width() * 0.46).min(height * 0.88);
    let center = rect.left_top() + vec2(rect.width() * 0.739, height * 0.51);
    let portrait = Rect::from_center_size(center, vec2(size, size));
    let uv = Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.));
    p.image(
        avatar,
        portrait.translate(vec2(0., 3.)),
        uv,
        Color32::from_black_alpha(62),
    );
    p.image(avatar, portrait, uv, Color32::WHITE);
    let left = rect.left_center() + vec2(20., -height * 0.045);
    let font = (rect.width() * 0.074).clamp(22., 30.);
    p.text(
        left - vec2(0., 12.),
        Align2::LEFT_CENTER,
        "日常交给 AI",
        FontId::proportional(font),
        Color32::WHITE,
    );
    p.text(
        left + vec2(0., 17.),
        Align2::LEFT_CENTER,
        "分身运行，不占键鼠",
        FontId::proportional(14.),
        rgb(0xf0edff),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn placeholder_art_is_stable_and_varies_by_title() {
        let ctx = egui::Context::default();
        let render = |title: &str| {
            ctx.run(Default::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let (rect, _) = ui.allocate_exact_size(vec2(44., 44.), egui::Sense::hover());
                    cover(ui.painter(), rect, title);
                });
            })
            .shapes
        };
        let first = render("示例游戏");
        assert_eq!(first, render("示例游戏"));
        assert_ne!(first, render("示例冒险"));
    }
}
