//! Same-privilege controller for the child agent. Never go through the
//! manager's UAC relaunch, update bootstrap, tray or controller discovery.
use super::{egui, native_automation::Panel};
use anyhow::{Result, ensure};
use windows_sys::Win32::{
    System::RemoteDesktop::{ProcessIdToSessionId, WTSGetActiveConsoleSessionId},
    UI::Shell::IsUserAnAdmin,
};

fn eligible(console: u32, current: Option<u32>, elevated: bool) -> bool {
    !elevated && (1..u32::MAX).contains(&console) && current == Some(console)
}

pub(crate) fn open_native_panel() -> Result<()> {
    let mut session = 0;
    // Determine our own session, never connect to or activate a desktop.
    let (console, current, elevated) = unsafe {
        (
            WTSGetActiveConsoleSessionId(),
            (ProcessIdToSessionId(std::process::id(), &mut session) != 0).then_some(session),
            IsUserAnAdmin() != 0,
        )
    };
    ensure!(
        eligible(console, current, elevated),
        "请在主桌面的普通权限终端打开原生任务面板"
    );
    let full = crate::repair::is_full_access()?;
    let title = "护肝酱 · 原生分身自动化";
    let options = eframe::NativeOptions {
        viewport: super::manager_window()
            .with_title(title)
            .with_inner_size([540.0, 680.0]),
        persist_window: false,
        ..Default::default()
    };
    eframe::run_native(
        title,
        options,
        Box::new(move |cc| {
            super::theme_mode(&cc.egui_ctx, false);
            Ok(Box::new(NativePanel {
                panel: Panel::default(),
                full,
            }))
        }),
    )
    .map_err(|error| anyhow::anyhow!("原生任务面板：{error}"))
}

struct NativePanel {
    panel: Panel,
    full: bool,
}

impl eframe::App for NativePanel {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        egui::CentralPanel::default().show(ctx, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                ui.heading("原生分身自动化");
                self.panel.show(ui, self.full);
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn controller_only_accepts_the_ordinary_console_user() {
        assert!(eligible(3, Some(3), false));
        assert!(!eligible(3, Some(3), true));
        assert!(!eligible(3, Some(4), false));
        assert!(!eligible(3, None, false));
        for id in [0, u32::MAX] {
            assert!(!eligible(id, Some(id), false));
        }
    }
}
