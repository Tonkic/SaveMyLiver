//! One ready channel per card. Resource values never change the layout of the controls.
use super::*;
use egui::{Align2, FontId, Sense};

const ACCENTS: [Color32; 5] = [
    Color32::from_rgb(22, 131, 116),
    Color32::from_rgb(57, 130, 65),
    Color32::from_rgb(70, 84, 172),
    Color32::from_rgb(42, 112, 163),
    Color32::from_rgb(136, 80, 155),
];

fn capacity(bytes: u64) -> String {
    let mib = bytes as f64 / 1_048_576.;
    if bytes > 0 && mib < 1. {
        "<1 MiB".into()
    } else if mib < 1024. {
        format!("{mib:.0} MiB")
    } else if mib < 102_400. {
        format!("{:.1} GiB", mib / 1024.)
    } else {
        format!("{:.0} GiB", mib / 1024.)
    }
}

fn metrics(ui: &mut Ui, usage: resources::Usage) {
    let pal = controls::palette(ui);
    let cpu = usage.cpu.map(|v| {
        if v >= 99.95 {
            "100%".into()
        } else {
            format!("{v:.1}%")
        }
    });
    let columns = [
        ("CPU", cpu, "相邻两次采样间，占全机 CPU 的比例"),
        (
            "内存",
            usage.memory.map(capacity),
            "进程工作集之和，可能重复计入共享页",
        ),
        (
            "显存",
            usage.dedicated.map(capacity),
            "各显卡的专用显存，不含共享内存",
        ),
    ];
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 54.), Sense::hover());
    for (i, (label, value, tip)) in columns.into_iter().enumerate() {
        let col = rect.width() / 3.;
        let x = rect.left() + i as f32 * col;
        let cell = egui::Rect::from_min_size(egui::pos2(x, rect.top()), vec2(col, rect.height()));
        let (x, anchor) = match i {
            0 => (cell.left(), Align2::LEFT_CENTER),
            1 => (cell.center().x, Align2::CENTER_CENTER),
            _ => (cell.right(), Align2::RIGHT_CENTER),
        };
        let p = ui.painter_at(cell);
        p.text(
            egui::pos2(x, cell.top() + 11.),
            anchor,
            label,
            FontId::proportional(14.),
            pal.muted,
        );
        p.text(
            egui::pos2(x, cell.top() + 37.),
            anchor,
            value.as_deref().unwrap_or("—"),
            FontId::proportional(if col < 104. { 18. } else { 21. }),
            if value.is_some() { pal.ink } else { pal.steel },
        );
        ui.interact(cell, ui.id().with(label), Sense::hover())
            .on_hover_text(format!(
                "{tip}。仅统计通道概览中的应用窗口进程（最多 8 个窗口）。— 表示暂无可靠读数。"
            ));
    }
}

fn header(ui: &mut Ui, index: usize, channel: &Value, task: Option<&Value>, name: &str) {
    let accent = ACCENTS[index % ACCENTS.len()];
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 68.), Sense::hover());
    let p = ui.painter();
    p.rect_filled(
        rect,
        egui::CornerRadius {
            nw: 14,
            ne: 14,
            sw: 0,
            se: 0,
        },
        accent,
    );
    let badge = rect.left_center() + vec2(33., 0.);
    p.circle_filled(badge, 20., Color32::from_white_alpha(38));
    p.text(
        badge,
        Align2::CENTER_CENTER,
        if task.is_some() {
            icon::GAME_CONTROLLER
        } else {
            icon::MONITOR
        },
        FontId::proportional(27.),
        Color32::WHITE,
    );
    let subtitle = task
        .and_then(|t| t["name"].as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| overview::foreground(channel))
        .unwrap_or("副会话已就绪");
    let elapsed = task
        .and_then(|t| t["elapsed"].as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let (number, unit) = if let Some(time) = elapsed {
        (time.to_owned(), "已耗时")
    } else {
        let count = channel["windows"]
            .as_array()
            .map(|rows| rows.iter().filter(|w| w["shell"] != true).count());
        (count.map_or_else(|| "—".into(), |n| n.to_string()), "窗口")
    };
    let reserve = if elapsed.is_some() { 98. } else { 58. };
    let left = rect.left() + 64.;
    let right = rect.right() - reserve - 14.;
    for (text, y, size, color) in [
        (name, 20., 19., Color32::WHITE),
        (subtitle, 46., 14., Color32::from_white_alpha(224)),
    ] {
        let mut job = egui::text::LayoutJob::simple_singleline(
            text.to_owned(),
            FontId::proportional(size),
            color,
        );
        job.wrap.max_width = right - left - 6.;
        job.wrap.max_rows = 1;
        job.wrap.break_anywhere = true;
        let galley = p.layout_job(job);
        p.galley(
            egui::pos2(left, rect.top() + y - galley.size().y * 0.5),
            galley,
            color,
        );
    }
    let info = egui::Rect::from_min_max(egui::pos2(right, rect.top()), rect.max);
    let counter = ui.painter_at(info);
    for (text, y, size) in [
        (
            number.as_str(),
            21.,
            if elapsed.is_some() { 18. } else { 25. },
        ),
        (unit, 47., 14.),
    ] {
        counter.text(
            egui::pos2(info.right() - 14., rect.top() + y),
            Align2::RIGHT_CENTER,
            text,
            FontId::proportional(size),
            Color32::WHITE,
        );
    }
    ui.interact(rect, ui.id().with("title"), Sense::hover())
        .on_hover_text(format!(
            "{name} · {}\n{subtitle}\n{unit} {number}",
            channel["id"].as_str().unwrap_or_default()
        ));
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
            .corner_radius(14)
            .fill(pal.card_bg)
            .shadow(egui::epaint::Shadow {
                offset: [0, 3],
                blur: 1,
                spread: 0,
                color: Color32::from_black_alpha(22),
            })
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 0.;
                header(ui, index, channel, task, &name);
                egui::Frame::new()
                    .inner_margin(egui::Margin::symmetric(14, 8))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.spacing_mut().item_spacing.y = 6.;
                        metrics(ui, self.resources.get(id));
                        controls::hairline(ui);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 5.;
                            let status = match run.as_ref() {
                                _ if task.is_some() => "任务运行中",
                                Some(r) if r["stopping"] == true => "停止中",
                                Some(r)
                                    if r["state"] == "running" && r["mode"] == "event_watch" =>
                                {
                                    "只读演练中"
                                }
                                Some(r) if r["state"] == "running" => "活动运行中",
                                Some(r) if !activity::compact(r) => "需关注",
                                _ => "已就绪",
                            };
                            if status == "需关注" {
                                controls::pill(
                                    ui,
                                    Some(icon::SHIELD_WARNING),
                                    status,
                                    pal.orange_bg,
                                    pal.launch_orange,
                                );
                            } else {
                                controls::pill(
                                    ui,
                                    Some(icon::PULSE),
                                    status,
                                    pal.green_bg,
                                    pal.green,
                                );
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
                                    } else {
                                        let tasks = assistance::channel_enabled_task_names(channel);
                                        if !tasks.is_empty() {
                                            ui.label(
                                                RichText::new(format!("日常 {} 项", tasks.len()))
                                                    .size(14.)
                                                    .color(pal.muted),
                                            )
                                            .on_hover_text(tasks.join("、"));
                                        }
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
