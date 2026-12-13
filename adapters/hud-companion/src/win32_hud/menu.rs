//! Popup menus share one Win32 owner and one lifecycle. No state lock during tracking.
use super::*;

struct Popup(HMENU);

impl Popup {
    fn item(&self, id: usize, label: &str, flags: u32) {
        unsafe { AppendMenuW(self.0, MF_STRING | flags, id, to_wide(label).as_ptr()) };
    }

    fn toggle(&self, id: usize, label: &str, checked: bool) {
        self.item(id, label, if checked { MF_CHECKED } else { 0 });
    }

    fn separator(&self) {
        unsafe { AppendMenuW(self.0, MF_SEPARATOR, 0, null()) };
    }
}

impl Drop for Popup {
    fn drop(&mut self) {
        unsafe { DestroyMenu(self.0) };
    }
}

fn show(owner: HWND, populate: impl FnOnce(&Popup)) {
    let handle = unsafe { CreatePopupMenu() };
    if handle.is_null() {
        return;
    }
    let menu = Popup(handle);
    populate(&menu);
    unsafe {
        let pt = cursor_position();
        SetForegroundWindow(owner);
        TrackPopupMenu(
            menu.0,
            TPM_RIGHTBUTTON | TPM_BOTTOMALIGN,
            pt.x,
            pt.y,
            0,
            owner,
            null(),
        );
        PostMessageW(owner, WM_NULL, 0, 0);
    }
}

pub(super) fn show_tray_menu() {
    let current = UI_CTX.with(|slot| {
        let mut borrow = slot.borrow_mut();
        let ctx = borrow.as_mut()?;
        let snap = {
            let mut state = ctx.state.lock().ok()?;
            state.reload_presets();
            state.reload_pets();
            state.snapshot()
        };
        ctx.preset_menu_names = snap.presets.iter().map(|p| p.name.clone()).collect();
        Some((ctx.tray_hwnd, snap))
    });
    let Some((owner, snap)) = current else { return };
    show(owner, |menu| {
        menu.item(ID_MENU_DAILY_LAUNCH, "▶ 一键启动今日护肝（全部预设）", 0);
        menu.separator();
        menu.toggle(
            ID_MENU_TOGGLE_DIALOG,
            "展开对话与监控面板",
            snap.dialog_open,
        );
        menu.item(ID_MENU_OPEN_SETTINGS, "个性化、换装与透明度设置…", 0);
        menu.toggle(
            ID_MENU_TOGGLE_SPEECH,
            "小人自动冒泡说话",
            snap.speech_enabled,
        );
        menu.toggle(
            ID_MENU_TOGGLE_CLICK_THROUGH,
            "对话框鼠标穿透（小人仍可点击）",
            snap.click_through,
        );
        menu.toggle(ID_MENU_TOGGLE_VISIBLE, "显示桌面小人与浮窗", snap.visible);
        let corner = format!("切换默认角落（当前：{}）", snap.corner.label_zh());
        menu.item(ID_MENU_CYCLE_CORNER, &corner, 0);
        menu.item(ID_MENU_CLEAR_CARDS, "清空所有状态卡片", 0);
        menu.separator();
        if snap.presets.is_empty() {
            menu.item(0, "未检测到 companion.json 启动预设", MF_GRAYED);
        }
        for (idx, preset) in snap.presets.iter().enumerate() {
            let label = if preset.description.is_empty() {
                format!("单独启动：{}", preset.name)
            } else {
                format!("单独启动：{}（{}）", preset.name, preset.description)
            };
            menu.item(ID_MENU_PRESET_BASE + idx, &label, 0);
        }
        menu.item(
            ID_MENU_RELOAD_CONFIG,
            "重新加载 companion.json / 桌宠目录",
            0,
        );
        menu.separator();
        let pct = ((f32::from(snap.opacity) / 255.0) * 100.0).round() as u32;
        let info = format!("{} · {} · {pct}%", snap.active_theme_label, snap.listen_url);
        menu.item(0, &info, MF_GRAYED);
        menu.item(ID_MENU_EXIT, "退出护肝酱 HUD", 0);
    });
}
