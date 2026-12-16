//! Popup menus share one Win32 owner and one lifecycle. No state lock during tracking.
use super::*;
use crate::desktop::{self, Action};

const MF_POPUP: u32 = 0x10;
const TPM_RETURNCMD: u32 = 0x0100;
const TPM_NONOTIFY: u32 = 0x0080;
const ID_MENU_GUIDE: usize = 1014;
const ID_MENU_DOWNLOAD: usize = 1015;
const ID_MENU_REVIEW_DAILY: usize = 1016;

struct Popup(HMENU);

impl Popup {
    fn item(&self, id: usize, label: &str, flags: u32) {
        unsafe { AppendMenuW(self.0, MF_STRING | flags, id, to_wide(label).as_ptr()) };
    }

    fn toggle(&self, id: usize, label: &str, checked: bool) {
        self.item(id, label, if checked { MF_CHECKED } else { 0 });
    }

    fn submenu(&self, label: &str, fill: impl FnOnce(&Popup)) {
        let handle = unsafe { CreatePopupMenu() };
        if handle.is_null() {
            return;
        }
        let child = Popup(handle);
        fill(&child);
        if unsafe { AppendMenuW(self.0, MF_POPUP, handle as usize, to_wide(label).as_ptr()) } != 0 {
            // DestroyMenu on the parent releases all attached submenus.
            std::mem::forget(child);
        }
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

fn show(owner: HWND, populate: impl FnOnce(&Popup)) -> usize {
    let handle = unsafe { CreatePopupMenu() };
    if handle.is_null() {
        return 0;
    }
    let menu = Popup(handle);
    populate(&menu);
    unsafe {
        let pt = cursor_position();
        SetForegroundWindow(owner);
        let selected = TrackPopupMenu(
            menu.0,
            TPM_RIGHTBUTTON | TPM_BOTTOMALIGN | TPM_RETURNCMD | TPM_NONOTIFY,
            pt.x,
            pt.y,
            0,
            owner,
            null(),
        );
        PostMessageW(owner, WM_NULL, 0, 0);
        selected as usize
    }
}

fn channel_label(name: &str) -> String {
    name.chars()
        .filter(|c| !c.is_control())
        .take(64)
        .collect::<String>()
        .replace('&', "&&")
}

pub(super) const GAMES: [(&str, &str); 4] = [
    ("hsr", "崩坏：星穹铁道"),
    ("zzz", "绝区零"),
    ("ef", "明日方舟：终末地"),
    ("ww", "鸣潮"),
];
fn channel_items(
    choices: &Popup,
    settings: &desktop::Settings,
    game: &'static str,
    bind: &mut impl FnMut(Action) -> usize,
) {
    let current = settings
        .current
        .get(game)
        .map(|s| s.strip_prefix("yomori:").unwrap_or(s));
    for (key, name) in settings.channels.iter().take(4096) {
        let caption = if name == key {
            channel_label(key)
        } else {
            format!("{} · {}", channel_label(name), channel_label(key))
        };
        choices.toggle(
            bind(Action::Bind(game, key.clone())),
            &caption,
            current == Some(key.as_str()),
        );
    }
}

pub(super) fn choose_channel(game: &'static str) {
    let Some(owner) = UI_CTX.with(|slot| slot.borrow().as_ref().map(|ctx| ctx.tray_hwnd)) else {
        return;
    };
    let Some((_, settings)) = desktop::snapshot() else {
        return;
    };
    if settings.channels.is_empty() {
        return;
    }
    let mut actions = Vec::new();
    let id = show(owner, |menu| {
        channel_items(menu, &settings, game, &mut |action| {
            actions.push(action);
            actions.len()
        })
    });
    if id > 0 && id <= actions.len() {
        desktop::request(actions.swap_remove(id - 1));
    }
}

pub(super) fn needs_setup(snap: &HudSnapshot) -> bool {
    snap.yomori_status.is_some() && snap.presets.is_empty()
}

fn populate(menu: &Popup, snap: &HudSnapshot) {
    if needs_setup(snap) {
        menu.item(ID_MENU_SETUP_DAILY, "配置每日", 0);
    } else if !snap.presets.is_empty() {
        menu.item(ID_MENU_DAILY_LAUNCH, "一键启动", 0);
    }
    if !snap.visible {
        menu.item(ID_MENU_TOGGLE_VISIBLE, "显示桌宠与浮窗", 0);
    } else if snap.pet == "none" {
        if snap.available_pets.iter().any(|p| p.id != "none") {
            menu.item(ID_MENU_RESTORE_PET, "恢复桌面小人", 0);
        }
    } else {
        menu.item(
            ID_MENU_TOGGLE_DIALOG,
            if snap.dialog_open {
                "收起面板"
            } else {
                "展开面板"
            },
            0,
        );
    }
    menu.item(ID_MENU_OPEN_SETTINGS, "设置", 0);
    menu.submenu("更多", |more| {
        if snap.visible {
            more.item(ID_MENU_TOGGLE_VISIBLE, "隐藏桌宠与浮窗", 0);
        }
        if snap.click_through {
            more.item(ID_MENU_TOGGLE_CLICK_THROUGH, "关闭穿透", 0);
        }
        more.item(
            ID_MENU_CYCLE_CORNER,
            &format!("切换角落（{}）", snap.corner.label_zh()),
            0,
        );
        more.item(ID_MENU_RELOAD_CONFIG, "重载配置", 0);
        if snap.yomori_status.is_some() {
            more.item(ID_MENU_REVIEW_DAILY, "预检并确认每日队列…", 0);
            more.item(ID_MENU_GUIDE, "复制 AI 每日配置提示词", 0);
            if desktop::snapshot().is_some_and(|(_, s)| s.channels.is_empty()) {
                more.item(ID_MENU_DOWNLOAD, "Yomori 官方发布页…", 0);
            }
        }
        if snap.presets.len() > 1 {
            more.submenu("单独启动", |items| {
                for (i, preset) in snap.presets.iter().enumerate() {
                    items.item(ID_MENU_PRESET_BASE + i, &channel_label(&preset.name), 0);
                }
            });
        }
    });
    menu.separator();
    menu.item(ID_MENU_EXIT, "退出", 0);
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
    match show(owner, |menu| populate(menu, &snap)) {
        0 => (),
        ID_MENU_GUIDE => desktop::request(Action::Guide),
        ID_MENU_REVIEW_DAILY => desktop::request(Action::Daily),
        ID_MENU_DOWNLOAD => desktop::request(Action::Download),
        selected => handle_command(selected),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[link(name = "user32")]
    extern "system" {
        fn GetSubMenu(menu: HMENU, position: i32) -> HMENU;
        fn GetMenuItemCount(menu: HMENU) -> i32;
        fn GetMenuItemID(menu: HMENU, position: i32) -> u32;
        fn GetMenuState(menu: HMENU, id: u32, flags: u32) -> u32;
    }

    #[test]
    fn installed_menu_stays_compact() {
        let mut snap = crate::state::HudState::new(String::new(), None, true, false).snapshot();
        snap.pet = "custom:HuGanJiang".into();
        snap.yomori_status = Some("正在检测".into());
        snap.presets.clear();
        for expected in [ID_MENU_SETUP_DAILY, ID_MENU_DAILY_LAUNCH] {
            let menu = Popup(unsafe { CreatePopupMenu() });
            populate(&menu, &snap);
            unsafe {
                assert_eq!(GetMenuItemCount(menu.0), 6); // five entries plus separator
                assert_eq!(GetMenuItemID(menu.0, 0) as usize, expected);
                assert!(!GetSubMenu(menu.0, 3).is_null());
                assert_eq!(GetMenuItemID(menu.0, 5) as usize, ID_MENU_EXIT);
            }
            snap.presets.push(crate::state::PresetSummary {
                name: "daily".into(),
                description: String::new(),
                exe_exists: true,
                tcp_probe: None,
            });
        }
    }

    #[test]
    fn channel_choices_freeze_bindings() {
        let mut view = desktop::Settings::default();
        view.channels.insert("A".into(), "测试 & 演示".into());
        view.current.insert("ww".into(), "yomori:A".into());
        for (game, _) in GAMES {
            let choices = Popup(unsafe { CreatePopupMenu() });
            let mut actions = Vec::new();
            channel_items(&choices, &view, game, &mut |action| {
                actions.push(action);
                actions.len()
            });
            assert!(matches!(&actions[0],Action::Bind(key,ch) if *key==game && ch=="A"));
            assert_eq!(
                unsafe { GetMenuState(choices.0, 1, 0) } & MF_CHECKED != 0,
                game == "ww"
            );
        }
        assert_eq!(channel_label("A&B"), "A&&B");
    }
}
