//! Native Windows notification-area (system tray) icon for SaveMyLiver.
//! Uses Win32 `Shell_NotifyIconW` on a dedicated hidden message window thread so
//! the tray icon stays responsive, survives Explorer restarts (`TaskbarCreated`),
//! and cleans up reliably on exit without adding external dependencies.

use eframe::egui;
use std::{
    env,
    mem::size_of,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicIsize, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    thread::{self, JoinHandle},
};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM},
        UI::{
            Shell::{
                ExtractIconExW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY,
                NOTIFYICONDATAW, Shell_NotifyIconW,
            },
            WindowsAndMessaging::{
                AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyIcon,
                DestroyMenu, DestroyWindow, DispatchMessageW, GWLP_USERDATA, GWLP_WNDPROC,
                GetCursorPos, GetMessageW, GetWindowLongPtrW, HICON, MF_DEFAULT, MF_SEPARATOR,
                MF_STRING, MSG, PostMessageW, PostQuitMessage, RegisterWindowMessageW,
                SetForegroundWindow, SetMenuDefaultItem, SetWindowLongPtrW, TPM_BOTTOMALIGN,
                TPM_LEFTALIGN, TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenu, TranslateMessage,
                WINDOW_EX_STYLE, WM_APP, WM_CLOSE, WM_CONTEXTMENU, WM_DESTROY, WM_LBUTTONDBLCLK,
                WM_LBUTTONUP, WM_NULL, WM_RBUTTONUP, WS_OVERLAPPED,
            },
        },
    },
    core::{HSTRING, PCWSTR, w},
};

const WM_TRAY_ICON: u32 = WM_APP + 1;
const WM_TRAY_UPDATE_TIP: u32 = WM_APP + 2;
const WM_TRAY_UPDATE_PET: u32 = WM_APP + 3;
const TRAY_ICON_ID: u32 = 1;

const CMD_OPEN: usize = 1001;
const CMD_MONITOR: usize = 1002;
const CMD_COMMUNITY: usize = 1003;
const CMD_SETTINGS: usize = 1004;
const CMD_TOGGLE_PET: usize = 1005;
const CMD_EXIT: usize = 1006;

const TIP_IDLE: &str = "护肝酱 · SaveMyLiver（运行中）";
const TIP_BUSY: &str = "护肝酱 · SaveMyLiver（活动执行中）";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum TrayAction {
    ShowManager,
    ShowPage(usize),
    TogglePet,
    Exit,
}

fn command_to_action(cmd: usize) -> Option<TrayAction> {
    match cmd {
        CMD_OPEN => Some(TrayAction::ShowManager),
        CMD_MONITOR => Some(TrayAction::ShowPage(0)),
        CMD_COMMUNITY => Some(TrayAction::ShowPage(1)),
        CMD_SETTINGS => Some(TrayAction::ShowPage(2)),
        CMD_TOGGLE_PET => Some(TrayAction::TogglePet),
        CMD_EXIT => Some(TrayAction::Exit),
        _ => None,
    }
}

fn encode_tip(text: &str) -> [u16; 128] {
    let mut buf = [0u16; 128];
    for (slot, unit) in buf.iter_mut().take(127).zip(text.encode_utf16()) {
        *slot = unit;
    }
    buf
}

fn load_small_app_icon() -> HICON {
    let Ok(exe) = env::current_exe() else {
        return HICON::default();
    };
    let path = HSTRING::from(exe.as_os_str());
    let mut small = HICON::default();
    unsafe {
        let count = ExtractIconExW(&path, 0, None, Some(&mut small), 1);
        if count > 0 { small } else { HICON::default() }
    }
}

fn notify_data(hwnd: HWND, hicon: HICON, tip: &str) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: TRAY_ICON_ID,
        uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
        uCallbackMessage: WM_TRAY_ICON,
        hIcon: hicon,
        szTip: encode_tip(tip),
        ..Default::default()
    }
}

struct WindowContext {
    tx: Sender<TrayAction>,
    egui_ctx: egui::Context,
    hicon: HICON,
    taskbar_created_msg: u32,
    busy: bool,
    pet_enabled: bool,
}

impl WindowContext {
    fn emit(&self, action: TrayAction) {
        let _ = self.tx.send(action);
        self.egui_ctx.request_repaint();
    }

    fn current_tip(&self) -> &'static str {
        if self.busy { TIP_BUSY } else { TIP_IDLE }
    }

    fn add_icon(&self, hwnd: HWND) {
        let data = notify_data(hwnd, self.hicon, self.current_tip());
        unsafe {
            let _ = Shell_NotifyIconW(NIM_ADD, &data);
        }
    }

    fn update_tip(&self, hwnd: HWND) {
        let data = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: TRAY_ICON_ID,
            uFlags: NIF_TIP,
            szTip: encode_tip(self.current_tip()),
            ..Default::default()
        };
        unsafe {
            let _ = Shell_NotifyIconW(NIM_MODIFY, &data);
        }
    }

    fn remove_icon(&self, hwnd: HWND) {
        let data = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: TRAY_ICON_ID,
            ..Default::default()
        };
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &data);
        }
    }

    fn show_context_menu(&self, hwnd: HWND) {
        unsafe {
            let Ok(menu) = CreatePopupMenu() else {
                return;
            };
            let _ = AppendMenuW(menu, MF_STRING | MF_DEFAULT, CMD_OPEN, w!("打开主管理器"));
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
            let _ = AppendMenuW(menu, MF_STRING, CMD_MONITOR, w!("运行监控"));
            let _ = AppendMenuW(menu, MF_STRING, CMD_COMMUNITY, w!("社区"));
            let _ = AppendMenuW(menu, MF_STRING, CMD_SETTINGS, w!("设置"));
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
            let pet_label = if self.pet_enabled {
                w!("隐藏 2D 桌宠")
            } else {
                w!("显示 2D 桌宠")
            };
            let _ = AppendMenuW(menu, MF_STRING, CMD_TOGGLE_PET, pet_label);
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
            let _ = AppendMenuW(menu, MF_STRING, CMD_EXIT, w!("退出护肝酱"));
            let _ = SetMenuDefaultItem(menu, CMD_OPEN as u32, 0);

            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            let _ = SetForegroundWindow(hwnd);
            let selected = TrackPopupMenu(
                menu,
                TPM_LEFTALIGN | TPM_BOTTOMALIGN | TPM_RIGHTBUTTON | TPM_RETURNCMD,
                pt.x,
                pt.y,
                Some(0),
                hwnd,
                None,
            );
            let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
            let _ = DestroyMenu(menu);

            if let Some(action) = command_to_action(selected.0 as usize) {
                self.emit(action);
            }
        }
    }
}

unsafe extern "system" fn tray_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe {
        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut WindowContext;
        if let Some(state) = ptr.as_mut() {
            if state.taskbar_created_msg != 0 && msg == state.taskbar_created_msg {
                state.add_icon(hwnd);
                return LRESULT(0);
            }
            match msg {
                WM_TRAY_ICON => {
                    let event = (lparam.0 as u32) & 0xFFFF;
                    match event {
                        WM_LBUTTONUP | WM_LBUTTONDBLCLK => state.emit(TrayAction::ShowManager),
                        WM_RBUTTONUP | WM_CONTEXTMENU => state.show_context_menu(hwnd),
                        _ => {}
                    }
                    return LRESULT(0);
                }
                WM_TRAY_UPDATE_TIP => {
                    state.busy = wparam.0 != 0;
                    state.update_tip(hwnd);
                    return LRESULT(0);
                }
                WM_TRAY_UPDATE_PET => {
                    state.pet_enabled = wparam.0 != 0;
                    return LRESULT(0);
                }
                WM_CLOSE => {
                    state.remove_icon(hwnd);
                    let _ = DestroyWindow(hwnd);
                    return LRESULT(0);
                }
                WM_DESTROY => {
                    state.remove_icon(hwnd);
                    if !state.hicon.is_invalid() {
                        let _ = DestroyIcon(state.hicon);
                    }
                    SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                    drop(Box::from_raw(ptr));
                    PostQuitMessage(0);
                    return LRESULT(0);
                }
                _ => {}
            }
        }
        DefWindowProcW(hwnd, msg, wparam, lparam)
    }
}

pub(super) struct TrayIcon {
    rx: Receiver<TrayAction>,
    hwnd: Arc<AtomicIsize>,
    stopping: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    last_busy: bool,
    last_pet_enabled: bool,
}

impl TrayIcon {
    pub(super) fn spawn(egui_ctx: egui::Context, pet_enabled: bool) -> Self {
        let (tx, rx) = mpsc::channel();
        let hwnd_slot = Arc::new(AtomicIsize::new(0));
        let hwnd_worker = hwnd_slot.clone();
        let stopping = Arc::new(AtomicBool::new(false));
        let stopping_worker = stopping.clone();

        let thread = thread::spawn(move || unsafe {
            if stopping_worker.load(Ordering::SeqCst) {
                return;
            }
            let Ok(hwnd) = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                w!("护肝酱托盘"),
                WS_OVERLAPPED,
                0,
                0,
                0,
                0,
                None,
                None,
                None,
                None,
            ) else {
                return;
            };
            hwnd_worker.store(hwnd.0 as isize, Ordering::SeqCst);
            if stopping_worker.load(Ordering::SeqCst) {
                let _ = DestroyWindow(hwnd);
                hwnd_worker.store(0, Ordering::SeqCst);
                return;
            }

            let taskbar_created_msg = RegisterWindowMessageW(w!("TaskbarCreated"));
            let hicon = load_small_app_icon();
            let ctx = Box::new(WindowContext {
                tx,
                egui_ctx,
                hicon,
                taskbar_created_msg,
                busy: false,
                pet_enabled,
            });
            let raw = Box::into_raw(ctx);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, raw as isize);
            SetWindowLongPtrW(hwnd, GWLP_WNDPROC, tray_wnd_proc as *const () as isize);
            (*raw).add_icon(hwnd);

            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            hwnd_worker.store(0, Ordering::SeqCst);
        });

        Self {
            rx,
            hwnd: hwnd_slot,
            stopping,
            thread: Some(thread),
            last_busy: false,
            last_pet_enabled: pet_enabled,
        }
    }

    pub(super) fn tray_hwnd(&self) -> isize {
        self.hwnd.load(Ordering::Acquire)
    }

    pub(super) fn poll(&self) -> Vec<TrayAction> {
        let mut actions = Vec::new();
        while let Ok(action) = self.rx.try_recv() {
            actions.push(action);
        }
        actions
    }

    pub(super) fn set_busy(&mut self, busy: bool) {
        if self.last_busy == busy {
            return;
        }
        let raw = self.hwnd.load(Ordering::Acquire);
        if raw != 0 {
            self.last_busy = busy;
            unsafe {
                let _ = PostMessageW(
                    Some(HWND(raw as *mut _)),
                    WM_TRAY_UPDATE_TIP,
                    WPARAM(usize::from(busy)),
                    LPARAM(0),
                );
            }
        }
    }

    pub(super) fn set_pet_enabled(&mut self, pet_enabled: bool) {
        if self.last_pet_enabled == pet_enabled {
            return;
        }
        let raw = self.hwnd.load(Ordering::Acquire);
        if raw != 0 {
            self.last_pet_enabled = pet_enabled;
            unsafe {
                let _ = PostMessageW(
                    Some(HWND(raw as *mut _)),
                    WM_TRAY_UPDATE_PET,
                    WPARAM(usize::from(pet_enabled)),
                    LPARAM(0),
                );
            }
        }
    }
}

impl Drop for TrayIcon {
    fn drop(&mut self) {
        self.stopping.store(true, Ordering::SeqCst);
        let raw = self.hwnd.load(Ordering::SeqCst);
        if raw != 0 {
            unsafe {
                let _ = PostMessageW(Some(HWND(raw as *mut _)), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
        }
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tray_menu_commands_map_to_expected_actions() {
        assert_eq!(command_to_action(CMD_OPEN), Some(TrayAction::ShowManager));
        assert_eq!(
            command_to_action(CMD_MONITOR),
            Some(TrayAction::ShowPage(0))
        );
        assert_eq!(
            command_to_action(CMD_COMMUNITY),
            Some(TrayAction::ShowPage(1))
        );
        assert_eq!(
            command_to_action(CMD_SETTINGS),
            Some(TrayAction::ShowPage(2))
        );
        assert_eq!(
            command_to_action(CMD_TOGGLE_PET),
            Some(TrayAction::TogglePet)
        );
        assert_eq!(command_to_action(CMD_EXIT), Some(TrayAction::Exit));
        assert_eq!(command_to_action(0), None);
    }

    #[test]
    fn tray_tooltip_encodes_utf16_with_null_termination() {
        let encoded = encode_tip(TIP_IDLE);
        assert_eq!(encoded[127], 0);
        let len = encoded.iter().position(|&c| c == 0).unwrap();
        assert_eq!(String::from_utf16(&encoded[..len]).unwrap(), TIP_IDLE);
    }
}
