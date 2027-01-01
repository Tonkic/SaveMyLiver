//! The child opens a local choice, never the elevated manager. The choice
//! does not itself grant any right: each service repeats its own checks.
use super::{caption, egui, primary, surface, theme_mode};
use anyhow::{Result, ensure};
use std::{cell::Cell, rc::Rc};

#[derive(Clone, Copy, Default)]
enum Access {
    #[default]
    Cancel,
    Inventory,
    Automation,
}

struct Choice(Rc<Cell<Access>>);
impl eframe::App for Choice {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.add_space(8.);
            ui.heading("允许主桌面做什么？");
            ui.add_space(10.);
            let width = ui.available_width();
            if ui.add(primary(ui, "启用自动化").sized(width)).clicked() {
                self.0.set(Access::Automation);
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            caption(ui, "下一步选择允许的脚本和画面，最多 30 分钟。");
            ui.add_space(10.);
            if ui
                .add(surface::Button::secondary(ui, "仅查看窗口").sized(width))
                .clicked()
            {
                self.0.set(Access::Inventory);
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            caption(ui, "仅提供窗口清单，最多 5 分钟，不截图、不操作。");
            ui.add_space(10.);
            if ui.button("取消").clicked() {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        });
    }
}

pub(crate) fn choose_child_access() -> Result<()> {
    ensure!(crate::native_session::in_child(), "请在分身中打开护肝酱");
    let choice = Rc::new(Cell::new(Access::Cancel));
    let answer = choice.clone();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_icon(super::app_icon())
            .with_inner_size([390., 260.])
            .with_min_inner_size([360., 260.]),
        persist_window: false,
        ..Default::default()
    };
    eframe::run_native(
        "护肝酱 · 分身授权",
        options,
        Box::new(move |cc| {
            theme_mode(&cc.egui_ctx, false);
            Ok(Box::new(Choice(answer)))
        }),
    )
    .map_err(|e| anyhow::anyhow!("分身授权窗口启动失败：{e}"))?;
    match choice.get() {
        Access::Cancel => Ok(()),
        Access::Inventory => crate::native_session::offer_agent(),
        // WGC owns its own apartment, independent of the closed UI thread.
        Access::Automation => std::thread::Builder::new()
            .name("native-service".into())
            .spawn(crate::native_host::offer)?
            .join()
            .map_err(|_| anyhow::anyhow!("分身服务中断"))?,
    }
}
