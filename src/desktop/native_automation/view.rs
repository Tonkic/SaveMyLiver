use super::*;
use egui_phosphor::regular as icon;

impl Panel {
    pub(in crate::desktop) fn show(&mut self, ui: &mut Ui, active: Option<u32>, full: bool) {
        ui.add_space(surface::GAP);
        controls::card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.strong("我的脚本");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if controls::icon_btn(ui, icon::ARROW_CLOCKWISE, "刷新脚本", !self.busy()) {
                        if let Some(id) = active.filter(|_| self.connection.is_some()) {
                            self.connect(ui.ctx(), id);
                        } else {
                            self.load(ui.ctx());
                        }
                    }
                    if ui
                        .add_enabled(!self.busy(), surface::Button::secondary(ui, "添加脚本"))
                        .clicked()
                        && let Some(dir) = rfd::FileDialog::new().pick_folder()
                    {
                        self.start(Work::Inspect, ui.ctx(), move || {
                            let task = inspect(&dir)?;
                            let previous = Store::open()?.installed_digest(&task.task_id)?;
                            Ok(Reply::Preview(Preview {
                                previous,
                                task,
                                dir,
                                trusted: String::new(),
                            }))
                        });
                    }
                });
            });
            if self.locked {
                ui.colored_label(controls::palette(ui).danger, &self.message);
                return;
            }
            if self.running() {
                self.show_run(ui, full);
                return;
            }
            if self.preview.is_some() {
                self.show_preview(ui);
            } else if self.review.is_some() {
                self.show_review(ui, full);
            } else {
                if self.run.is_some() {
                    self.show_run(ui, full);
                }
                if let Some(id) = active {
                    if let Some(link) = &self.connection {
                        let status = match (!link.approved.is_empty(), link.frames) {
                            (true, true) => "本次已授权脚本和画面",
                            (true, false) => "本次已授权脚本",
                            (false, true) => "本次仅授权画面",
                            (false, false) => "暂无可用授权",
                        };
                        caption(ui, status);
                    } else {
                        if self.message.is_empty() {
                            caption(ui, "在分身里双击护肝酱，选「启用自动化」后回到这里。");
                        }
                        if ui
                            .add_enabled(
                                self.job.is_none(),
                                primary(ui, "连接已授权的分身").sized(ui.available_width()),
                            )
                            .clicked()
                        {
                            self.connect(ui.ctx(), id);
                        }
                    }
                }
                if self.tasks.is_empty() && self.message.is_empty() && self.job.is_none() {
                    caption(ui, "还没有脚本。只用桌面分身可跳过这一步。");
                }
                if !full && self.connection.is_some() && !self.tasks.is_empty() {
                    caption(ui, "运行脚本需要在设置中开启完全访问。");
                }
                for task in &self.tasks {
                    controls::hairline(ui);
                    ui.horizontal(|ui| {
                        let width = (ui.available_width() - 136.).max(50.);
                        controls::left_label(
                            ui,
                            width,
                            surface::CONTROL,
                            egui::RichText::new(&task.name).strong(),
                        )
                        .on_hover_text(format!("{} · v{}", task.name, task.version));
                        if let Some(link) = &self.connection {
                            if link.permits(task) {
                                if ui
                                    .add_enabled(full && self.job.is_none(), primary(ui, "运行"))
                                    .clicked()
                                {
                                    self.review =
                                        Some(Review::Start(link.session.clone(), task.clone()));
                                }
                            } else {
                                caption(ui, "未授权");
                            }
                        }
                        if controls::outlined_pill(ui, "停用", false, self.job.is_none()).clicked()
                        {
                            self.review = Some(Review::Disable(task.clone()));
                        }
                    });
                }
            }
            if let Some(job) = &self.job {
                caption(
                    ui,
                    match job.kind {
                        Work::Connect => "正在核对分身授权…",
                        Work::Start => "正在启动…",
                        _ => "正在处理…",
                    },
                );
            } else if !self.message.is_empty() {
                caption(ui, &self.message);
            }
        });
    }

    pub(in crate::desktop) fn show_run(&mut self, ui: &mut Ui, full: bool) {
        if self.locked {
            ui.colored_label(controls::palette(ui).danger, &self.message);
            return;
        }
        let Some(run) = &self.run else {
            caption(ui, "暂无运行中的脚本");
            return;
        };
        let state = match (run.released, run.state.as_str()) {
            (true, "failed") => "运行失败，已释放",
            (true, _) => "已结束，已释放",
            (_, "running") => "运行中",
            (_, "stopping") => "正在停止",
            _ => "请在分身里确认键鼠已释放",
        };
        ui.label(format!("{} · {state}", run.name));
        if !run.released && run.state == "running" {
            if ui
                .add_enabled(
                    full && self.job.is_none(),
                    surface::Button::secondary(ui, "停止脚本"),
                )
                .clicked()
            {
                self.status(ui.ctx(), true);
            }
            if !full {
                caption(ui, "如需停止，请在分身里撤销授权。");
            }
        }
    }

    fn show_review(&mut self, ui: &mut Ui, full: bool) {
        let (task, action, hint) = match self.review.as_ref().unwrap() {
            Review::Start(_, t) => (t, "确认运行", "脚本将在分身中操作游戏，可能消耗资源。"),
            Review::Disable(t) => (t, "确认停用", "停用后此脚本将不能运行。"),
        };
        ui.strong(format!("{} · v{}", task.name, task.version));
        caption(ui, hint);
        ui.collapsing("核对脚本信息", |ui| {
            ui.label(&task.task_id);
            ui.label(&task.digest);
        });
        ui.horizontal(|ui| {
            if ui.add(primary(ui, action)).clicked() {
                self.confirm(ui.ctx(), full);
            }
            if controls::outlined_pill(ui, "取消", false, true).clicked() {
                self.review = None;
            }
        });
    }

    fn show_preview(&mut self, ui: &mut Ui) {
        let preview = self.preview.as_mut().unwrap();
        ui.strong(format!("{} · v{}", preview.task.name, preview.task.version));
        caption(
            ui,
            "仅安装可信程序。请粘贴从发布者另行取得的 SHA-256 校验码。",
        );
        ui.add(
            egui::TextEdit::singleline(&mut preview.trusted)
                .desired_width(f32::INFINITY)
                .hint_text("脚本包校验码"),
        );
        let ready = self.job.is_none();
        ui.horizontal(|ui| {
            if ui.add_enabled(ready, primary(ui, "校验并安装")).clicked() {
                self.install(ui.ctx());
            }
            if controls::outlined_pill(ui, "取消", false, ready).clicked() {
                self.preview = None;
                self.message.clear();
            }
        });
    }
}
