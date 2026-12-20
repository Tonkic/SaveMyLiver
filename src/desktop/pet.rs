//! Original layered mascot. All textures are embedded; plugins cannot supply UI assets.
use super::{Desktop, ICONS, SHORT, icon, manager_window};
use anyhow::Result;
use eframe::egui::{self, Color32, Rect, TextureHandle, ViewportCommand, pos2, vec2};
use serde::Deserialize;
use std::{collections::HashMap, time::Duration};

const SIZE: [f32; 2] = [132., 204.];
// Use prefiltered levels instead of sampling four original pixels at 5–6x reduction.
const FILTER: egui::TextureOptions = egui::TextureOptions {
    mipmap_mode: Some(egui::TextureFilter::Nearest),
    ..egui::TextureOptions::LINEAR
};

pub(super) fn window() -> egui::ViewportBuilder {
    egui::ViewportBuilder::default()
        .with_inner_size(SIZE)
        .with_taskbar(true)
        .with_minimize_button(true)
        .with_icon(super::app_icon())
        .with_resizable(false)
        .with_decorations(false)
        .with_transparent(true)
        .with_always_on_top()
}
#[derive(Deserialize)]
struct Model {
    parts: Vec<Part>,
    pivots: HashMap<String, [f32; 2]>,
    units: HashMap<String, f32>,
    feat: Features,
}
#[derive(Deserialize)]
struct Features {
    sprites: HashMap<String, [f32; 4]>,
}
#[derive(Deserialize)]
struct Part {
    tex: String,
    parent: String,
    #[serde(rename = "box")]
    bounds: [f32; 4],
}
struct Puppet {
    model: Model,
    images: HashMap<&'static str, TextureHandle>,
}
impl Puppet {
    fn load(ctx: &egui::Context) -> Result<Self> {
        let model: Model =
            serde_json::from_str(include_str!("../../assets/pets/HuGanJiang/model.json"))?;
        let mut images = HashMap::new();
        macro_rules! textures {
            ($dir:literal, $($name:literal),+) => {$(
                let png = include_bytes!(concat!("../../assets/pets/HuGanJiang/",$dir,"/",$name,".png"));
                let image = image::load_from_memory(png)?.to_rgba8();
                let size = [image.width() as usize,image.height() as usize];
                images.insert($name,ctx.load_texture($name,egui::ColorImage::from_rgba_unmultiplied(size, &image),FILTER));
            )+};
        }
        textures!(
            "tex",
            "tail",
            "twintail_left",
            "twintail_right",
            "leg_left",
            "leg_right",
            "sweater_full",
            "arm_left_down",
            "arm_right_down",
            "ear_left",
            "ear_right",
            "ahoge",
            "head_base",
            "eyemask_blank"
        );
        textures!(
            "feat",
            "eyemask_cat",
            "eyemask_auto",
            "eyemask_happy",
            "eyemask_shock",
            "eyemask_sleep_eyes"
        );
        Ok(Self { model, images })
    }
    fn paint(&self, ui: &egui::Ui, rect: Rect, t: f32, hover: bool, busy: bool, dragging: bool) {
        let scale = (rect.width() / 176.).min(rect.height() / 270.);
        let origin = rect.center() - vec2(128., 135.) * scale;
        let breath = (t * 2.).sin();
        let head = vec2(if hover { 1.5 } else { 0. }, breath * 1.7);
        let draw =
            |name: &str, [x, y, w, h]: [f32; 4], offset: egui::Vec2, joint: &str, angle: f32| {
                let mut mesh = egui::Mesh::with_texture(self.images[name].id());
                mesh.add_rect_with_uv(
                    Rect::from_min_size(origin + (vec2(x, y) + offset) * scale, vec2(w, h) * scale),
                    Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
                    Color32::WHITE,
                );
                if angle != 0. {
                    let [px, py] = self.model.pivots[joint];
                    mesh.rotate(
                        egui::emath::Rot2::from_angle(angle),
                        origin + (vec2(px, py) + offset) * scale,
                    );
                }
                ui.painter().add(mesh);
            };
        for part in &self.model.parts {
            let joint = part.parent.as_str();
            let sway = (t * 2.6).sin();
            let (offset, pivot, angle) = match joint {
                "armMaskUp" | "armMaskDown" => continue,
                "tailBend" => (egui::Vec2::ZERO, "tail", 0.22 * sway),
                "twintailL" | "twintailR" => (head, joint, 0.06 * sway),
                "ahoge" => (head, joint, 0.1 * sway),
                "legBack" | "legFront" => (egui::Vec2::ZERO, joint, 0.),
                "body" | "armNear" | "armFar" => (head * 0.5, joint, 0.),
                _ => (head, joint, 0.),
            };
            draw(&part.tex, part.bounds, offset, pivot, angle);
        }
        let face = if dragging {
            "eyemask_shock"
        } else if busy {
            "eyemask_auto"
        } else if hover {
            "eyemask_happy"
        } else if t % 5. < 0.18 {
            "eyemask_sleep_eyes"
        } else {
            "eyemask_cat"
        };
        let [x, y, x2, y2] = self.model.feat.sprites[face];
        let u = &self.model.units;
        let s = u["S"];
        draw(
            face,
            [
                128. + (x - u["X0"]) * s,
                256. + (y - u["FEET"]) * s,
                (x2 - x) * s,
                (y2 - y) * s,
            ],
            head,
            "head",
            0.,
        );
    }
}

pub(super) struct Companion {
    desktop: Desktop,
    puppet: Puppet,
    opened: bool,
    positioned: bool,
    menu: bool,
}
impl Companion {
    pub(super) fn new(ctx: &egui::Context, desktop: Desktop) -> Result<Self> {
        Ok(Self {
            desktop,
            puppet: Puppet::load(ctx)?,
            opened: false,
            positioned: false,
            menu: false,
        })
    }
    fn widget(&mut self, ui: &mut egui::Ui) -> bool {
        let rect = ui.max_rect();
        if self.menu {
            return self.shortcuts(ui, rect);
        }
        let resp = ui
            .interact(rect, ui.id().with("pet"), egui::Sense::click_and_drag())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        let busy = self.desktop.job.is_some();
        let t = ui.input(|i| i.time as f32);
        self.puppet
            .paint(ui, rect, t, resp.hovered(), busy, resp.dragged());
        if resp.drag_started_by(egui::PointerButton::Primary) {
            ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
        }
        self.menu = resp.secondary_clicked();
        if resp.clicked() {
            if !self.opened || busy {
                self.desktop.page = 0;
                if !busy {
                    self.desktop.reload();
                }
            }
            self.opened = true;
        }
        resp.clicked()
    }

    fn shortcuts(&mut self, ui: &mut egui::Ui, rect: Rect) -> bool {
        let panel = Rect::from_center_size(rect.center(), vec2(126., 178.));
        ui.painter().rect_filled(panel, 17., Color32::from_gray(18));
        let start = panel.min + vec2(7., 7.);
        let busy = self.desktop.job.is_some();
        let entries = ICONS.into_iter().zip(SHORT).chain([
            (icon::STACK, "我的活动"),
            (icon::MINUS, "最小化"),
            (icon::POWER, "退出"),
        ]);
        for (i, (glyph, label)) in entries.enumerate() {
            let footer = i >= 4;
            let cell = Rect::from_min_size(
                start + vec2((i % 2) as f32 * 58., (i / 2) as f32 * 62.),
                vec2(54., if footer { 40. } else { 58. }),
            );
            let response = ui.interact(cell, ui.id().with(("shortcut", i)), egui::Sense::click());
            let disabled = i == 5 && self.desktop.blocks_close();
            let hover = response.hovered() && !disabled;
            let ink = if disabled {
                Color32::from_gray(110)
            } else if hover {
                Color32::BLACK
            } else {
                Color32::WHITE
            };
            if hover {
                ui.painter().rect_filled(cell, 11., Color32::WHITE);
            }
            if i == 4 {
                ui.painter().hline(
                    panel.x_range().shrink(12.),
                    cell.top() - 2.,
                    egui::Stroke::new(1_f32, Color32::from_gray(60)),
                );
            }
            ui.painter().text(
                cell.center() - vec2(0., if footer { 7. } else { 10. }),
                egui::Align2::CENTER_CENTER,
                glyph,
                egui::FontId::proportional(if footer { 16. } else { 22. }),
                ink,
            );
            ui.painter().text(
                cell.center() + vec2(0., if footer { 9. } else { 13. }),
                egui::Align2::CENTER_CENTER,
                label,
                egui::FontId::proportional(if footer { 11. } else { 13. }),
                ink,
            );
            if disabled {
                continue;
            }
            if response
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .clicked()
            {
                self.menu = false;
                match i {
                    4 => ui.ctx().send_viewport_cmd(ViewportCommand::Minimized(true)),
                    5 => ui.ctx().send_viewport_cmd(ViewportCommand::Close),
                    _ => {
                        self.desktop.page = if i == 3 { 1 } else { i };
                        self.desktop.mine = i == 3;
                        if !busy {
                            self.desktop.reload();
                        }
                        self.opened = true;
                        return true;
                    }
                }
                return false;
            }
        }
        if ui.input(|i| {
            i.pointer.secondary_clicked()
                || i.key_pressed(egui::Key::Escape)
                || i.events
                    .iter()
                    .any(|e| matches!(e, egui::Event::WindowFocused(false)))
                || (i.pointer.primary_clicked()
                    && !i.pointer.hover_pos().is_some_and(|p| panel.contains(p)))
        }) {
            self.menu = false;
        }
        false
    }
}
impl eframe::App for Companion {
    fn clear_color(&self, _: &egui::Visuals) -> [f32; 4] {
        [0.; 4]
    }
    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        self.desktop.poll();
        if !self.positioned
            && let Some(size) = ctx.input(|i| i.viewport().monitor_size)
        {
            ctx.send_viewport_cmd(ViewportCommand::OuterPosition(pos2(
                (size.x - 216.).max(0.),
                (size.y - 360.).max(0.),
            )));
            self.positioned = true;
        }
        ctx.request_repaint_after(Duration::from_millis(55));
        if ctx.input(|i| i.viewport().close_requested()) && self.desktop.blocks_close() {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.desktop.message = "请先停止活动，等释放完成再退出".into();
        }
        let activate = egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ctx, |ui| self.widget(ui))
            .inner;
        if self.opened {
            ctx.show_viewport_immediate(
                egui::ViewportId::from_hash_of("manager"),
                manager_window(),
                |child, _| {
                    if activate {
                        child.send_viewport_cmd(ViewportCommand::Minimized(false));
                        child.send_viewport_cmd(ViewportCommand::Focus);
                    }
                    if child.input(|i| i.viewport().close_requested())
                        && !self.desktop.blocks_close()
                    {
                        self.opened = false;
                        self.desktop.confirm = None;
                        self.desktop.detail = None;
                        return;
                    }
                    self.desktop.update(child, frame);
                },
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_layers_and_expressions_render_without_external_files() {
        let ctx = egui::Context::default();
        let pet = Puppet::load(&ctx).unwrap();
        for (t, hover, busy, dragging) in [
            (0., false, false, false),
            (1., false, false, false),
            (2., true, false, false),
            (3., false, true, false),
            (4., true, false, true),
        ] {
            let output = ctx.run(egui::RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let rect = Rect::from_min_size(pos2(0., 0.), SIZE.into());
                    pet.paint(ui, rect, t, hover, busy, dragging);
                });
            });
            let layers = output
                .shapes
                .iter()
                .filter(|s| matches!(s.shape, egui::Shape::Mesh(_)))
                .count();
            assert_eq!(layers, 14);
        }
    }
}
