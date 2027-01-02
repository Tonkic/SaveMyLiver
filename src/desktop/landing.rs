//! Home selects a session. All task setup lives on the separate Scripts page.
use super::*;

impl Desktop {
    fn route_ready(&self) -> bool {
        self.home.is_welcome()
            && self.job.is_none()
            && self.confirm.is_none()
            && !self.automation.busy()
            && !self.daily_running()
    }

    fn route_changed(&mut self, result: Result<()>) {
        match result {
            Ok(()) => {
                self.reset_route_checks();
                self.multi_view.leave();
                self.message.clear();
            }
            Err(e) => self.message = format!("未切换分身方式：{e}"),
        }
    }

    pub(super) fn session_preferences(&mut self, ui: &mut Ui) {
        ui.spacing_mut().item_spacing.y = 16.;
        ui.add_enabled_ui(self.route_ready(), |ui| {
            if ui
                .add(surface::Button::secondary(ui, "重新查看首次引导").sized(ui.available_width()))
                .clicked()
            {
                self.session.choosing = true;
                self.page = HOME;
            }
            if !self.session.legacy()
                && ui
                    .add(surface::Button::secondary(ui, "使用原有通道").sized(ui.available_width()))
                    .clicked()
            {
                let result = self.session.use_legacy();
                self.route_changed(result);
                if self.session.legacy() {
                    self.page = SCRIPTS;
                    self.check_yomori(true);
                }
            }
        });
    }

    fn brand(&mut self, ui: &mut Ui, size: f32) {
        let image = self.brand_avatar(ui.ctx()).id();
        ui.add(egui::Image::new((image, vec2(size, size))));
    }

    fn first_visit(&mut self, ui: &mut Ui) {
        let compact = ui.ctx().screen_rect().height() < 560.;
        let width = (ui.available_width() - 28.).clamp(180., 312.);
        ui.vertical_centered(|ui| {
            ui.add_space(if compact { 14. } else { 62. });
            self.brand(ui, if compact { 72. } else { 108. });
            ui.add_space(18.);
            ui.label(RichText::new("选择分身方式").size(24.).strong());
            ui.add_space(if compact { 20. } else { 32. });
            ui.add_enabled_ui(self.route_ready(), |ui| {
                let native = ui
                    .add(primary(ui, "桌面分身").sized(width))
                    .on_hover_text("在当前账户下打开一个独立桌面")
                    .clicked();
                ui.add_space(16.);
                let multi = ui
                    .add(surface::Button::secondary(ui, "多开").sized(width))
                    .on_hover_text("查看本机的其他 Windows 会话")
                    .clicked();
                if native || multi {
                    let result = self.session.choose_route(multi);
                    self.route_changed(result);
                    ui.ctx().request_repaint();
                }
            });
        });
    }

    pub(super) fn landing(&mut self, ui: &mut Ui) {
        if self.session.choosing {
            self.first_visit(ui);
            return;
        }
        ui.add_space(6.);
        let changed = ui
            .add_enabled_ui(self.route_ready(), |ui| self.session.selector(ui))
            .inner;
        match changed {
            Ok(true) => {
                self.route_changed(Ok(()));
                ui.ctx().request_repaint();
            }
            Err(e) => self.route_changed(Err(e)),
            Ok(false) => (),
        }
        ui.add_space(24.);
        if self.session.multi() {
            self.multi_view.show(ui);
            return;
        }
        if self.session.legacy() {
            controls::card(ui, |ui| {
                ui.heading("原有通道");
                ui.add_space(16.);
                if ui
                    .add(primary(ui, "查看通道").sized(ui.available_width()))
                    .clicked()
                {
                    self.page = 0;
                }
            });
            return;
        }
        if self.job.is_some() && matches!(self.job_kind, JobKind::Environment) {
            ui.spinner();
            ui.label("正在切换环境");
            return;
        }
        let compact = ui.ctx().screen_rect().height() < 560.;
        if !compact && !self.session.requires_attention() {
            ui.vertical_centered(|ui| {
                ui.add_space(30.);
                self.brand(ui, 102.);
                ui.add_space(24.);
            });
        }
        let allow_change = !self.standalone_pet && self.route_ready();
        match self.session.native_card(ui, allow_change) {
            Ok(Some((direction, activation))) if allow_change => {
                self.start_kind(JobKind::Environment, false, move || {
                    crate::native_session::request_transition(direction, activation)
                });
            }
            Ok(_) => (),
            Err(e) => {
                self.message = "无法打开桌面分身".into();
                self.result = Some(format!("{e:#}"));
                self.detail = self.result.clone();
            }
        }
    }

    pub(super) fn scripts_page(&mut self, ui: &mut Ui) {
        if self.session.legacy() {
            self.legacy_scripts(ui);
        } else {
            self.automation
                .show(ui, self.session.active_id(), self.full_access);
        }
        if self.home.is_welcome() && !self.automation.busy() {
            ui.add_space(20.);
            controls::list_panel(ui, |ui| {
                section(ui, "辅助脚本", icon::STACK, |ui| self.scripts(ui))
            });
        }
    }
}

impl Desktop {
    pub(super) fn show_guide(&mut self, ctx: &egui::Context) {
        if !self.guide_open {
            return;
        }
        egui::Window::new("使用引导").open(&mut self.guide_open).collapsible(false)
            .max_width((ctx.screen_rect().width() - 48.).min(360.)).vscroll(true).show(ctx, |ui| {
                ui.spacing_mut().item_spacing.y=12.;
                ui.strong("1　选择分身方式");
                ui.label("只需要一个独立桌面，选「桌面分身」。要查看本机的多个 Windows 会话，选「多开」。");
                ui.strong("2　打开分身");
                ui.label("选择「打开桌面分身」并确认。分身与主桌面共享账户和文件。多开只在支持并发会话的系统上提供登录入口，由你本人登录，不支持运行脚本。");
                ui.strong("3　运行脚本（可选）");
                ui.label("先在「脚本」页登记已安装的助手或添加脚本包。打开桌面分身时选「是」，在分身内核准。回到「脚本」页选「连接分身」，核对后再运行。进度在「监控」页查看。");
            });
    }
}
