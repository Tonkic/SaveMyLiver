//! Three machine-wide resource rings followed by compact, task-first channel cards.
use super::*;
use egui::{Align2, FontId, Sense, Stroke};
use std::f32::consts::{FRAC_PI_2, TAU};

const ACCENTS: [Color32; 5] = [
    Color32::from_rgb(22, 131, 116),
    Color32::from_rgb(57, 130, 65),
    Color32::from_rgb(70, 84, 172),
    Color32::from_rgb(42, 112, 163),
    Color32::from_rgb(136, 80, 155),
];

pub(super) fn gauge(ui: &mut Ui, monitor: &resources::Monitor) {
    let pal = controls::palette(ui);
    let [cpu, memory, dedicated] = monitor.usage;
    let gpu = monitor.gpu_info.as_ref();
    let gpu_label = if gpu.is_some_and(|info| info.partial) {
        "显存 · 部分"
    } else {
        "显存"
    };
    let metrics = [
        ("内存", memory, Color32::from_rgb(21, 177, 144)),
        ("CPU", cpu, Color32::from_rgb(39, 135, 239)),
        (gpu_label, dedicated, Color32::from_rgb(151, 103, 230)),
    ];
    let compact = ui.ctx().screen_rect().height() < 540.;
    let height = if compact { 108. } else { 128. };
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let spacing = (rect.width() / 3.).min(152.);
    let radius = ((height - 40.) * 0.5).min(spacing * 0.5 - 9.);
    let p = ui.painter();
    p.rect_filled(rect, 16., pal.card_bg);
    for (i, (label, reading, color)) in metrics.into_iter().enumerate() {
        let center = egui::pos2(
            rect.center().x + (i as f32 - 1.) * spacing,
            rect.top() + 10. + radius,
        );
        p.circle_stroke(
            center,
            radius,
            Stroke::new(6_f32, pal.card_bg.lerp_to_gamma(color, 0.16)),
        );
        if let Some(value) = reading.filter(|v| *v > 0) {
            let point = |step: u8| {
                center + egui::Vec2::angled(TAU * f32::from(step) / 100. - FRAC_PI_2) * radius
            };
            p.add(egui::Shape::line(
                (0..=value).map(point).collect(),
                Stroke::new(6_f32, color),
            ));
            for step in [0, value] {
                p.circle_filled(point(step), 3., color);
            }
        }
        let value = reading.map_or_else(|| "—".into(), |v| format!("{v}%"));
        let size = if radius < 39. { 19. } else { 23. };
        p.text(
            center,
            Align2::CENTER_CENTER,
            value,
            FontId::proportional(size),
            pal.ink,
        );
        let label_pos = egui::pos2(center.x, rect.bottom() - 15.);
        p.text(
            label_pos,
            Align2::CENTER_CENTER,
            label,
            FontId::proportional(14.),
            pal.muted,
        );
    }
    if response
        .hover_pos()
        .is_some_and(|pos| pos.x > rect.center().x + spacing * 0.5)
    {
        response.on_hover_text(
            gpu.map_or("暂无可匹配的专用显存用量与容量。", |info| {
                info.tooltip.as_str()
            }),
        );
    } else {
        response.on_hover_text("整机占用 · 物理内存、CPU、专用显存。每 5 秒刷新，— 表示暂无读数。");
    }
}

fn header(ui: &mut Ui, index: usize, name: &str, task: Option<&Value>) {
    let accent = ACCENTS[index % ACCENTS.len()];
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 40.), Sense::hover());
    let p = ui.painter();
    p.rect_filled(
        rect,
        egui::CornerRadius {
            nw: 13,
            ne: 13,
            sw: 0,
            se: 0,
        },
        accent,
    );
    let white = Color32::WHITE;
    p.text(
        rect.left_center() + vec2(24., 0.),
        Align2::CENTER_CENTER,
        icon::MONITOR,
        FontId::proportional(21.),
        white,
    );
    let meta = ["progress", "elapsed"]
        .into_iter()
        .filter_map(|key| {
            let text = task?[key].as_str()?.trim();
            (!text.is_empty() && text != "-").then_some(text)
        })
        .collect::<Vec<_>>()
        .join("  ·  ");
    let fit = |text: &str, size, width| {
        let mut job = egui::text::LayoutJob::simple_singleline(
            text.to_owned(),
            FontId::proportional(size),
            white,
        );
        job.wrap.max_width = width;
        job.wrap.max_rows = 1;
        job.wrap.break_anywhere = true;
        p.layout_job(job)
    };
    let info = fit(&meta, 14., rect.width() * 0.5);
    let title = fit(name, 16., rect.width() - info.size().x - 65.);
    p.galley(
        rect.left_center() + vec2(43., -0.5 * title.size().y),
        title,
        white,
    );
    p.galley(
        rect.right_center() - vec2(14. + info.size().x, 0.5 * info.size().y),
        info,
        white,
    );
    response.on_hover_text(format!("{name}  {meta}"));
}

impl Desktop {
    pub(super) fn ready_card(&mut self, ui: &mut Ui, index: usize, channel: &Value) -> bool {
        let id = channel["id"].as_str().unwrap_or_default();
        let name = assistance::channel_label(channel, index);
        let task = channel.get("running_task").filter(|v| v.is_object());
        let run = self.runs.get(id).cloned();
        let pal = controls::palette(ui);
        let mut stop = false;
        egui::Frame::new()
            .corner_radius(13)
            .fill(pal.card_bg)
            .shadow(egui::epaint::Shadow {
                offset: [0, 2],
                blur: 1,
                spread: 0,
                color: Color32::from_black_alpha(22),
            })
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 0.;
                header(ui, index, &name, task);
                egui::Frame::new()
                    .inner_margin(egui::Margin::symmetric(12, 8))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.spacing_mut().item_spacing.y = 5.;
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.;
                            if let Some(task) = task {
                                let title = task["name"]
                                    .as_str()
                                    .filter(|s| !s.trim().is_empty())
                                    .unwrap_or("队列任务");
                                let width = (ui.available_width() - 126.).max(60.);
                                controls::left_label(
                                    ui,
                                    width,
                                    34.,
                                    RichText::new(title).size(17.).strong().color(pal.ink),
                                )
                                .on_hover_text(title);
                            } else if channel["task_uncertain"] == true {
                                controls::pill(
                                    ui,
                                    Some(icon::WARNING_CIRCLE),
                                    "任务待确认",
                                    pal.orange_bg,
                                    pal.launch_orange,
                                );
                            } else if let Some(r) = run.as_ref().filter(|r| !activity::compact(r)) {
                                let label = if r["state"] != "running" {
                                    "活动需关注"
                                } else if r["mode"] == "event_watch" {
                                    "只读演练"
                                } else {
                                    "活动运行中"
                                };
                                caption(ui, label);
                            } else {
                                caption(ui, "暂无运行任务");
                            }
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if controls::icon_btn(
                                        ui,
                                        icon::DOTS_THREE,
                                        "通道详情 · 窗口与日常",
                                        true,
                                    ) {
                                        let dims = match (
                                            channel["width"].as_u64(),
                                            channel["height"].as_u64(),
                                        ) {
                                            (Some(w), Some(h)) if w > 0 && h > 0 => {
                                                format!("{w}×{h}")
                                            }
                                            _ => String::new(),
                                        };
                                        self.detail = Some(overview::details(
                                            &name,
                                            id,
                                            &dims,
                                            task,
                                            &assistance::channel_window_lines(channel),
                                            &assistance::channel_enabled_task_names(channel),
                                        ));
                                    }
                                    if task.is_some() {
                                        stop = controls::action_pill(
                                            ui,
                                            format!("{} 停止", icon::STOP),
                                            pal.danger_bg,
                                            pal.danger_hover,
                                            pal.danger,
                                            Some(pal.danger_border),
                                            self.job.is_none() && !id.is_empty(),
                                        )
                                        .on_hover_text("停止此通道的任务")
                                        .clicked();
                                    }
                                },
                            );
                        });
                        if task.is_some_and(|t| t["type"] == "wrapper") {
                            caption(ui, "进程退出后释放队列");
                        }
                        if let Some(run) = run {
                            controls::hairline(ui);
                            self.sml_run_inline(ui, id, &run);
                        }
                    });
            });
        stop
    }
}
