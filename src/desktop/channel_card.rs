//! Three machine-wide resource rings followed by compact, task-first channel cards.
use super::*;
use egui::{Align2, FontId, Sense, Stroke};
use std::f32::consts::{FRAC_PI_2, TAU};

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
    surface::card(ui, rect, pal.card_bg, false, false);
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

fn progress(task: &Value) -> String {
    ["progress", "elapsed"]
        .into_iter()
        .filter_map(|key| {
            let text = task[key].as_str()?.trim();
            (!text.is_empty() && text != "-").then_some(text)
        })
        .collect::<Vec<_>>()
        .join("  ·  ")
}

// One focus target for the name, metadata and ellipsis. Stop/connect live outside it.
pub(super) fn details_row(ui: &mut Ui, width: f32, name: &str, meta: &str) -> egui::Response {
    let pal = controls::palette(ui);
    let (rect, response) = ui.allocate_exact_size(vec2(width, 44.), Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::WidgetType::Button,
            ui.is_enabled(),
            format!("查看通道详情：{name} {meta}"),
        )
    });
    let hover = ui.ctx().animate_bool_with_time(
        response.id.with("hover"),
        response.hovered() || response.has_focus(),
        0.12,
    );
    let p = ui.painter();
    let face = rect.shrink(3.);
    let fill = if response.is_pointer_button_down_on() {
        pal.control_gray
    } else {
        pal.card_bg.lerp_to_gamma(pal.active_tint, hover)
    };
    p.rect_filled(face, surface::RADIUS, fill);
    if response.has_focus() {
        p.rect_stroke(
            face,
            surface::RADIUS,
            Stroke::new(1.5_f32, pal.link_blue),
            egui::StrokeKind::Inside,
        );
    }
    let fit = |text: &str, size, width, color| {
        let mut job = egui::text::LayoutJob::simple_singleline(
            text.to_owned(),
            FontId::proportional(size),
            color,
        );
        job.wrap.max_width = width;
        job.wrap.max_rows = 1;
        job.wrap.break_anywhere = true;
        p.layout_job(job)
    };
    let info = fit(meta, 14., rect.width() * 0.5, pal.muted);
    let title = fit(name, 16., (width - info.size().x - 66.).max(1.), pal.ink);
    p.galley(
        rect.left_center() + vec2(14., -0.5 * title.size().y),
        title,
        pal.ink,
    );
    p.galley(
        rect.right_center() - vec2(44. + info.size().x, 0.5 * info.size().y),
        info,
        pal.muted,
    );
    p.text(
        rect.right_center() - vec2(22., 0.),
        Align2::CENTER_CENTER,
        icon::DOTS_THREE,
        FontId::proportional(18.),
        pal.muted.lerp_to_gamma(pal.link_blue, hover),
    );
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

pub(super) fn details(channel: &Value, name: &str, task: Option<&Value>) -> String {
    let dims = match (channel["width"].as_u64(), channel["height"].as_u64()) {
        (Some(w), Some(h)) if w > 0 && h > 0 => format!("{w}×{h}"),
        _ => String::new(),
    };
    overview::details(
        name,
        channel["id"].as_str().unwrap_or_default(),
        &dims,
        task,
        &assistance::channel_window_lines(channel),
        &assistance::channel_enabled_task_names(channel),
    )
}

impl Desktop {
    pub(super) fn ready_card(&mut self, ui: &mut Ui, index: usize, channel: &Value) -> bool {
        let id = channel["id"].as_str().unwrap_or_default();
        let name = assistance::channel_label(channel, index);
        let uncertain = channel["task_uncertain"] == true;
        let task = channel
            .get("running_task")
            .filter(|v| v.is_object() && !uncertain);
        let run = self.runs.get(id).cloned();
        let meta = match task {
            Some(task) => progress(task),
            None if uncertain || run.as_ref().is_some_and(|r| !activity::compact(r)) => {
                String::new()
            }
            None => "暂无任务".into(),
        };
        let pal = controls::palette(ui);
        let mut stop = false;
        egui::Frame::new()
            .corner_radius(16)
            .fill(pal.card_bg)
            .stroke(Stroke::new(1_f32, pal.border.gamma_multiply(0.6)))
            .show(ui, |ui| {
                let width = ui.available_width();
                ui.set_width(width);
                ui.spacing_mut().item_spacing.y = 0.;
                if details_row(ui, width, &name, &meta)
                    .on_hover_text(format!("{name}  {meta}\n查看窗口与已启用日常"))
                    .clicked()
                {
                    self.detail = Some(details(channel, &name, task));
                }
                if task.is_none() && !uncertain && run.is_none() {
                    return;
                }
                egui::Frame::new()
                    .inner_margin(egui::Margin {
                        left: 14,
                        right: 12,
                        top: 0,
                        bottom: 10,
                    })
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.spacing_mut().item_spacing.y = 5.;
                        if let Some(task) = task {
                            ui.horizontal(|ui| {
                                let title = task["name"]
                                    .as_str()
                                    .filter(|s| !s.trim().is_empty())
                                    .unwrap_or("队列任务");
                                let width = (ui.available_width() - 86.).max(60.);
                                controls::left_label(
                                    ui,
                                    width,
                                    surface::INLINE,
                                    RichText::new(title).size(17.).strong().color(pal.ink),
                                )
                                .on_hover_text(title);
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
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
                                    },
                                );
                            });
                        } else if uncertain {
                            controls::pill(
                                ui,
                                Some(icon::WARNING_CIRCLE),
                                "任务待确认",
                                pal.orange_bg,
                                pal.launch_orange,
                            );
                        }
                        if task.is_some_and(|t| t["type"] == "wrapper") {
                            caption(ui, "进程退出后释放队列");
                        }
                        if let Some(run) = run {
                            if task.is_some() || uncertain {
                                controls::hairline(ui);
                            }
                            self.sml_run_inline(ui, id, &run);
                        }
                    });
            });
        stop
    }
}
