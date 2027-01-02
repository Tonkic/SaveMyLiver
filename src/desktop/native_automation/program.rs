use super::*;

impl Panel {
    pub(super) fn pick_program(&mut self) {
        if !self.busy()
            && let Some(exe) = rfd::FileDialog::new()
                .add_filter("已安装的助手", &["exe"])
                .pick_file()
        {
            self.message.clear();
            self.program = Some(ProgramDraft {
                exe,
                args: String::new(),
                review: None,
            });
        }
    }

    pub(super) fn show_program(&mut self, ui: &mut Ui) {
        let Some(draft) = &mut self.program else {
            return;
        };
        let ready = self.job.is_none();
        let mut next = false;
        let mut cancel = false;
        controls::card(ui, |ui| {
            ui.heading("登记已安装程序");
            ui.add_space(surface::GAP);
            if let Some(review) = &draft.review {
                ui.label(review.details());
                ui.label(format!("程序 SHA-256：{}", review.task.program_sha256));
                ui.label(format!(
                    "任务 v{} · {}",
                    review.task.version, review.task.digest
                ));
                ui.label("只登记你信任的助手。登记不会启动程序，也不会授予分身权限。");
            } else {
                ui.label(draft.exe.display().to_string());
                ui.add_space(surface::GAP);
                ui.add_enabled(
                    ready,
                    egui::TextEdit::singleline(&mut draft.args)
                        .desired_width(f32::INFINITY)
                        .hint_text("固定参数（可留空）"),
                )
                .on_hover_text("用空格分隔，支持英文字母、数字和 - _ . =。不要填写密码或令牌。");
            }
            ui.add_space(surface::GAP);
            ui.horizontal(|ui| {
                let label = if draft.review.is_some() {
                    "确认登记"
                } else {
                    "核对程序"
                };
                next = ui.add_enabled(ready, primary(ui, label)).clicked();
                cancel = controls::outlined_pill(ui, "取消", false, ready).clicked();
            });
        });
        if cancel {
            self.program = None;
            self.message.clear();
        } else if next {
            if let Some(review) = draft.review.take() {
                self.start(Work::Change, ui.ctx(), move || {
                    let store = Store::open()?;
                    store.register_program(&review)?;
                    Ok(Reply::List(store.list()?))
                });
            } else {
                let exe = draft.exe.clone();
                let args = draft.args.clone();
                self.start(Work::InspectProgram, ui.ctx(), move || {
                    Store::open()?
                        .preview_program(&exe, &args)
                        .map(Reply::Program)
                });
            }
        }
    }
}
