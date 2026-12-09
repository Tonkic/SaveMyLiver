#![cfg(windows)]

use crate::state::{
    execute_prepared_launch, AgentCard, AgentStatus, Corner, HudSnapshot, SharedState, UiNotifier,
};
use std::cell::RefCell;
use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::Arc;

type HWND = *mut c_void;
type HINSTANCE = *mut c_void;
type HICON = *mut c_void;
type HCURSOR = *mut c_void;
type HBRUSH = *mut c_void;
type HDC = *mut c_void;
type HBITMAP = *mut c_void;
type HFONT = *mut c_void;
type HMENU = *mut c_void;
type HGDIOBJ = *mut c_void;
type HANDLE = *mut c_void;
type BOOL = i32;

const WS_POPUP: u32 = 0x8000_0000;
const WS_EX_TOPMOST: u32 = 0x0000_0008;
const WS_EX_TRANSPARENT: u32 = 0x0000_0020;
const WS_EX_TOOLWINDOW: u32 = 0x0000_0080;
const WS_EX_LAYERED: u32 = 0x0008_0000;
const WS_EX_NOACTIVATE: u32 = 0x0800_0000;

const CS_HREDRAW: u32 = 0x0002;
const CS_VREDRAW: u32 = 0x0001;

const SW_HIDE: i32 = 0;
const SW_SHOWNOACTIVATE: i32 = 4;

const GWL_EXSTYLE: i32 = -20;
const HWND_TOPMOST: HWND = -1isize as HWND;
const SWP_NOACTIVATE: u32 = 0x0010;
const SWP_FRAMECHANGED: u32 = 0x0020;

const LWA_ALPHA: u32 = 0x0000_0002;
const WDA_EXCLUDEFROMCAPTURE: u32 = 0x0000_0011;

const DWMWA_WINDOW_CORNER_PREFERENCE: u32 = 33;
const DWMWA_BORDER_COLOR: u32 = 34;
const DWMWCP_ROUND: u32 = 2;

const SPI_GETWORKAREA: u32 = 0x0030;

const WM_NULL: u32 = 0x0000;
const WM_DESTROY: u32 = 0x0002;
const WM_PAINT: u32 = 0x000F;
const WM_CLOSE: u32 = 0x0010;
const WM_ERASEBKGND: u32 = 0x0014;
const WM_NCHITTEST: u32 = 0x0084;
const WM_COMMAND: u32 = 0x0111;
const WM_LBUTTONUP: u32 = 0x0202;
const WM_LBUTTONDBLCLK: u32 = 0x0203;
const WM_RBUTTONUP: u32 = 0x0205;
const WM_EXITSIZEMOVE: u32 = 0x0232;
const WM_CONTEXTMENU: u32 = 0x007B;
const WM_APP: u32 = 0x8000;
const WM_APP_REFRESH: u32 = WM_APP + 1;
const WM_TRAYICON: u32 = WM_APP + 2;

const HTCAPTION: isize = 2;

const NIF_MESSAGE: u32 = 0x0000_0001;
const NIF_ICON: u32 = 0x0000_0002;
const NIF_TIP: u32 = 0x0000_0004;
const NIM_ADD: u32 = 0x0000_0000;
const NIM_DELETE: u32 = 0x0000_0002;

const MF_STRING: u32 = 0x0000_0000;
const MF_GRAYED: u32 = 0x0000_0001;
const MF_CHECKED: u32 = 0x0000_0008;
const MF_SEPARATOR: u32 = 0x0000_0800;
const TPM_RIGHTBUTTON: u32 = 0x0002;
const TPM_BOTTOMALIGN: u32 = 0x0020;

const TRANSPARENT_BK: i32 = 1;
const DT_LEFT: u32 = 0x0000_0000;
const DT_RIGHT: u32 = 0x0000_0002;
const DT_VCENTER: u32 = 0x0000_0004;
const DT_WORDBREAK: u32 = 0x0000_0010;
const DT_SINGLELINE: u32 = 0x0000_0020;
const DT_CALCRECT: u32 = 0x0000_0400;
const DT_NOPREFIX: u32 = 0x0000_0800;
const DT_END_ELLIPSIS: u32 = 0x0000_8000;
const DT_EDITCONTROL: u32 = 0x0000_2000;

const FW_NORMAL: i32 = 400;
const FW_SEMIBOLD: i32 = 600;
const FW_BOLD: i32 = 700;
const DEFAULT_CHARSET: u32 = 1;
const OUT_DEFAULT_PRECIS: u32 = 0;
const CLIP_DEFAULT_PRECIS: u32 = 0;
const CLEARTYPE_QUALITY: u32 = 5;
const DEFAULT_PITCH: u32 = 0;

const IDI_APPLICATION: *const u16 = 32512 as *const u16;
const IDC_ARROW: *const u16 = 32512 as *const u16;
const ERROR_ALREADY_EXISTS: u32 = 183;

const ID_MENU_TOGGLE_VISIBLE: usize = 1001;
const ID_MENU_TOGGLE_CLICK_THROUGH: usize = 1002;
const ID_MENU_CYCLE_CORNER: usize = 1003;
const ID_MENU_CLEAR_CARDS: usize = 1004;
const ID_MENU_RELOAD_CONFIG: usize = 1005;
const ID_MENU_EXIT: usize = 1009;
const ID_MENU_PRESET_BASE: usize = 2000;

const fn rgb(r: u8, g: u8, b: u8) -> u32 {
    (r as u32) | ((g as u32) << 8) | ((b as u32) << 16)
}

const COLOR_BG: u32 = rgb(20, 23, 31);
const COLOR_HEADER_BG: u32 = rgb(26, 31, 43);
const COLOR_BORDER: u32 = rgb(44, 53, 70);
const COLOR_CARD_BG: u32 = rgb(29, 35, 48);
const COLOR_TEXT_PRIMARY: u32 = rgb(248, 250, 252);
const COLOR_TEXT_BODY: u32 = rgb(203, 213, 225);
const COLOR_TEXT_MUTED: u32 = rgb(148, 163, 184);
const COLOR_TEXT_NEXT: u32 = rgb(125, 211, 252);
const COLOR_TRACK_BG: u32 = rgb(43, 52, 70);

fn status_color(status: AgentStatus) -> u32 {
    match status {
        AgentStatus::Running => rgb(56, 189, 248),
        AgentStatus::Thinking => rgb(167, 139, 250),
        AgentStatus::Waiting => rgb(251, 191, 36),
        AgentStatus::Done => rgb(52, 211, 153),
        AgentStatus::Error => rgb(251, 113, 133),
        AgentStatus::Idle => rgb(148, 163, 184),
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct POINT {
    x: i32,
    y: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct RECT {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

#[repr(C)]
struct WNDCLASSEXW {
    cb_size: u32,
    style: u32,
    lpfn_wnd_proc: Option<unsafe extern "system" fn(HWND, u32, usize, isize) -> isize>,
    cb_cls_extra: i32,
    cb_wnd_extra: i32,
    h_instance: HINSTANCE,
    h_icon: HICON,
    h_cursor: HCURSOR,
    h_br_background: HBRUSH,
    lpsz_menu_name: *const u16,
    lpsz_class_name: *const u16,
    h_icon_sm: HICON,
}

#[repr(C)]
struct MSG {
    hwnd: HWND,
    message: u32,
    w_param: usize,
    l_param: isize,
    time: u32,
    pt: POINT,
}

#[repr(C)]
struct PAINTSTRUCT {
    hdc: HDC,
    f_erase: BOOL,
    rc_paint: RECT,
    f_restore: BOOL,
    f_inc_update: BOOL,
    rgb_reserved: [u8; 32],
}

#[repr(C)]
struct GUID {
    data1: u32,
    data2: u16,
    data3: u16,
    data4: [u8; 8],
}

#[repr(C)]
struct NOTIFYICONDATAW {
    cb_size: u32,
    h_wnd: HWND,
    u_id: u32,
    u_flags: u32,
    u_callback_message: u32,
    h_icon: HICON,
    sz_tip: [u16; 128],
    dw_state: u32,
    dw_state_mask: u32,
    sz_info: [u16; 256],
    u_timeout_or_version: u32,
    sz_info_title: [u16; 64],
    dw_info_flags: u32,
    guid_item: GUID,
    h_balloon_icon: HICON,
}

#[repr(C)]
struct ICONINFO {
    f_icon: BOOL,
    x_hotspot: u32,
    y_hotspot: u32,
    hbm_mask: HBITMAP,
    hbm_color: HBITMAP,
}

#[repr(C)]
struct BITMAPINFOHEADER {
    bi_size: u32,
    bi_width: i32,
    bi_height: i32,
    bi_planes: u16,
    bi_bit_count: u16,
    bi_compression: u32,
    bi_size_image: u32,
    bi_x_pels_per_meter: i32,
    bi_y_pels_per_meter: i32,
    bi_clr_used: u32,
    bi_clr_important: u32,
}

#[repr(C)]
struct BITMAPINFO {
    bmi_header: BITMAPINFOHEADER,
    bmi_colors: [u32; 1],
}

#[link(name = "kernel32")]
extern "system" {
    fn GetModuleHandleW(lp_module_name: *const u16) -> HINSTANCE;
    fn GetProcAddress(h_module: HINSTANCE, lp_proc_name: *const u8) -> *const c_void;
    fn CreateMutexW(lp_mutex_attributes: *mut c_void, b_initial_owner: BOOL, lp_name: *const u16) -> HANDLE;
    fn GetLastError() -> u32;
    fn CloseHandle(h_object: HANDLE) -> BOOL;
}

#[link(name = "user32")]
extern "system" {
    fn RegisterClassExW(lpwcx: *const WNDCLASSEXW) -> u16;
    fn RegisterWindowMessageW(lp_string: *const u16) -> u32;
    fn CreateWindowExW(
        dw_ex_style: u32,
        lp_class_name: *const u16,
        lp_window_name: *const u16,
        dw_style: u32,
        x: i32,
        y: i32,
        n_width: i32,
        n_height: i32,
        h_wnd_parent: HWND,
        h_menu: HMENU,
        h_instance: HINSTANCE,
        lp_param: *mut c_void,
    ) -> HWND;
    fn DestroyWindow(h_wnd: HWND) -> BOOL;
    fn DefWindowProcW(h_wnd: HWND, msg: u32, w_param: usize, l_param: isize) -> isize;
    fn GetMessageW(lp_msg: *mut MSG, h_wnd: HWND, w_msg_filter_min: u32, w_msg_filter_max: u32) -> BOOL;
    fn TranslateMessage(lp_msg: *const MSG) -> BOOL;
    fn DispatchMessageW(lp_msg: *const MSG) -> isize;
    fn PostMessageW(h_wnd: HWND, msg: u32, w_param: usize, l_param: isize) -> BOOL;
    fn PostQuitMessage(n_exit_code: i32);
    fn ShowWindow(h_wnd: HWND, n_cmd_show: i32) -> BOOL;
    fn SetWindowPos(
        h_wnd: HWND,
        h_wnd_insert_after: HWND,
        x: i32,
        y: i32,
        cx: i32,
        cy: i32,
        u_flags: u32,
    ) -> BOOL;
    fn GetWindowRect(h_wnd: HWND, lp_rect: *mut RECT) -> BOOL;
    fn GetClientRect(h_wnd: HWND, lp_rect: *mut RECT) -> BOOL;
    fn InvalidateRect(h_wnd: HWND, lp_rect: *const RECT, b_erase: BOOL) -> BOOL;
    fn UpdateWindow(h_wnd: HWND) -> BOOL;
    fn SetLayeredWindowAttributes(h_wnd: HWND, cr_key: u32, b_alpha: u8, dw_flags: u32) -> BOOL;
    fn SetWindowDisplayAffinity(h_wnd: HWND, dw_affinity: u32) -> BOOL;
    fn SystemParametersInfoW(ui_action: u32, ui_param: u32, pv_param: *mut c_void, f_win_ini: u32) -> BOOL;
    fn BeginPaint(h_wnd: HWND, lp_paint: *mut PAINTSTRUCT) -> HDC;
    fn EndPaint(h_wnd: HWND, lp_paint: *const PAINTSTRUCT) -> BOOL;
    fn GetDC(h_wnd: HWND) -> HDC;
    fn ReleaseDC(h_wnd: HWND, h_dc: HDC) -> i32;
    fn FillRect(h_dc: HDC, lprc: *const RECT, hbr: HBRUSH) -> i32;
    fn DrawTextW(h_dc: HDC, lpch_text: *const u16, cch_text: i32, lprc: *mut RECT, format: u32) -> i32;
    fn LoadIconW(h_instance: HINSTANCE, lp_icon_name: *const u16) -> HICON;
    fn LoadCursorW(h_instance: HINSTANCE, lp_cursor_name: *const u16) -> HCURSOR;
    fn CreateIconIndirect(piconinfo: *const ICONINFO) -> HICON;
    fn DestroyIcon(h_icon: HICON) -> BOOL;
    fn CreatePopupMenu() -> HMENU;
    fn AppendMenuW(h_menu: HMENU, u_flags: u32, u_id_new_item: usize, lp_new_item: *const u16) -> BOOL;
    fn TrackPopupMenu(
        h_menu: HMENU,
        u_flags: u32,
        x: i32,
        y: i32,
        n_reserved: i32,
        h_wnd: HWND,
        prc_rect: *const RECT,
    ) -> BOOL;
    fn DestroyMenu(h_menu: HMENU) -> BOOL;
    fn GetCursorPos(lp_point: *mut POINT) -> BOOL;
    fn SetForegroundWindow(h_wnd: HWND) -> BOOL;
    fn MessageBoxW(h_wnd: HWND, lp_text: *const u16, lp_caption: *const u16, u_type: u32) -> i32;
}

#[cfg(target_pointer_width = "64")]
#[link(name = "user32")]
extern "system" {
    fn GetWindowLongPtrW(h_wnd: HWND, n_index: i32) -> isize;
    fn SetWindowLongPtrW(h_wnd: HWND, n_index: i32, dw_new_long: isize) -> isize;
}

#[cfg(target_pointer_width = "32")]
#[link(name = "user32")]
extern "system" {
    #[link_name = "GetWindowLongW"]
    fn GetWindowLongPtrW(h_wnd: HWND, n_index: i32) -> isize;
    #[link_name = "SetWindowLongW"]
    fn SetWindowLongPtrW(h_wnd: HWND, n_index: i32, dw_new_long: isize) -> isize;
}

#[link(name = "gdi32")]
extern "system" {
    fn CreateCompatibleDC(hdc: HDC) -> HDC;
    fn DeleteDC(hdc: HDC) -> BOOL;
    fn CreateCompatibleBitmap(hdc: HDC, cx: i32, cy: i32) -> HBITMAP;
    fn CreateDIBSection(
        hdc: HDC,
        pbmi: *const BITMAPINFO,
        usage: u32,
        ppv_bits: *mut *mut c_void,
        h_section: HANDLE,
        offset: u32,
    ) -> HBITMAP;
    fn CreateBitmap(n_width: i32, n_height: i32, n_planes: u32, n_bit_count: u32, lp_bits: *const c_void) -> HBITMAP;
    fn SelectObject(hdc: HDC, h: HGDIOBJ) -> HGDIOBJ;
    fn DeleteObject(ho: HGDIOBJ) -> BOOL;
    fn BitBlt(
        hdc: HDC,
        x: i32,
        y: i32,
        cx: i32,
        cy: i32,
        hdc_src: HDC,
        x1: i32,
        y1: i32,
        rop: u32,
    ) -> BOOL;
    fn CreateSolidBrush(color: u32) -> HBRUSH;
    fn SetBkMode(hdc: HDC, mode: i32) -> i32;
    fn SetTextColor(hdc: HDC, color: u32) -> u32;
    fn CreateFontW(
        c_height: i32,
        c_width: i32,
        c_escapement: i32,
        c_orientation: i32,
        c_weight: i32,
        b_italic: u32,
        b_underline: u32,
        b_strike_out: u32,
        i_char_set: u32,
        i_out_precision: u32,
        i_clip_precision: u32,
        i_quality: u32,
        i_pitch_and_family: u32,
        psz_face_name: *const u16,
    ) -> HFONT;
    fn GetDeviceCaps(hdc: HDC, index: i32) -> i32;
}

#[link(name = "shell32")]
extern "system" {
    fn Shell_NotifyIconW(dw_message: u32, lp_data: *const NOTIFYICONDATAW) -> BOOL;
}

#[link(name = "dwmapi")]
extern "system" {
    fn DwmSetWindowAttribute(
        hwnd: HWND,
        dw_attribute: u32,
        pv_attribute: *const c_void,
        cb_attribute: u32,
    ) -> i32;
}

const SRCCOPY: u32 = 0x00CC_0020;
const LOGPIXELSY: i32 = 90;

struct UiContext {
    state: SharedState,
    tray_hwnd: HWND,
    hud_hwnd: HWND,
    tray_icon: HICON,
    owns_tray_icon: bool,
    taskbar_created_msg: u32,
    last_corner: Corner,
    dragged_pos: Option<(i32, i32)>,
    preset_menu_names: Vec<String>,
    dpi: i32,
}

thread_local! {
    static UI_CTX: RefCell<Option<UiContext>> = const { RefCell::new(None) };
}

static TRAY_HWND_ATOMIC: AtomicIsize = AtomicIsize::new(0);

pub struct SingleInstanceGuard {
    handle: HANDLE,
}

impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        if !self.handle.is_null() {
            unsafe {
                CloseHandle(self.handle);
            }
        }
    }
}

pub fn acquire_single_instance(port: u16) -> Option<SingleInstanceGuard> {
    let name = to_wide(&format!("Local\\SaveMyLiverHudCompanion_{port}"));
    unsafe {
        let handle = CreateMutexW(null_mut(), 1, name.as_ptr());
        if handle.is_null() {
            return Some(SingleInstanceGuard { handle: null_mut() });
        }
        if GetLastError() == ERROR_ALREADY_EXISTS {
            CloseHandle(handle);
            return None;
        }
        Some(SingleInstanceGuard { handle })
    }
}

pub fn show_error_dialog(message: &str) {
    let text = to_wide(message);
    let title = to_wide("SaveMyLiver HUD");
    unsafe {
        // MB_OK | MB_ICONERROR = 0x10
        MessageBoxW(null_mut(), text.as_ptr(), title.as_ptr(), 0x0000_0010);
    }
}

pub fn create_ui_notifier() -> UiNotifier {
    Arc::new(|| {
        let raw = TRAY_HWND_ATOMIC.load(Ordering::SeqCst);
        if raw != 0 {
            unsafe {
                PostMessageW(raw as HWND, WM_APP_REFRESH, 0, 0);
            }
        }
    })
}

pub fn run_tray_and_hud(state: SharedState) -> Result<(), String> {
    enable_per_monitor_dpi();

    let h_instance = unsafe { GetModuleHandleW(null()) };
    let tray_class = to_wide("SaveMyLiverHudTrayClass");
    let hud_class = to_wide("SaveMyLiverHudOverlayClass");

    unsafe {
        let tray_wc = WNDCLASSEXW {
            cb_size: size_of::<WNDCLASSEXW>() as u32,
            style: 0,
            lpfn_wnd_proc: Some(tray_wnd_proc),
            cb_cls_extra: 0,
            cb_wnd_extra: 0,
            h_instance,
            h_icon: null_mut(),
            h_cursor: null_mut(),
            h_br_background: null_mut(),
            lpsz_menu_name: null(),
            lpsz_class_name: tray_class.as_ptr(),
            h_icon_sm: null_mut(),
        };
        if RegisterClassExW(&tray_wc) == 0 {
            return Err("RegisterClassExW failed for tray window".into());
        }

        let hud_wc = WNDCLASSEXW {
            cb_size: size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfn_wnd_proc: Some(hud_wnd_proc),
            cb_cls_extra: 0,
            cb_wnd_extra: 0,
            h_instance,
            h_icon: null_mut(),
            h_cursor: LoadCursorW(null_mut(), IDC_ARROW),
            h_br_background: null_mut(),
            lpsz_menu_name: null(),
            lpsz_class_name: hud_class.as_ptr(),
            h_icon_sm: null_mut(),
        };
        if RegisterClassExW(&hud_wc) == 0 {
            return Err("RegisterClassExW failed for HUD overlay window".into());
        }

        let tray_title = to_wide("SaveMyLiver HUD Tray");
        let tray_hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            tray_class.as_ptr(),
            tray_title.as_ptr(),
            WS_POPUP,
            0,
            0,
            0,
            0,
            null_mut(),
            null_mut(),
            h_instance,
            null_mut(),
        );
        if tray_hwnd.is_null() {
            return Err("CreateWindowExW failed for tray window".into());
        }

        let hud_title = to_wide("SaveMyLiver HUD");
        let hud_ex_style =
            WS_EX_TOPMOST | WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW;
        let hud_hwnd = CreateWindowExW(
            hud_ex_style,
            hud_class.as_ptr(),
            hud_title.as_ptr(),
            WS_POPUP,
            0,
            0,
            380,
            96,
            null_mut(),
            null_mut(),
            h_instance,
            null_mut(),
        );
        if hud_hwnd.is_null() {
            DestroyWindow(tray_hwnd);
            return Err("CreateWindowExW failed for HUD overlay window".into());
        }

        let excluded = SetWindowDisplayAffinity(hud_hwnd, WDA_EXCLUDEFROMCAPTURE) != 0;
        if let Ok(mut guard) = state.lock() {
            guard.capture_excluded = excluded;
        }

        let corner_pref = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(
            hud_hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            (&corner_pref as *const u32).cast(),
            size_of::<u32>() as u32,
        );
        let border_color = COLOR_BORDER;
        let _ = DwmSetWindowAttribute(
            hud_hwnd,
            DWMWA_BORDER_COLOR,
            (&border_color as *const u32).cast(),
            size_of::<u32>() as u32,
        );

        let (tray_icon, owns_tray_icon) = create_badge_icon().unwrap_or_else(|| {
            (LoadIconW(null_mut(), IDI_APPLICATION), false)
        });
        let taskbar_created_msg = RegisterWindowMessageW(to_wide("TaskbarCreated").as_ptr());
        let dpi = query_system_dpi(hud_hwnd);
        let initial_corner = state.lock().map(|s| s.corner).unwrap_or(Corner::TopRight);

        TRAY_HWND_ATOMIC.store(tray_hwnd as isize, Ordering::SeqCst);

        UI_CTX.with(|slot| {
            *slot.borrow_mut() = Some(UiContext {
                state: Arc::clone(&state),
                tray_hwnd,
                hud_hwnd,
                tray_icon,
                owns_tray_icon,
                taskbar_created_msg,
                last_corner: initial_corner,
                dragged_pos: None,
                preset_menu_names: Vec::new(),
                dpi,
            });
        });

        add_tray_icon();
        sync_hud_window();

        let mut msg: MSG = zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        TRAY_HWND_ATOMIC.store(0, Ordering::SeqCst);
        UI_CTX.with(|slot| {
            if let Some(ctx) = slot.borrow_mut().take() {
                if ctx.owns_tray_icon && !ctx.tray_icon.is_null() {
                    DestroyIcon(ctx.tray_icon);
                }
            }
        });
    }

    Ok(())
}

fn enable_per_monitor_dpi() {
    unsafe {
        let user32 = GetModuleHandleW(to_wide("user32.dll").as_ptr());
        if user32.is_null() {
            return;
        }
        let proc = GetProcAddress(user32, b"SetProcessDpiAwarenessContext\0".as_ptr());
        if !proc.is_null() {
            let func: unsafe extern "system" fn(*mut c_void) -> BOOL = std::mem::transmute(proc);
            // DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2 = -4
            let _ = func(-4isize as *mut c_void);
        }
    }
}

fn query_system_dpi(hwnd: HWND) -> i32 {
    unsafe {
        let user32 = GetModuleHandleW(to_wide("user32.dll").as_ptr());
        if !user32.is_null() {
            let proc = GetProcAddress(user32, b"GetDpiForWindow\0".as_ptr());
            if !proc.is_null() {
                let func: unsafe extern "system" fn(HWND) -> u32 = std::mem::transmute(proc);
                let dpi = func(hwnd) as i32;
                if dpi >= 96 {
                    return dpi;
                }
            }
        }
        let dc = GetDC(hwnd);
        if dc.is_null() {
            return 96;
        }
        let dpi = GetDeviceCaps(dc, LOGPIXELSY);
        ReleaseDC(hwnd, dc);
        if dpi >= 96 {
            dpi
        } else {
            96
        }
    }
}

fn scale(px: i32, dpi: i32) -> i32 {
    ((px as f32) * (dpi as f32) / 96.0).round() as i32
}

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn create_badge_icon() -> Option<(HICON, bool)> {
    const SIZE: i32 = 32;
    unsafe {
        let bmi = BITMAPINFO {
            bmi_header: BITMAPINFOHEADER {
                bi_size: size_of::<BITMAPINFOHEADER>() as u32,
                bi_width: SIZE,
                bi_height: -SIZE,
                bi_planes: 1,
                bi_bit_count: 32,
                bi_compression: 0,
                bi_size_image: 0,
                bi_x_pels_per_meter: 0,
                bi_y_pels_per_meter: 0,
                bi_clr_used: 0,
                bi_clr_important: 0,
            },
            bmi_colors: [0],
        };
        let mut bits: *mut c_void = null_mut();
        let hdc = GetDC(null_mut());
        let color_bmp = CreateDIBSection(hdc, &bmi, 0, &mut bits, null_mut(), 0);
        ReleaseDC(null_mut(), hdc);
        if color_bmp.is_null() || bits.is_null() {
            return None;
        }

        let pixels = std::slice::from_raw_parts_mut(bits as *mut u32, (SIZE * SIZE) as usize);
        for y in 0..SIZE {
            for x in 0..SIZE {
                let dx = (x as f32) - 15.5;
                let dy = (y as f32) - 15.5;
                let r = (dx * dx + dy * dy).sqrt();
                let color = if r > 15.0 {
                    0x0000_0000
                } else if r > 13.0 {
                    0xFF38_BDF8 // cyan ring (BGRA in memory -> 0xAARRGGBB on little-endian)
                } else {
                    // Draw a clean white/emerald "H" inside dark slate circle
                    let in_left_bar = (9..=12).contains(&x) && (8..=23).contains(&y);
                    let in_right_bar = (19..=22).contains(&x) && (8..=23).contains(&y);
                    let in_mid_bar = (12..=19).contains(&x) && (14..=17).contains(&y);
                    if in_left_bar || in_right_bar || in_mid_bar {
                        0xFFF8_FAFC
                    } else {
                        0xFF14_171F
                    }
                };
                pixels[(y * SIZE + x) as usize] = color;
            }
        }

        let mask_bytes = [0u8; (SIZE * SIZE / 8) as usize];
        let mask_bmp = CreateBitmap(SIZE, SIZE, 1, 1, mask_bytes.as_ptr().cast());
        if mask_bmp.is_null() {
            DeleteObject(color_bmp);
            return None;
        }

        let icon_info = ICONINFO {
            f_icon: 1,
            x_hotspot: 0,
            y_hotspot: 0,
            hbm_mask: mask_bmp,
            hbm_color: color_bmp,
        };
        let hicon = CreateIconIndirect(&icon_info);
        DeleteObject(mask_bmp);
        DeleteObject(color_bmp);
        if hicon.is_null() {
            None
        } else {
            Some((hicon, true))
        }
    }
}

fn add_tray_icon() {
    let info = UI_CTX.with(|slot| {
        let borrow = slot.borrow();
        let ctx = borrow.as_ref()?;
        let listen = ctx
            .state
            .lock()
            .map(|s| s.listen_url.clone())
            .unwrap_or_else(|_| "127.0.0.1:23150".into());
        Some((ctx.tray_hwnd, ctx.tray_icon, format!("SaveMyLiver HUD ({listen})")))
    });

    let Some((tray_hwnd, tray_icon, tip)) = info else {
        return;
    };

    unsafe {
        let mut nid: NOTIFYICONDATAW = zeroed();
        nid.cb_size = size_of::<NOTIFYICONDATAW>() as u32;
        nid.h_wnd = tray_hwnd;
        nid.u_id = 1;
        nid.u_flags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        nid.u_callback_message = WM_TRAYICON;
        nid.h_icon = tray_icon;
        let wide_tip = to_wide(&tip);
        let copy_len = wide_tip.len().min(nid.sz_tip.len() - 1);
        nid.sz_tip[..copy_len].copy_from_slice(&wide_tip[..copy_len]);
        Shell_NotifyIconW(NIM_ADD, &nid);
    }
}

fn remove_tray_icon(tray_hwnd: HWND) {
    unsafe {
        let mut nid: NOTIFYICONDATAW = zeroed();
        nid.cb_size = size_of::<NOTIFYICONDATAW>() as u32;
        nid.h_wnd = tray_hwnd;
        nid.u_id = 1;
        Shell_NotifyIconW(NIM_DELETE, &nid);
    }
}

fn show_tray_menu() {
    let (tray_hwnd, snap) = UI_CTX.with(|slot| {
        let mut borrow = slot.borrow_mut();
        let Some(ctx) = borrow.as_mut() else {
            return (null_mut(), None);
        };
        let snap = match ctx.state.lock() {
            Ok(mut guard) => {
                guard.reload_presets();
                guard.snapshot()
            }
            Err(_) => return (null_mut(), None),
        };
        ctx.preset_menu_names = snap.presets.iter().map(|p| p.name.clone()).collect();
        (ctx.tray_hwnd, Some(snap))
    });

    let Some(snap) = snap else {
        return;
    };

    unsafe {
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return;
        }

        let vis_flags = MF_STRING | if snap.visible { MF_CHECKED } else { 0 };
        AppendMenuW(
            menu,
            vis_flags,
            ID_MENU_TOGGLE_VISIBLE,
            to_wide("显示透明 HUD 浮窗").as_ptr(),
        );

        let ct_flags = MF_STRING | if snap.click_through { MF_CHECKED } else { 0 };
        AppendMenuW(
            menu,
            ct_flags,
            ID_MENU_TOGGLE_CLICK_THROUGH,
            to_wide("鼠标穿透（取消勾选可拖动）").as_ptr(),
        );

        let corner_text = format!("切换停靠位置（当前：{}）", snap.corner.label_zh());
        AppendMenuW(
            menu,
            MF_STRING,
            ID_MENU_CYCLE_CORNER,
            to_wide(&corner_text).as_ptr(),
        );

        AppendMenuW(
            menu,
            MF_STRING,
            ID_MENU_CLEAR_CARDS,
            to_wide("清空所有状态卡片").as_ptr(),
        );

        AppendMenuW(menu, MF_SEPARATOR, 0, null());

        if snap.presets.is_empty() {
            AppendMenuW(
                menu,
                MF_STRING | MF_GRAYED,
                0,
                to_wide("未检测到 companion.json 启动预设").as_ptr(),
            );
        } else {
            for (idx, preset) in snap.presets.iter().enumerate() {
                let label = if preset.description.is_empty() {
                    format!("启动预设：{}", preset.name)
                } else {
                    format!("启动：{}（{}）", preset.name, preset.description)
                };
                AppendMenuW(
                    menu,
                    MF_STRING,
                    ID_MENU_PRESET_BASE + idx,
                    to_wide(&label).as_ptr(),
                );
            }
        }

        AppendMenuW(
            menu,
            MF_STRING,
            ID_MENU_RELOAD_CONFIG,
            to_wide("重新加载 companion.json").as_ptr(),
        );

        AppendMenuW(menu, MF_SEPARATOR, 0, null());

        let mcp_info = format!("MCP 监听：{}", snap.listen_url);
        AppendMenuW(menu, MF_STRING | MF_GRAYED, 0, to_wide(&mcp_info).as_ptr());

        AppendMenuW(
            menu,
            MF_STRING,
            ID_MENU_EXIT,
            to_wide("退出护肝酱 HUD").as_ptr(),
        );

        let mut pt = POINT::default();
        GetCursorPos(&mut pt);
        SetForegroundWindow(tray_hwnd);
        TrackPopupMenu(
            menu,
            TPM_RIGHTBUTTON | TPM_BOTTOMALIGN,
            pt.x,
            pt.y,
            0,
            tray_hwnd,
            null(),
        );
        PostMessageW(tray_hwnd, WM_NULL, 0, 0);
        DestroyMenu(menu);
    }
}

fn handle_tray_command(cmd_id: usize) {
    let mut should_exit = false;
    UI_CTX.with(|slot| {
        let mut borrow = slot.borrow_mut();
        let Some(ctx) = borrow.as_mut() else {
            return;
        };
        match cmd_id {
            ID_MENU_TOGGLE_VISIBLE => {
                if let Ok(mut guard) = ctx.state.lock() {
                    guard.visible = !guard.visible;
                }
            }
            ID_MENU_TOGGLE_CLICK_THROUGH => {
                if let Ok(mut guard) = ctx.state.lock() {
                    guard.click_through = !guard.click_through;
                }
            }
            ID_MENU_CYCLE_CORNER => {
                if let Ok(mut guard) = ctx.state.lock() {
                    guard.corner = guard.corner.next();
                }
                ctx.dragged_pos = None;
            }
            ID_MENU_CLEAR_CARDS => {
                if let Ok(mut guard) = ctx.state.lock() {
                    let _ = guard.clear_cards(None);
                }
            }
            ID_MENU_RELOAD_CONFIG => {
                if let Ok(mut guard) = ctx.state.lock() {
                    guard.reload_presets();
                }
            }
            ID_MENU_EXIT => {
                should_exit = true;
            }
            id if id >= ID_MENU_PRESET_BASE => {
                let idx = id - ID_MENU_PRESET_BASE;
                if let Some(name) = ctx.preset_menu_names.get(idx).cloned() {
                    let prepared = match ctx.state.lock() {
                        Ok(mut guard) => guard.prepare_launch(&name),
                        Err(_) => Err("state lock poisoned".to_string()),
                    };
                    let res = prepared.and_then(|prep| execute_prepared_launch(prep, false));
                    if let Ok(mut guard) = ctx.state.lock() {
                        let (status, thought) = match res {
                            Ok(outcome) => ("done", outcome.message),
                            Err(err) => ("error", err),
                        };
                        let _ = guard.upsert_card(
                            Some("companion"),
                            Some(&format!("预设启动：{name}")),
                            Some(&thought),
                            None,
                            Some(status),
                            None,
                        );
                    }
                }
            }
            _ => {}
        }
    });

    if should_exit {
        let tray_hwnd = UI_CTX.with(|slot| slot.borrow().as_ref().map(|ctx| ctx.tray_hwnd));
        if let Some(hwnd) = tray_hwnd {
            unsafe {
                DestroyWindow(hwnd);
            }
        }
    } else {
        sync_hud_window();
    }
}

fn sync_hud_window() {
    let prepared = UI_CTX.with(|slot| {
        let mut borrow = slot.borrow_mut();
        let ctx = borrow.as_mut()?;
        let snap = ctx.state.lock().ok()?.snapshot();

        if snap.corner != ctx.last_corner {
            ctx.last_corner = snap.corner;
            ctx.dragged_pos = None;
        }

        let hud_hwnd = ctx.hud_hwnd;
        let dpi = query_system_dpi(hud_hwnd);
        ctx.dpi = dpi;
        Some((hud_hwnd, snap, dpi, ctx.dragged_pos))
    });

    let Some((hud_hwnd, snap, dpi, dragged_pos)) = prepared else {
        return;
    };

    let width = scale(384, dpi);
    let work_area = get_work_area();
    let work_h = (work_area.bottom - work_area.top).max(1);
    let max_height = ((work_h as f32) * 0.72).max(1.0) as i32;
    let desired_height = measure_hud_height(hud_hwnd, &snap, width, dpi).min(max_height);

    let margin = scale(16, dpi);
    let (x, y) = if let Some((dx, dy)) = dragged_pos {
        let max_x = (work_area.right - width).max(work_area.left);
        let max_y = (work_area.bottom - desired_height).max(work_area.top);
        (dx.clamp(work_area.left, max_x), dy.clamp(work_area.top, max_y))
    } else {
        match snap.corner {
            Corner::TopRight => (
                (work_area.right - width - margin).max(work_area.left),
                work_area.top + margin,
            ),
            Corner::BottomRight => (
                (work_area.right - width - margin).max(work_area.left),
                (work_area.bottom - desired_height - margin).max(work_area.top),
            ),
            Corner::TopLeft => (work_area.left + margin, work_area.top + margin),
            Corner::BottomLeft => (
                work_area.left + margin,
                (work_area.bottom - desired_height - margin).max(work_area.top),
            ),
        }
    };

    unsafe {
        let mut ex_style = GetWindowLongPtrW(hud_hwnd, GWL_EXSTYLE) as u32;
        if snap.click_through {
            ex_style |= WS_EX_TRANSPARENT | WS_EX_NOACTIVATE;
        } else {
            ex_style &= !(WS_EX_TRANSPARENT | WS_EX_NOACTIVATE);
        }
        SetWindowLongPtrW(hud_hwnd, GWL_EXSTYLE, ex_style as isize);
        SetLayeredWindowAttributes(hud_hwnd, 0, snap.opacity, LWA_ALPHA);

        SetWindowPos(
            hud_hwnd,
            HWND_TOPMOST,
            x,
            y,
            width,
            desired_height,
            SWP_NOACTIVATE | SWP_FRAMECHANGED,
        );

        if snap.visible {
            ShowWindow(hud_hwnd, SW_SHOWNOACTIVATE);
            InvalidateRect(hud_hwnd, null(), 0);
            UpdateWindow(hud_hwnd);
        } else {
            ShowWindow(hud_hwnd, SW_HIDE);
        }
    }
}

fn get_work_area() -> RECT {
    let mut rc = RECT {
        left: 0,
        top: 0,
        right: 1920,
        bottom: 1040,
    };
    unsafe {
        SystemParametersInfoW(SPI_GETWORKAREA, 0, (&mut rc as *mut RECT).cast(), 0);
    }
    rc
}

struct FontSet {
    header: HFONT,
    title: HFONT,
    body: HFONT,
    small: HFONT,
}

impl FontSet {
    fn new(dpi: i32) -> Self {
        let face = to_wide("Microsoft YaHei UI");
        unsafe {
            let make = |pt: i32, weight: i32| -> HFONT {
                let height = -((pt * dpi + 36) / 72);
                CreateFontW(
                    height,
                    0,
                    0,
                    0,
                    weight,
                    0,
                    0,
                    0,
                    DEFAULT_CHARSET,
                    OUT_DEFAULT_PRECIS,
                    CLIP_DEFAULT_PRECIS,
                    CLEARTYPE_QUALITY,
                    DEFAULT_PITCH,
                    face.as_ptr(),
                )
            };
            Self {
                header: make(10, FW_SEMIBOLD),
                title: make(10, FW_BOLD),
                body: make(9, FW_NORMAL),
                small: make(8, FW_NORMAL),
            }
        }
    }
}

impl Drop for FontSet {
    fn drop(&mut self) {
        unsafe {
            if !self.header.is_null() {
                DeleteObject(self.header);
            }
            if !self.title.is_null() {
                DeleteObject(self.title);
            }
            if !self.body.is_null() {
                DeleteObject(self.body);
            }
            if !self.small.is_null() {
                DeleteObject(self.small);
            }
        }
    }
}

fn measure_wrapped_text(hdc: HDC, font: HFONT, text: &str, max_width: i32) -> i32 {
    if text.is_empty() || max_width <= 8 {
        return 0;
    }
    let wide = to_wide(text);
    let mut rc = RECT {
        left: 0,
        top: 0,
        right: max_width,
        bottom: 0,
    };
    unsafe {
        let prev = SelectObject(hdc, font);
        DrawTextW(
            hdc,
            wide.as_ptr(),
            -1,
            &mut rc,
            DT_LEFT | DT_WORDBREAK | DT_CALCRECT | DT_NOPREFIX | DT_EDITCONTROL,
        );
        SelectObject(hdc, prev);
    }
    (rc.bottom - rc.top).max(0)
}

fn measure_card_height(hdc: HDC, fonts: &FontSet, card: &AgentCard, card_width: i32, dpi: i32) -> i32 {
    let pad_x = scale(12, dpi);
    let pad_y = scale(9, dpi);
    let accent_w = scale(4, dpi);
    let text_w = (card_width - accent_w - pad_x * 2).max(60);
    let gap = scale(4, dpi);

    let mut h = pad_y * 2 + scale(18, dpi); // top agent/status row
    if !card.title.is_empty() {
        h += gap + measure_wrapped_text(hdc, fonts.title, &card.title, text_w);
    }
    if !card.thought.is_empty() {
        let line = format!("思考 · {}", card.thought);
        h += gap + measure_wrapped_text(hdc, fonts.body, &line, text_w);
    }
    if !card.next_action.is_empty() {
        let line = format!("下一步 · {}", card.next_action);
        h += gap + measure_wrapped_text(hdc, fonts.body, &line, text_w);
    }
    if card.progress.is_some() {
        h += scale(10, dpi);
    }
    h
}

fn measure_hud_height(hwnd: HWND, snap: &HudSnapshot, width: i32, dpi: i32) -> i32 {
    let header_h = scale(34, dpi);
    let outer_pad = scale(10, dpi);
    let card_gap = scale(8, dpi);
    let card_width = width - outer_pad * 2;

    if snap.cards.is_empty() {
        return header_h + scale(40, dpi);
    }

    unsafe {
        let hdc = GetDC(hwnd);
        if hdc.is_null() {
            return header_h + scale(96, dpi);
        }
        let fonts = FontSet::new(dpi);
        let mut total = header_h + outer_pad;
        let max_cards_shown = snap.cards.len().min(6);
        for (idx, card) in snap.cards.iter().take(max_cards_shown).enumerate() {
            total += measure_card_height(hdc, &fonts, card, card_width, dpi);
            if idx + 1 < max_cards_shown {
                total += card_gap;
            }
        }
        if snap.cards.len() > max_cards_shown {
            total += scale(22, dpi);
        }
        total += outer_pad;
        ReleaseDC(hwnd, hdc);
        total
    }
}

fn fill_solid(hdc: HDC, rc: RECT, color: u32) {
    unsafe {
        let brush = CreateSolidBrush(color);
        if !brush.is_null() {
            FillRect(hdc, &rc, brush);
            DeleteObject(brush);
        }
    }
}

fn draw_text_line(hdc: HDC, font: HFONT, color: u32, text: &str, mut rc: RECT, flags: u32) -> i32 {
    if text.is_empty() {
        return 0;
    }
    let wide = to_wide(text);
    unsafe {
        let prev = SelectObject(hdc, font);
        SetTextColor(hdc, color);
        let height = DrawTextW(hdc, wide.as_ptr(), -1, &mut rc, flags);
        SelectObject(hdc, prev);
        height
    }
}

fn paint_hud(hwnd: HWND) {
    let (snap, dpi) = UI_CTX.with(|slot| {
        let borrow = slot.borrow();
        let Some(ctx) = borrow.as_ref() else {
            return (None, 96);
        };
        let snap = ctx.state.lock().ok().map(|g| g.snapshot());
        (snap, ctx.dpi)
    });

    unsafe {
        let mut ps: PAINTSTRUCT = zeroed();
        let hdc = BeginPaint(hwnd, &mut ps);
        if hdc.is_null() {
            return;
        }

        let mut client = RECT::default();
        GetClientRect(hwnd, &mut client);
        let w = (client.right - client.left).max(1);
        let h = (client.bottom - client.top).max(1);

        let mem_dc = CreateCompatibleDC(hdc);
        let mem_bmp = if !mem_dc.is_null() {
            CreateCompatibleBitmap(hdc, w, h)
        } else {
            null_mut()
        };
        if mem_dc.is_null() || mem_bmp.is_null() {
            if !mem_dc.is_null() {
                DeleteDC(mem_dc);
            }
            EndPaint(hwnd, &ps);
            return;
        }
        let old_bmp = SelectObject(mem_dc, mem_bmp);
        SetBkMode(mem_dc, TRANSPARENT_BK);

        fill_solid(mem_dc, client, COLOR_BG);

        if let Some(snap) = snap {
            let fonts = FontSet::new(dpi);
            let header_h = scale(34, dpi);
            let outer_pad = scale(10, dpi);

            // Header bar
            fill_solid(
                mem_dc,
                RECT {
                    left: 0,
                    top: 0,
                    right: w,
                    bottom: header_h,
                },
                COLOR_HEADER_BG,
            );
            fill_solid(
                mem_dc,
                RECT {
                    left: 0,
                    top: header_h - 1,
                    right: w,
                    bottom: header_h,
                },
                COLOR_BORDER,
            );

            // Status dot
            let dot_size = scale(8, dpi);
            let dot_y = (header_h - dot_size) / 2;
            let dot_color = if snap.cards.is_empty() {
                rgb(100, 116, 139)
            } else if snap.cards.iter().any(|c| c.status == AgentStatus::Error) {
                rgb(251, 113, 133)
            } else {
                rgb(52, 211, 153)
            };
            fill_solid(
                mem_dc,
                RECT {
                    left: outer_pad,
                    top: dot_y,
                    right: outer_pad + dot_size,
                    bottom: dot_y + dot_size,
                },
                dot_color,
            );

            let header_title = if snap.click_through {
                "护肝酱 HUD"
            } else {
                "护肝酱 HUD · 可拖动"
            };
            draw_text_line(
                mem_dc,
                fonts.header,
                COLOR_TEXT_PRIMARY,
                header_title,
                RECT {
                    left: outer_pad + dot_size + scale(8, dpi),
                    top: 0,
                    right: w / 2 + scale(40, dpi),
                    bottom: header_h,
                },
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );

            let addr_short = snap
                .listen_url
                .trim_start_matches("http://")
                .trim_end_matches("/mcp/");
            draw_text_line(
                mem_dc,
                fonts.small,
                COLOR_TEXT_MUTED,
                addr_short,
                RECT {
                    left: w / 2,
                    top: 0,
                    right: w - outer_pad,
                    bottom: header_h,
                },
                DT_RIGHT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );

            if snap.cards.is_empty() {
                let hint = if snap.capture_excluded {
                    "MCP 就绪 · 等待 Agent 推送思考与下一步 · 防截屏已启用"
                } else {
                    "MCP 就绪 · 等待 Agent 推送思考与下一步"
                };
                draw_text_line(
                    mem_dc,
                    fonts.small,
                    COLOR_TEXT_MUTED,
                    hint,
                    RECT {
                        left: outer_pad,
                        top: header_h,
                        right: w - outer_pad,
                        bottom: h,
                    },
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
                );
            } else {
                let mut y = header_h + outer_pad;
                let card_w = w - outer_pad * 2;
                let card_gap = scale(8, dpi);
                let pad_x = scale(12, dpi);
                let pad_y = scale(9, dpi);
                let accent_w = scale(4, dpi);
                let gap = scale(4, dpi);
                let max_cards_shown = snap.cards.len().min(6);

                for card in snap.cards.iter().take(max_cards_shown) {
                    let card_h = measure_card_height(mem_dc, &fonts, card, card_w, dpi);
                    let card_rc = RECT {
                        left: outer_pad,
                        top: y,
                        right: outer_pad + card_w,
                        bottom: y + card_h,
                    };
                    fill_solid(mem_dc, card_rc, COLOR_CARD_BG);

                    let accent = status_color(card.status);
                    fill_solid(
                        mem_dc,
                        RECT {
                            left: card_rc.left,
                            top: card_rc.top,
                            right: card_rc.left + accent_w,
                            bottom: card_rc.bottom,
                        },
                        accent,
                    );

                    let text_left = card_rc.left + accent_w + pad_x;
                    let text_right = card_rc.right - pad_x;
                    let mut cy = card_rc.top + pad_y;
                    let row_h = scale(18, dpi);

                    // Top row: agent name on left, status (+ progress) on right
                    draw_text_line(
                        mem_dc,
                        fonts.small,
                        COLOR_TEXT_MUTED,
                        &card.agent,
                        RECT {
                            left: text_left,
                            top: cy,
                            right: text_right - scale(84, dpi),
                            bottom: cy + row_h,
                        },
                        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
                    );

                    let status_text = match card.progress {
                        Some(p) => format!("{} · {p}%", card.status.label_zh()),
                        None => card.status.label_zh().to_string(),
                    };
                    draw_text_line(
                        mem_dc,
                        fonts.small,
                        accent,
                        &status_text,
                        RECT {
                            left: text_left,
                            top: cy,
                            right: text_right,
                            bottom: cy + row_h,
                        },
                        DT_RIGHT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                    );
                    cy += row_h;

                    if !card.title.is_empty() {
                        cy += gap;
                        let th = measure_wrapped_text(
                            mem_dc,
                            fonts.title,
                            &card.title,
                            text_right - text_left,
                        );
                        draw_text_line(
                            mem_dc,
                            fonts.title,
                            COLOR_TEXT_PRIMARY,
                            &card.title,
                            RECT {
                                left: text_left,
                                top: cy,
                                right: text_right,
                                bottom: cy + th,
                            },
                            DT_LEFT | DT_WORDBREAK | DT_NOPREFIX | DT_EDITCONTROL,
                        );
                        cy += th;
                    }

                    if !card.thought.is_empty() {
                        cy += gap;
                        let line = format!("思考 · {}", card.thought);
                        let th = measure_wrapped_text(
                            mem_dc,
                            fonts.body,
                            &line,
                            text_right - text_left,
                        );
                        draw_text_line(
                            mem_dc,
                            fonts.body,
                            COLOR_TEXT_BODY,
                            &line,
                            RECT {
                                left: text_left,
                                top: cy,
                                right: text_right,
                                bottom: cy + th,
                            },
                            DT_LEFT | DT_WORDBREAK | DT_NOPREFIX | DT_EDITCONTROL,
                        );
                        cy += th;
                    }

                    if !card.next_action.is_empty() {
                        cy += gap;
                        let line = format!("下一步 · {}", card.next_action);
                        let th = measure_wrapped_text(
                            mem_dc,
                            fonts.body,
                            &line,
                            text_right - text_left,
                        );
                        draw_text_line(
                            mem_dc,
                            fonts.body,
                            COLOR_TEXT_NEXT,
                            &line,
                            RECT {
                                left: text_left,
                                top: cy,
                                right: text_right,
                                bottom: cy + th,
                            },
                            DT_LEFT | DT_WORDBREAK | DT_NOPREFIX | DT_EDITCONTROL,
                        );
                        cy += th;
                    }

                    if let Some(pct) = card.progress {
                        let bar_y = cy + scale(6, dpi);
                        let bar_h = scale(4, dpi).max(3);
                        let track_w = (text_right - text_left).max(1);
                        let fill_w = (track_w * i32::from(pct.min(100))) / 100;
                        fill_solid(
                            mem_dc,
                            RECT {
                                left: text_left,
                                top: bar_y,
                                right: text_right,
                                bottom: bar_y + bar_h,
                            },
                            COLOR_TRACK_BG,
                        );
                        if fill_w > 0 {
                            fill_solid(
                                mem_dc,
                                RECT {
                                    left: text_left,
                                    top: bar_y,
                                    right: text_left + fill_w,
                                    bottom: bar_y + bar_h,
                                },
                                accent,
                            );
                        }
                    }

                    y += card_h + card_gap;
                }

                if snap.cards.len() > max_cards_shown {
                    let more = format!("+ 另有 {} 个 Agent 任务", snap.cards.len() - max_cards_shown);
                    draw_text_line(
                        mem_dc,
                        fonts.small,
                        COLOR_TEXT_MUTED,
                        &more,
                        RECT {
                            left: outer_pad,
                            top: y,
                            right: w - outer_pad,
                            bottom: y + scale(18, dpi),
                        },
                        DT_RIGHT | DT_SINGLELINE | DT_NOPREFIX,
                    );
                }
            }
        }

        BitBlt(hdc, 0, 0, w, h, mem_dc, 0, 0, SRCCOPY);
        SelectObject(mem_dc, old_bmp);
        DeleteObject(mem_bmp);
        DeleteDC(mem_dc);
        EndPaint(hwnd, &ps);
    }
}

unsafe extern "system" fn tray_wnd_proc(
    hwnd: HWND,
    msg: u32,
    w_param: usize,
    l_param: isize,
) -> isize {
    let taskbar_msg = UI_CTX.with(|slot| {
        slot.borrow()
            .as_ref()
            .map(|c| c.taskbar_created_msg)
            .unwrap_or(0)
    });
    if taskbar_msg != 0 && msg == taskbar_msg {
        add_tray_icon();
        return 0;
    }

    match msg {
        WM_APP_REFRESH => {
            sync_hud_window();
            0
        }
        WM_TRAYICON => {
            let ev = (l_param as u32) & 0xFFFF;
            match ev {
                WM_LBUTTONUP | WM_LBUTTONDBLCLK => {
                    handle_tray_command(ID_MENU_TOGGLE_VISIBLE);
                }
                WM_RBUTTONUP | WM_CONTEXTMENU => {
                    show_tray_menu();
                }
                _ => {}
            }
            0
        }
        WM_COMMAND => {
            handle_tray_command(w_param & 0xFFFF);
            0
        }
        WM_DESTROY => {
            remove_tray_icon(hwnd);
            let hud_hwnd = UI_CTX.with(|slot| slot.borrow().as_ref().map(|c| c.hud_hwnd));
            if let Some(h) = hud_hwnd {
                if !h.is_null() {
                    DestroyWindow(h);
                }
            }
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(hwnd, msg, w_param, l_param),
    }
}

unsafe extern "system" fn hud_wnd_proc(
    hwnd: HWND,
    msg: u32,
    w_param: usize,
    l_param: isize,
) -> isize {
    match msg {
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            paint_hud(hwnd);
            0
        }
        WM_NCHITTEST => {
            let click_through = UI_CTX.with(|slot| {
                slot.borrow()
                    .as_ref()
                    .and_then(|ctx| ctx.state.lock().ok().map(|g| g.click_through))
                    .unwrap_or(true)
            });
            if !click_through {
                HTCAPTION
            } else {
                DefWindowProcW(hwnd, msg, w_param, l_param)
            }
        }
        WM_EXITSIZEMOVE => {
            let mut rc = RECT::default();
            if GetWindowRect(hwnd, &mut rc) != 0 {
                UI_CTX.with(|slot| {
                    if let Some(ctx) = slot.borrow_mut().as_mut() {
                        ctx.dragged_pos = Some((rc.left, rc.top));
                    }
                });
            }
            0
        }
        WM_CLOSE => {
            // Hide instead of destroying HUD if closed directly
            UI_CTX.with(|slot| {
                if let Some(ctx) = slot.borrow().as_ref() {
                    if let Ok(mut guard) = ctx.state.lock() {
                        guard.visible = false;
                    }
                }
            });
            ShowWindow(hwnd, SW_HIDE);
            0
        }
        _ => DefWindowProcW(hwnd, msg, w_param, l_param),
    }
}
