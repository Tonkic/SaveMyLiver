use super::*;
use egui_phosphor::regular as icon;

impl Panel {
    pub(in crate::desktop) fn show(&mut self, ui: &mut Ui, active: Option<u32>, full: bool) {
        ui.add_space(surface::GAP);
        ui.horizontal(|ui| {
            ui.heading("我的脚本");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if controls::icon_btn(ui, icon::ARROW_CLOCKWISE, "刷新脚本", !self.busy()) {
                    if let Some(id) = active.filter(|_| self.connection.is_some()) {
                        self.connect(ui.ctx(), id);
                    } else {
                        self.load(ui.ctx());
                    }
                }
                if ui
                    .add_enabled(!self.busy(), surface::Button::secondary(ui, "登记程序"))
                    .on_hover_text("选择已安装的助手 EXE，保留原工作目录")
                    .clicked()
                {
                    self.pick_program();
                }
                if (!self.tasks.is_empty() || !self.message.is_empty())
                    && ui
                        .add_enabled(!self.busy(), surface::Button::secondary(ui, "添加脚本"))
                        .clicked()
                {
                    self.add_script(ui.ctx());
                }
            });
        });
        ui.add_space(surface::GAP);

        if self.locked {
            self.show_status(ui);
            return;
        }
        if self.running() {
            self.show_run(ui, full);
            return;
        }
        if self.program.is_some() {
            self.show_program(ui);
        } else if self.preview.is_some() {
            self.show_preview(ui);
        } else if self.review.is_some() {
            self.show_review(ui, full);
        } else {
            self.show_tasks(ui, active, full);
            if self.run.as_ref().is_some_and(|run| run.released) {
                ui.add_space(surface::GAP);
                self.show_run(ui, full);
            }
        }

        if let Some(job) = &self.job {
            ui.add_space(surface::GAP);
            ui.label(match job.kind {
                Work::Connect => "正在核对分身授权…",
                Work::Start => "正在启动…",
                _ => "正在处理…",
            });
        } else if !self.message.is_empty() {
            ui.add_space(surface::GAP);
            self.show_status(ui);
        }
    }

    fn add_script(&mut self, ctx: &egui::Context) {
        if self.busy() {
            return;
        }
        let Some(dir) = rfd::FileDialog::new().pick_folder() else {
            return;
        };
        self.start(Work::Inspect, ctx, move || {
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

    fn show_tasks(&mut self, ui: &mut Ui, active: Option<u32>, full: bool) {
        if !self.tasks.is_empty()
            && let Some(id) = active
        {
            if let Some(link) = &self.connection {
                ui.label("已连接").on_hover_text(if link.frames {
                    "已授权查看画面"
                } else {
                    "未授权查看画面"
                });
            } else if ui
                .add_enabled(
                    self.job.is_none(),
                    primary(ui, "连接分身").sized(ui.available_width()),
                )
                .on_hover_text("先在分身中确认自动化授权，再核对本次可用的脚本")
                .clicked()
            {
                self.connect(ui.ctx(), id);
            }
            ui.add_space(surface::GAP);
        }

        if self.tasks.is_empty() && self.message.is_empty() && self.job.is_none() {
            controls::card(ui, |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(12.);
                    ui.label("还没有脚本");
                    ui.add_space(12.);
                    if ui
                        .add(primary(ui, "添加脚本").sized(ui.available_width().min(240.)))
                        .clicked()
                    {
                        self.add_script(ui.ctx());
                    }
                });
            });
            return;
        }

        if self.tasks.is_empty() {
            return;
        }
        if let Some(link) = &self.connection
            && self.tasks.iter().any(|t| link.permits(t))
        {
            if let Some(chosen) = &mut self.selection {
                let mut cancel = false;
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(
                            full && !chosen.is_empty() && self.job.is_none(),
                            primary(ui, format!("核对队列（{}）", chosen.len())),
                        )
                        .clicked()
                    {
                        self.review = Some(Review::Queue(link.session.clone(), chosen.clone()));
                    }
                    cancel = controls::outlined_pill(ui, "取消", false, true).clicked();
                });
                if cancel {
                    self.selection = None;
                    return;
                }
                let day = self
                    .weekday
                    .get_or_insert_with(crate::script_engine::calendar::today);
                ui.add_space(surface::GAP);
                ui.collapsing("每周计划", |ui| {
                    ui.horizontal_wrapped(|ui| {
                        for (i, name) in ["一", "二", "三", "四", "五", "六", "日"]
                            .into_iter()
                            .enumerate()
                        {
                            if ui.selectable_value(day, i, name).changed() {
                                self.calendar_message.clear();
                            }
                        }
                    });
                    ui.horizontal_wrapped(|ui| {
                        if controls::outlined_pill(ui, "载入当天", false, true).clicked() {
                            let result = Store::open()
                                .and_then(|store| store.day(*day, &link.approved))
                                .and_then(|items| {
                                    items
                                        .iter()
                                        .map(|item| {
                                            self.tasks
                                                .iter()
                                                .find(|t| {
                                                    t.task_id == item["task_id"]
                                                        && t.digest == item["digest"]
                                                })
                                                .cloned()
                                                .ok_or_else(|| anyhow::anyhow!("任务已变化"))
                                        })
                                        .collect::<Result<Vec<_>>>()
                                });
                            self.calendar_message = match result {
                                Ok(items) if items.is_empty() => {
                                    chosen.clear();
                                    "当天没有计划"
                                }
                                Ok(items) => {
                                    *chosen = items;
                                    "已载入，请核对顺序"
                                }
                                Err(_) => {
                                    chosen.clear();
                                    "无法载入，请核对脚本版本和分身授权"
                                }
                            }
                            .into();
                        }
                        let save = controls::outlined_pill(
                            ui,
                            "保存当天",
                            false,
                            full && !chosen.is_empty(),
                        )
                        .clicked();
                        let clear = controls::outlined_pill(ui, "清空当天", false, full).clicked();
                        if save || clear {
                            let mut items = Vec::new();
                            if save {
                                items.extend(
                                    chosen
                                        .iter()
                                        .map(|t| json!({"task_id":t.task_id,"digest":t.digest})),
                                );
                            }
                            self.calendar_message =
                                match crate::local_paths::access::require_full_access().and_then(
                                    |()| Store::open()?.save_day(*day, &Value::Array(items)),
                                ) {
                                    Ok(()) if clear => {
                                        chosen.clear();
                                        "已清空当天计划"
                                    }
                                    Ok(()) => "已保存，未启动脚本",
                                    Err(_) => "未能保存，请复核清单和权限",
                                }
                                .into();
                        }
                    });
                    if !self.calendar_message.is_empty() {
                        ui.label(&self.calendar_message);
                    }
                });
                ui.add_space(surface::GAP);
                controls::list_panel(ui, |ui| {
                    for task in self.tasks.iter().filter(|t| link.permits(t)) {
                        let index = chosen.iter().position(|t| t == task);
                        let mut on = index.is_some();
                        let label = index.map_or_else(
                            || task.name.clone(),
                            |n| format!("{}. {}", n + 1, task.name),
                        );
                        if ui
                            .add_enabled(
                                on || chosen.len() < 16,
                                egui::Checkbox::new(&mut on, label),
                            )
                            .changed()
                        {
                            if let Some(i) = index {
                                chosen.remove(i);
                            } else {
                                chosen.push(task.clone());
                            }
                        }
                        ui.add_space(8.);
                    }
                });
                return;
            }
            if ui
                .add_enabled(
                    full && self.job.is_none(),
                    primary(ui, "本机队列").sized(ui.available_width()),
                )
                .on_hover_text("按勾选顺序运行本次核准的脚本，最多 16 项，需要完全访问")
                .clicked()
            {
                self.selection = Some(Vec::new());
            }
            ui.add_space(surface::GAP);
        }
        let tasks = self.tasks.clone();
        controls::list_panel(ui, |ui| {
            for (index, task) in tasks.iter().enumerate() {
                if index > 0 {
                    controls::hairline(ui);
                }
                ui.horizontal(|ui| {
                    let reserve = if self.connection.is_some() { 160. } else { 80. };
                    controls::left_label(
                        ui,
                        (ui.available_width() - reserve).max(48.),
                        surface::CONTROL,
                        egui::RichText::new(&task.name).size(16.).strong(),
                    )
                    .on_hover_text(format!("{} · v{}", task.name, task.version));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let permitted = self
                            .connection
                            .as_ref()
                            .is_some_and(|link| link.permits(task));
                        if permitted {
                            if ui
                                .add_enabled(full && self.job.is_none(), primary(ui, "运行"))
                                .on_hover_text(if full {
                                    "核对后运行此脚本"
                                } else {
                                    "请在设置中开启完全访问"
                                })
                                .clicked()
                            {
                                let session = self
                                    .connection
                                    .as_ref()
                                    .map(|link| link.session.clone())
                                    .unwrap_or_default();
                                self.review = Some(Review::Start(session, task.clone()));
                            }
                        } else if self.connection.is_some() {
                            ui.label("待授权");
                        }
                        if controls::outlined_pill(ui, "停用", false, self.job.is_none())
                            .on_hover_text("停用此脚本，不会删除脚本文件")
                            .clicked()
                        {
                            self.review = Some(Review::Disable(task.clone()));
                        }
                    });
                });
                ui.add_space(8.);
            }
        });
    }

    fn show_status(&self, ui: &mut Ui) {
        ui.colored_label(controls::palette(ui).danger, &self.message);
    }

    pub(in crate::desktop) fn show_run(&mut self, ui: &mut Ui, full: bool) {
        if self.locked {
            self.show_status(ui);
            return;
        }
        let Some(run) = self.run.as_ref() else {
            ui.label("暂无运行中的脚本");
            return;
        };
        let released = run.released;
        let state = match (released, run.state.as_str()) {
            (true, "stopped") => "队列已停止，已释放",
            (true, "blocked") => "已释放，下一项未能启动，队列已结束",
            (true, "failed") => "运行失败，已释放",
            (true, _) => "已结束，已释放",
            (_, "running") => "运行中",
            (_, "stopping") if run.queue.is_some() => "正在停止队列，请在分身里核实释放",
            (_, "stopping") => "正在停止",
            _ => "请在分身里确认键鼠已释放",
        };
        let queued = run.queue.is_some();
        let stoppable =
            !released && (run.state == "running" || (queued && run.state == "awaiting_release"));
        let mut stop = false;
        controls::card(ui, |ui| {
            ui.heading(&run.name);
            ui.add_space(8.);
            ui.label(state);
            if stoppable {
                ui.add_space(16.);
                stop = ui
                    .add_enabled(
                        full && self.job.is_none(),
                        surface::Button::secondary(
                            ui,
                            if queued {
                                "停止队列"
                            } else {
                                "停止脚本"
                            },
                        ),
                    )
                    .on_hover_text(if full {
                        "停止任务并等待分身确认输入已释放"
                    } else {
                        "请在分身里撤销授权"
                    })
                    .clicked();
            }
            if let Some(queue) = &run.queue {
                ui.add_space(surface::GAP);
                controls::disclosure(
                    ui,
                    ("native_queue", &run.id),
                    "队列详情",
                    Some(&format!("分身 {}", run.session["session_id"])),
                    |ui| queue.show_rows(ui, &run.state),
                );
            }
        });
        if stop {
            self.status(ui.ctx(), true);
        }
    }

    fn show_review(&mut self, ui: &mut Ui, full: bool) {
        let (task, action, is_start) = match self.review.as_ref().unwrap() {
            Review::Queue(session, tasks) => {
                let mut confirm = false;
                let mut cancel = false;
                controls::card(ui, |ui| {
                    ui.heading(format!(
                        "分身 {} · {} 项脚本",
                        session["session_id"],
                        tasks.len()
                    ));
                    ui.add_space(8.);
                    ui.label("脚本可能操作游戏并消耗资源。按以下顺序运行，每项正常退出并在分身里确认释放后才会继续。失败或停止将取消剩余项。");
                    for (i, t) in tasks.iter().enumerate() {
                        ui.push_id(i, |ui| {
                            ui.collapsing(
                                format!("{}. {} · v{}", i + 1, t.name, t.version),
                                |ui| {
                                    ui.label(&t.task_id);
                                    ui.label(&t.digest);
                                },
                            );
                        });
                    }
                    ui.add_space(16.);
                    ui.horizontal(|ui| {
                        confirm = ui.add_enabled(full, primary(ui, "确认运行队列")).clicked();
                        cancel = controls::outlined_pill(ui, "返回", false, true).clicked();
                    });
                });
                if confirm {
                    self.confirm(ui.ctx(), full);
                } else if cancel {
                    self.review = None;
                }
                return;
            }
            Review::Start(_, task) => (task.clone(), "确认运行", true),
            Review::Disable(task) => (task.clone(), "确认停用", false),
        };
        let mut confirmed = false;
        let mut cancelled = false;
        controls::card(ui, |ui| {
            ui.heading(&task.name);
            ui.add_space(4.);
            ui.label(format!("版本 v{}", task.version));
            ui.add_space(16.);
            if is_start {
                ui.label(
                    "脚本将在桌面分身内运行，可能操作游戏并消耗资源。请核对名称、版本和资源预算。",
                );
                ui.collapsing("校验信息", |ui| {
                    ui.label(&task.digest);
                });
            } else {
                ui.label("停用后，此脚本将不能运行。");
                ui.label("脚本文件不会被删除。");
            }
            ui.add_space(16.);
            ui.horizontal(|ui| {
                confirmed = ui
                    .add_enabled(!is_start || full, primary(ui, action))
                    .clicked();
                cancelled = controls::outlined_pill(ui, "取消", false, true).clicked();
            });
        });
        if confirmed {
            self.confirm(ui.ctx(), full);
        } else if cancelled {
            self.review = None;
        }
    }

    fn show_preview(&mut self, ui: &mut Ui) {
        let Some(preview) = self.preview.as_ref() else {
            return;
        };
        let name = preview.task.name.clone();
        let version = preview.task.version;
        let mut install = false;
        let mut cancel = false;
        controls::card(ui, |ui| {
            ui.heading(name);
            ui.add_space(4.);
            ui.label(format!("版本 v{version}"));
            ui.add_space(16.);
            ui.label("安装前请粘贴从发布者另行取得的 SHA-256 校验码。");
            ui.add_space(8.);
            if let Some(preview) = self.preview.as_mut() {
                ui.add(
                    egui::TextEdit::singleline(&mut preview.trusted)
                        .desired_width(f32::INFINITY)
                        .hint_text("SHA-256 校验码"),
                );
            }
            ui.add_space(16.);
            let ready = self.job.is_none();
            ui.horizontal(|ui| {
                install = ui.add_enabled(ready, primary(ui, "校验并安装")).clicked();
                cancel = controls::outlined_pill(ui, "取消", false, ready).clicked();
            });
        });
        if install {
            self.install(ui.ctx());
        } else if cancel {
            self.preview = None;
            self.message.clear();
        }
    }
}

impl Progress {
    fn show_rows(&self, ui: &mut Ui, state: &str) {
        for (index, (task, status)) in self.rows(state).enumerate() {
            ui.horizontal(|ui| {
                let label = egui::RichText::new(format!("{}. {}", index + 1, task.name)).size(16.);
                let width = (ui.available_width() - 92.).max(48.);
                controls::left_label(ui, width, 28., label).on_hover_text(format!(
                    "{} · v{}\n任务 ID：{}\n摘要：{}",
                    task.name, task.version, task.task_id, task.digest
                ));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(egui::RichText::new(status).size(14.));
                });
            });
        }
    }
}
