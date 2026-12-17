#![cfg(windows)]

use crate::canvas::{Canvas, RectF, Rgba};
use crate::pet::{PetActivity, PuppetModel, SpriteFrame};
use crate::state::{
    execute_prepared_launch, now_epoch_ms, AgentCard, AgentStatus, Corner, HudSnapshot, HudView,
    LogTone, SharedState, UiNotifier, MIN_OPACITY,
};
use crate::theme::{ThemeId, ThemePalette};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::Arc;
use std::thread;

type HWND = *mut c_void;
type HINSTANCE = *mut c_void;
type HICON = *mut c_void;
type HCURSOR = *mut c_void;
type HBRUSH = *mut c_void;
type HDC = *mut c_void;
type HBITMAP = *mut c_void;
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
const CS_DBLCLKS: u32 = 0x0008;

const SW_HIDE: i32 = 0;
const SW_SHOWNOACTIVATE: i32 = 4;

const GWL_EXSTYLE: i32 = -20;
const HWND_TOPMOST: HWND = -1isize as HWND;
const SWP_NOSIZE: u32 = 0x0001;
const SWP_NOMOVE: u32 = 0x0002;
const SWP_NOZORDER: u32 = 0x0004;
const SWP_NOREDRAW: u32 = 0x0008;
const SWP_NOACTIVATE: u32 = 0x0010;
const SWP_FRAMECHANGED: u32 = 0x0020;
const SWP_SHOWWINDOW: u32 = 0x0040;

const ULW_ALPHA: u32 = 0x0000_0002;
const LWA_ALPHA: u32 = 0x0000_0002;
const SRCCOPY: u32 = 0x00CC_0020;
const AC_SRC_OVER: u8 = 0x00;
const AC_SRC_ALPHA: u8 = 0x01;
const WDA_EXCLUDEFROMCAPTURE: u32 = 0x0000_0011;

const DWMWA_USE_IMMERSIVE_DARK_MODE: u32 = 20;
const DWMWA_WINDOW_CORNER_PREFERENCE: u32 = 33;
const DWMWA_BORDER_COLOR: u32 = 34;
const DWMWCP_ROUND: u32 = 2;
const WCA_ACCENT_POLICY: u32 = 19;
const ACCENT_ENABLE_ACRYLICBLURBEHIND: u32 = 4;

const SPI_GETWORKAREA: u32 = 0x0030;
const SM_XVIRTUALSCREEN: i32 = 76;
const SM_YVIRTUALSCREEN: i32 = 77;
const SM_CXVIRTUALSCREEN: i32 = 78;
const SM_CYVIRTUALSCREEN: i32 = 79;

const WM_NULL: u32 = 0x0000;
const WM_DESTROY: u32 = 0x0002;
const WM_PAINT: u32 = 0x000F;
const WM_CLOSE: u32 = 0x0010;
const WM_ERASEBKGND: u32 = 0x0014;
const WM_SETCURSOR: u32 = 0x0020;
const WM_MOUSEACTIVATE: u32 = 0x0021;
const WM_CONTEXTMENU: u32 = 0x007B;
const WM_COMMAND: u32 = 0x0111;
const WM_TIMER: u32 = 0x0113;
const WM_MOUSEMOVE: u32 = 0x0200;
const WM_LBUTTONDOWN: u32 = 0x0201;
const WM_LBUTTONUP: u32 = 0x0202;
const WM_LBUTTONDBLCLK: u32 = 0x0203;
const WM_RBUTTONUP: u32 = 0x0205;
const WM_MOUSEWHEEL: u32 = 0x020A;
const WM_CAPTURECHANGED: u32 = 0x0215;
const WM_MOUSELEAVE: u32 = 0x02A3;
const WM_APP: u32 = 0x8000;
const WM_APP_REFRESH: u32 = WM_APP + 1;
const WM_TRAYICON: u32 = WM_APP + 2;

const TIMER_ID_TELEMETRY: usize = 1;
const TIMER_ID_ANIM: usize = 2;
const ANIM_INTERVAL_MS: u32 = 62; // ~16 FPS smooth 2D puppet animation
const PET_CROSSFADE_TICKS: u8 = 4; // ~248ms smoothstep pose crossfade
const PET_LOGICAL_SIZE: i32 = 176;
const MATRIX_ORDER_PREPEND: i32 = 0;
const HTCLIENT: isize = 1;
const MA_NOACTIVATE: isize = 3;
const TME_LEAVE: u32 = 0x0000_0002;

const NIF_MESSAGE: u32 = 0x0000_0001;
const NIF_ICON: u32 = 0x0000_0002;
const NIF_TIP: u32 = 0x0000_0004;
const NIM_ADD: u32 = 0x0000_0000;
const NIM_DELETE: u32 = 0x0000_0002;

const MF_STRING: u32 = 0x0000_0000;
const MF_CHECKED: u32 = 0x0000_0008;
const MF_SEPARATOR: u32 = 0x0000_0800;
const TPM_RIGHTBUTTON: u32 = 0x0002;
const TPM_BOTTOMALIGN: u32 = 0x0020;

const IDI_APP_ICON: *const u16 = 1 as *const u16;
const IDI_APPLICATION: *const u16 = 32512 as *const u16;
const IMAGE_ICON: u32 = 1;
const LR_DEFAULTCOLOR: u32 = 0x0000;
const LR_DEFAULTSIZE: u32 = 0x0040;
const LR_SHARED: u32 = 0x8000;
const IDC_ARROW: *const u16 = 32512 as *const u16;
const IDC_SIZEALL: *const u16 = 32646 as *const u16;
const IDC_HAND: *const u16 = 32649 as *const u16;
const ERROR_ALREADY_EXISTS: u32 = 183;
const LOGPIXELSY: i32 = 90;

const APP_ICO_BYTES: &[u8] = include_bytes!("../assets/savemyliver.ico");

const PIXEL_FORMAT_32BPP_PARGB: i32 = 0x000E_200B;
const TEXT_RENDERING_HINT_ANTI_ALIAS_GRID_FIT: i32 = 3;
const SMOOTHING_MODE_HIGH_QUALITY: i32 = 2;
const INTERPOLATION_MODE_NEAREST_NEIGHBOR: i32 = 5;
const INTERPOLATION_MODE_HIGH_QUALITY_BICUBIC: i32 = 7;
const PIXEL_OFFSET_MODE_HALF: i32 = 4;
const WRAP_MODE_TILE_FLIP_XY: i32 = 3;
const FONT_STYLE_REGULAR: i32 = 0;
const FONT_STYLE_BOLD: i32 = 1;
const UNIT_PIXEL: i32 = 2;
const STRING_FORMAT_FLAGS_NO_WRAP: i32 = 0x1000;
const STRING_ALIGNMENT_NEAR: i32 = 0;
const STRING_ALIGNMENT_CENTER: i32 = 1;
const STRING_ALIGNMENT_FAR: i32 = 2;
const STRING_TRIMMING_WORD: i32 = 2;
const STRING_TRIMMING_ELLIPSIS_CHAR: i32 = 3;

const ID_MENU_TOGGLE_VISIBLE: usize = 1001;
const ID_MENU_TOGGLE_CLICK_THROUGH: usize = 1002;
const ID_MENU_TOGGLE_COLLAPSED: usize = 1003;
const ID_MENU_OPEN_SETTINGS: usize = 1004;
const ID_MENU_DAILY_LAUNCH: usize = 1005;
const ID_MENU_CYCLE_CORNER: usize = 1006;
const ID_MENU_CLEAR_CARDS: usize = 1007;
const ID_MENU_RELOAD_CONFIG: usize = 1008;
const ID_MENU_EXIT: usize = 1009;
const ID_MENU_TOGGLE_DIALOG: usize = 1010;
const ID_MENU_TOGGLE_SPEECH: usize = 1011;
const ID_MENU_RESTORE_PET: usize = 1012;
const ID_MENU_SETUP_DAILY: usize = 1013;
const ID_MENU_PRESET_BASE: usize = 2000;

const FRAME_DIMENSION_TIME: GUID = GUID {
    data1: 0x6aed_bd6d,
    data2: 0x3fb5,
    data3: 0x418a,
    data4: [0x83, 0xa6, 0x7f, 0x45, 0x22, 0x9d, 0xc8, 0x72],
};

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct POINT {
    x: i32,
    y: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct SIZE {
    cx: i32,
    cy: i32,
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
#[derive(Clone, Copy)]
struct BLENDFUNCTION {
    blend_op: u8,
    blend_flags: u8,
    source_constant_alpha: u8,
    alpha_format: u8,
}

#[repr(C)]
struct TRACKMOUSEEVENT {
    cb_size: u32,
    dw_flags: u32,
    hwnd_track: HWND,
    dw_hover_time: u32,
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

#[repr(C)]
struct MARGINS {
    cx_left_width: i32,
    cx_right_width: i32,
    cy_top_height: i32,
    cy_bottom_height: i32,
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
struct AccentPolicy {
    accent_state: u32,
    accent_flags: u32,
    gradient_color: u32,
    animation_id: u32,
}

#[repr(C)]
struct WindowCompositionAttributeData {
    attribute: u32,
    data: *mut c_void,
    size_of_data: usize,
}

#[repr(C)]
struct GdiplusStartupInput {
    gdiplus_version: u32,
    debug_event_callback: *mut c_void,
    suppress_background_thread: BOOL,
    suppress_external_codecs: BOOL,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct GpRectF {
    x: f32,
    y: f32,
    width: f32,
    height: f32,
}

impl From<RectF> for GpRectF {
    fn from(r: RectF) -> Self {
        Self {
            x: r.x,
            y: r.y,
            width: r.w,
            height: r.h,
        }
    }
}

#[link(name = "kernel32")]
extern "system" {
    fn GetModuleHandleW(lp_module_name: *const u16) -> HINSTANCE;
    fn GetProcAddress(h_module: HINSTANCE, lp_proc_name: *const u8) -> *const c_void;
    fn CreateMutexW(
        lp_mutex_attributes: *mut c_void,
        b_initial_owner: BOOL,
        lp_name: *const u16,
    ) -> HANDLE;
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
    fn GetMessageW(
        lp_msg: *mut MSG,
        h_wnd: HWND,
        w_msg_filter_min: u32,
        w_msg_filter_max: u32,
    ) -> BOOL;
    fn TranslateMessage(lp_msg: *const MSG) -> BOOL;
    fn DispatchMessageW(lp_msg: *const MSG) -> isize;
    fn PostMessageW(h_wnd: HWND, msg: u32, w_param: usize, l_param: isize) -> BOOL;
    fn PostQuitMessage(n_exit_code: i32);
    fn ShowWindow(h_wnd: HWND, n_cmd_show: i32) -> BOOL;
    fn SetTimer(h_wnd: HWND, n_id_event: usize, u_elapse: u32, lp_timer_func: *const c_void) -> usize;
    fn KillTimer(h_wnd: HWND, u_id_event: usize) -> BOOL;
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
    fn UpdateLayeredWindow(
        h_wnd: HWND,
        hdc_dst: HDC,
        ppt_dst: *const POINT,
        psize: *const SIZE,
        hdc_src: HDC,
        ppt_src: *const POINT,
        cr_key: u32,
        pblend: *const BLENDFUNCTION,
        dw_flags: u32,
    ) -> BOOL;
    fn SetLayeredWindowAttributes(
        h_wnd: HWND,
        cr_key: u32,
        b_alpha: u8,
        dw_flags: u32,
    ) -> BOOL;
    fn BeginPaint(h_wnd: HWND, lp_paint: *mut PAINTSTRUCT) -> HDC;
    fn EndPaint(h_wnd: HWND, lp_paint: *const PAINTSTRUCT) -> BOOL;
    fn InvalidateRect(h_wnd: HWND, lp_rect: *const RECT, b_erase: BOOL) -> BOOL;
    fn UpdateWindow(h_wnd: HWND) -> BOOL;
    fn SetWindowDisplayAffinity(h_wnd: HWND, dw_affinity: u32) -> BOOL;
    fn SystemParametersInfoW(
        ui_action: u32,
        ui_param: u32,
        pv_param: *mut c_void,
        f_win_ini: u32,
    ) -> BOOL;
    fn GetSystemMetrics(n_index: i32) -> i32;
    fn GetDC(h_wnd: HWND) -> HDC;
    fn ReleaseDC(h_wnd: HWND, h_dc: HDC) -> i32;
    fn LoadIconW(h_instance: HINSTANCE, lp_icon_name: *const u16) -> HICON;
    fn LoadImageW(
        h_inst: HINSTANCE,
        name: *const u16,
        img_type: u32,
        cx: i32,
        cy: i32,
        fu_load: u32,
    ) -> HANDLE;
    fn LoadCursorW(h_instance: HINSTANCE, lp_cursor_name: *const u16) -> HCURSOR;
    fn SetCursor(h_cursor: HCURSOR) -> HCURSOR;
    fn SetCapture(h_wnd: HWND) -> HWND;
    fn ReleaseCapture() -> BOOL;
    fn TrackMouseEvent(lp_event_track: *mut TRACKMOUSEEVENT) -> BOOL;
    fn CreateIconFromResourceEx(
        presbits: *const u8,
        dw_res_size: u32,
        f_icon: BOOL,
        dw_ver: u32,
        cx_desired: i32,
        cy_desired: i32,
        flags: u32,
    ) -> HICON;
    fn DestroyIcon(h_icon: HICON) -> BOOL;
    fn CreatePopupMenu() -> HMENU;
    fn AppendMenuW(
        h_menu: HMENU,
        u_flags: u32,
        u_id_new_item: usize,
        lp_new_item: *const u16,
    ) -> BOOL;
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
    fn MessageBoxW(
        h_wnd: HWND,
        lp_text: *const u16,
        lp_caption: *const u16,
        u_type: u32,
    ) -> i32;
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
    fn CreateDIBSection(
        hdc: HDC,
        pbmi: *const BITMAPINFO,
        usage: u32,
        ppv_bits: *mut *mut c_void,
        h_section: HANDLE,
        offset: u32,
    ) -> HBITMAP;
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
    fn GetDeviceCaps(hdc: HDC, index: i32) -> i32;
}

#[link(name = "dwmapi")]
extern "system" {
    fn DwmExtendFrameIntoClientArea(h_wnd: HWND, p_mar_inset: *const MARGINS) -> i32;
    fn DwmSetWindowAttribute(
        hwnd: HWND,
        dw_attribute: u32,
        pv_attribute: *const c_void,
        cb_attribute: u32,
    ) -> i32;
}

#[link(name = "shell32")]
extern "system" {
    fn Shell_NotifyIconW(dw_message: u32, lp_data: *const NOTIFYICONDATAW) -> BOOL;
}

#[link(name = "gdiplus")]
extern "system" {
    fn GdiplusStartup(
        token: *mut usize,
        input: *const GdiplusStartupInput,
        output: *mut c_void,
    ) -> i32;
    fn GdiplusShutdown(token: usize);
    fn GdipCreateBitmapFromScan0(
        width: i32,
        height: i32,
        stride: i32,
        format: i32,
        scan0: *mut u8,
        bitmap: *mut *mut c_void,
    ) -> i32;
    fn GdipLoadImageFromFile(filename: *const u16, image: *mut *mut c_void) -> i32;
    fn GdipGetImageWidth(image: *mut c_void, width: *mut u32) -> i32;
    fn GdipGetImageHeight(image: *mut c_void, height: *mut u32) -> i32;
    fn GdipImageGetFrameCount(
        image: *mut c_void,
        dimension_id: *const GUID,
        count: *mut u32,
    ) -> i32;
    fn GdipImageSelectActiveFrame(
        image: *mut c_void,
        dimension_id: *const GUID,
        frame_index: u32,
    ) -> i32;
    fn GdipDrawImageRect(
        graphics: *mut c_void,
        image: *mut c_void,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
    ) -> i32;
    fn GdipDrawImageRectRect(
        graphics: *mut c_void,
        image: *mut c_void,
        dstx: f32,
        dsty: f32,
        dstwidth: f32,
        dstheight: f32,
        srcx: f32,
        srcy: f32,
        srcwidth: f32,
        srcheight: f32,
        src_unit: i32,
        image_attributes: *const c_void,
        callback: *const c_void,
        callback_data: *mut c_void,
    ) -> i32;
    fn GdipResetWorldTransform(graphics: *mut c_void) -> i32;
    fn GdipTranslateWorldTransform(
        graphics: *mut c_void,
        dx: f32,
        dy: f32,
        order: i32,
    ) -> i32;
    fn GdipRotateWorldTransform(
        graphics: *mut c_void,
        angle: f32,
        order: i32,
    ) -> i32;
    fn GdipScaleWorldTransform(
        graphics: *mut c_void,
        sx: f32,
        sy: f32,
        order: i32,
    ) -> i32;
    fn GdipCreateImageAttributes(imageattr: *mut *mut c_void) -> i32;
    fn GdipSetImageAttributesWrapMode(
        imageattr: *mut c_void,
        wrap: i32,
        argb: u32,
        clamp: BOOL,
    ) -> i32;
    fn GdipDisposeImageAttributes(imageattr: *mut c_void) -> i32;
    fn GdipDisposeImage(image: *mut c_void) -> i32;
    fn GdipGetImageGraphicsContext(image: *mut c_void, graphics: *mut *mut c_void) -> i32;
    fn GdipDeleteGraphics(graphics: *mut c_void) -> i32;
    fn GdipSetTextRenderingHint(graphics: *mut c_void, mode: i32) -> i32;
    fn GdipSetSmoothingMode(graphics: *mut c_void, mode: i32) -> i32;
    fn GdipSetInterpolationMode(graphics: *mut c_void, mode: i32) -> i32;
    fn GdipSetPixelOffsetMode(graphics: *mut c_void, mode: i32) -> i32;
    fn GdipCreateFontFamilyFromName(
        name: *const u16,
        collection: *mut c_void,
        font_family: *mut *mut c_void,
    ) -> i32;
    fn GdipGetGenericFontFamilySansSerif(native_family: *mut *mut c_void) -> i32;
    fn GdipDeleteFontFamily(font_family: *mut c_void) -> i32;
    fn GdipCreateFont(
        font_family: *const c_void,
        em_size: f32,
        style: i32,
        unit: i32,
        font: *mut *mut c_void,
    ) -> i32;
    fn GdipDeleteFont(font: *mut c_void) -> i32;
    fn GdipCreateSolidFill(color: u32, brush: *mut *mut c_void) -> i32;
    fn GdipDeleteBrush(brush: *mut c_void) -> i32;
    fn GdipCreateStringFormat(
        format_attributes: i32,
        language: u16,
        format: *mut *mut c_void,
    ) -> i32;
    fn GdipSetStringFormatAlign(format: *mut c_void, align: i32) -> i32;
    fn GdipSetStringFormatLineAlign(format: *mut c_void, align: i32) -> i32;
    fn GdipSetStringFormatTrimming(format: *mut c_void, trimming: i32) -> i32;
    fn GdipDeleteStringFormat(format: *mut c_void) -> i32;
    fn GdipMeasureString(
        graphics: *mut c_void,
        string: *const u16,
        length: i32,
        font: *const c_void,
        layout_rect: *const GpRectF,
        string_format: *const c_void,
        bounding_box: *mut GpRectF,
        codepoints_fitted: *mut i32,
        lines_filled: *mut i32,
    ) -> i32;
    fn GdipDrawString(
        graphics: *mut c_void,
        string: *const u16,
        length: i32,
        font: *const c_void,
        layout_rect: *const GpRectF,
        string_format: *const c_void,
        brush: *const c_void,
    ) -> i32;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HitZone {
    None,
    DragArea,
    HeaderDrag,
    BtnSettings,
    BtnBack,
    Page(HudView),
    Channel(&'static str),
    RefreshChannels,
    CopyConfig,
    CopyGuide,
    OpenFolder,
    BtnClickThrough,
    BtnHide,
    BtnDailyLaunch,
    BtnClearCards,
    BtnStopRun(u128),
    AgentTab(usize),
    BtnAutoTheme,
    ThemeCard(ThemeId),
    OpacitySlider,
    PetOption(usize),
    SwitchSpeech,
    SwitchClickThrough,
    BtnResetPrefs,
    BtnSavePrefs,
}

impl HitZone {
    fn is_interactive(self) -> bool {
        !matches!(self, HitZone::None | HitZone::DragArea | HitZone::HeaderDrag)
    }
}

#[derive(Clone, Default)]
struct HitMap {
    panel: RectF,
    header: RectF,
    slider_track: RectF,
    controls: Vec<(HitZone, RectF)>,
}

impl Default for RectF {
    fn default() -> Self {
        RectF::new(0.0, 0.0, 0.0, 0.0)
    }
}

impl HitMap {
    fn push(&mut self, zone: HitZone, rect: RectF) {
        self.controls.push((zone, rect));
    }

    fn hit_test(&self, x: f32, y: f32) -> HitZone {
        for &(zone, rect) in self.controls.iter().rev() {
            if rect.contains(x, y) {
                return zone;
            }
        }
        if self.header.contains(x, y) {
            HitZone::HeaderDrag
        } else if self.panel.contains(x, y) {
            HitZone::DragArea
        } else {
            HitZone::None
        }
    }
}

struct GdiplusSession {
    token: usize,
}

impl GdiplusSession {
    fn start() -> Result<Self, String> {
        let input = GdiplusStartupInput {
            gdiplus_version: 1,
            debug_event_callback: null_mut(),
            suppress_background_thread: 0,
            suppress_external_codecs: 0,
        };
        let mut token: usize = 0;
        let status = unsafe { GdiplusStartup(&mut token, &input, null_mut()) };
        if status != 0 {
            return Err(format!("GdiplusStartup failed with status {status}"));
        }
        Ok(Self { token })
    }
}

impl Drop for GdiplusSession {
    fn drop(&mut self) {
        if self.token != 0 {
            unsafe {
                GdiplusShutdown(self.token);
            }
        }
    }
}

struct GpFontSet {
    ui_family: *mut c_void,
    mono_family: *mut c_void,
    headline_sm: *mut c_void,
    title_md: *mut c_void,
    body_md: *mut c_void,
    body_sm: *mut c_void,
    label_lg: *mut c_void,
    label_sm: *mut c_void,
    mono_metric: *mut c_void,
    mono_sm: *mut c_void,
    fmt_wrap: *mut c_void,
    fmt_single_left: *mut c_void,
    fmt_single_center: *mut c_void,
    fmt_single_right: *mut c_void,
}

impl GpFontSet {
    fn new(dpi: i32) -> Option<Self> {
        let s = (dpi as f32) / 96.0;
        unsafe {
            let mut ui_family: *mut c_void = null_mut();
            for name in ["Microsoft YaHei UI", "Segoe UI"] {
                let wide = to_wide(name);
                if GdipCreateFontFamilyFromName(wide.as_ptr(), null_mut(), &mut ui_family) == 0
                    && !ui_family.is_null()
                {
                    break;
                }
            }
            if ui_family.is_null() {
                GdipGetGenericFontFamilySansSerif(&mut ui_family);
            }
            if ui_family.is_null() {
                return None;
            }

            let mut mono_family: *mut c_void = null_mut();
            for name in ["Cascadia Mono", "Consolas", "Segoe UI"] {
                let wide = to_wide(name);
                if GdipCreateFontFamilyFromName(wide.as_ptr(), null_mut(), &mut mono_family) == 0
                    && !mono_family.is_null()
                {
                    break;
                }
            }
            if mono_family.is_null() {
                GdipGetGenericFontFamilySansSerif(&mut mono_family);
            }

            let make_font = |fam: *mut c_void, px: f32, style: i32| -> *mut c_void {
                let mut f: *mut c_void = null_mut();
                let target = if fam.is_null() { ui_family } else { fam };
                GdipCreateFont(target, px * s, style, UNIT_PIXEL, &mut f);
                f
            };
            let make_fmt = |flags: i32, align: i32, line_align: i32, trim: i32| -> *mut c_void {
                let mut fmt: *mut c_void = null_mut();
                GdipCreateStringFormat(flags, 0, &mut fmt);
                if !fmt.is_null() {
                    GdipSetStringFormatAlign(fmt, align);
                    GdipSetStringFormatLineAlign(fmt, line_align);
                    GdipSetStringFormatTrimming(fmt, trim);
                }
                fmt
            };

            Some(Self {
                ui_family,
                mono_family,
                headline_sm: make_font(ui_family, 16.5, FONT_STYLE_BOLD),
                title_md: make_font(ui_family, 15.0, FONT_STYLE_BOLD),
                body_md: make_font(ui_family, 13.5, FONT_STYLE_REGULAR),
                body_sm: make_font(ui_family, 12.5, FONT_STYLE_REGULAR),
                label_lg: make_font(ui_family, 13.5, FONT_STYLE_BOLD),
                label_sm: make_font(ui_family, 11.5, FONT_STYLE_BOLD),
                mono_metric: make_font(mono_family, 14.5, FONT_STYLE_BOLD),
                mono_sm: make_font(mono_family, 12.0, FONT_STYLE_REGULAR),
                fmt_wrap: make_fmt(
                    0,
                    STRING_ALIGNMENT_NEAR,
                    STRING_ALIGNMENT_NEAR,
                    STRING_TRIMMING_WORD,
                ),
                fmt_single_left: make_fmt(
                    STRING_FORMAT_FLAGS_NO_WRAP,
                    STRING_ALIGNMENT_NEAR,
                    STRING_ALIGNMENT_CENTER,
                    STRING_TRIMMING_ELLIPSIS_CHAR,
                ),
                fmt_single_center: make_fmt(
                    STRING_FORMAT_FLAGS_NO_WRAP,
                    STRING_ALIGNMENT_CENTER,
                    STRING_ALIGNMENT_CENTER,
                    STRING_TRIMMING_ELLIPSIS_CHAR,
                ),
                fmt_single_right: make_fmt(
                    STRING_FORMAT_FLAGS_NO_WRAP,
                    STRING_ALIGNMENT_FAR,
                    STRING_ALIGNMENT_CENTER,
                    STRING_TRIMMING_ELLIPSIS_CHAR,
                ),
            })
        }
    }
}

impl Drop for GpFontSet {
    fn drop(&mut self) {
        unsafe {
            for f in [
                self.headline_sm,
                self.title_md,
                self.body_md,
                self.body_sm,
                self.label_lg,
                self.label_sm,
                self.mono_metric,
                self.mono_sm,
            ] {
                if !f.is_null() {
                    GdipDeleteFont(f);
                }
            }
            for fmt in [
                self.fmt_wrap,
                self.fmt_single_left,
                self.fmt_single_center,
                self.fmt_single_right,
            ] {
                if !fmt.is_null() {
                    GdipDeleteStringFormat(fmt);
                }
            }
            if !self.mono_family.is_null() {
                GdipDeleteFontFamily(self.mono_family);
            }
            if !self.ui_family.is_null() {
                GdipDeleteFontFamily(self.ui_family);
            }
        }
    }
}

#[derive(Clone, Copy)]
struct PuppetPose {
    initialized: bool,
    body_dy: f32,
    body_rot: f32,
    breath_sy: f32,
    head_rot: f32,
    hair_rot: f32,
    bangs_rot: f32,
    twintail_l_rot: f32,
    twintail_r_rot: f32,
    ahoge_rot: f32,
    tail_rot: f32,
    fin_near_rot: f32,
    fin_far_rot: f32,
    arm_near_rot: f32,
    arm_far_rot: f32,
    leg_front_rot: f32,
    leg_back_rot: f32,
    mask_progress: f32,
    gaze_x: f32,
    gaze_y: f32,
    look_x: f32,
    look_y: f32,
}

impl Default for PuppetPose {
    fn default() -> Self {
        Self {
            initialized: false,
            body_dy: 0.0,
            body_rot: 0.0,
            breath_sy: 1.0,
            head_rot: 0.0,
            hair_rot: 0.0,
            bangs_rot: 0.0,
            twintail_l_rot: 0.0,
            twintail_r_rot: 0.0,
            ahoge_rot: 0.0,
            tail_rot: 0.0,
            fin_near_rot: 0.0,
            fin_far_rot: 0.0,
            arm_near_rot: 0.0,
            arm_far_rot: 0.0,
            leg_front_rot: 0.0,
            leg_back_rot: 0.0,
            mask_progress: 0.0,
            gaze_x: 0.0,
            gaze_y: 0.0,
            look_x: 0.0,
            look_y: 0.0,
        }
    }
}

impl PuppetPose {
    fn approach(&mut self, target: Self, alpha: f32) {
        if !self.initialized {
            *self = target;
            self.initialized = true;
            return;
        }
        let a = alpha.clamp(0.05, 1.0);
        let lerp = |cur: f32, dst: f32| cur + (dst - cur) * a;
        self.body_dy = lerp(self.body_dy, target.body_dy);
        self.body_rot = lerp(self.body_rot, target.body_rot);
        self.breath_sy = lerp(self.breath_sy, target.breath_sy);
        self.head_rot = lerp(self.head_rot, target.head_rot);
        self.hair_rot = lerp(self.hair_rot, target.hair_rot);
        self.bangs_rot = lerp(self.bangs_rot, target.bangs_rot);
        self.twintail_l_rot = lerp(self.twintail_l_rot, target.twintail_l_rot);
        self.twintail_r_rot = lerp(self.twintail_r_rot, target.twintail_r_rot);
        self.ahoge_rot = lerp(self.ahoge_rot, target.ahoge_rot);
        self.tail_rot = lerp(self.tail_rot, target.tail_rot);
        self.fin_near_rot = lerp(self.fin_near_rot, target.fin_near_rot);
        self.fin_far_rot = lerp(self.fin_far_rot, target.fin_far_rot);
        self.arm_near_rot = lerp(self.arm_near_rot, target.arm_near_rot);
        self.arm_far_rot = lerp(self.arm_far_rot, target.arm_far_rot);
        self.leg_front_rot = lerp(self.leg_front_rot, target.leg_front_rot);
        self.leg_back_rot = lerp(self.leg_back_rot, target.leg_back_rot);
        // Eyemask slides linearly (~0.95s full travel at 16 FPS) so hand-pull phases play smoothly
        let mask_delta = target.mask_progress - self.mask_progress;
        if mask_delta.abs() <= 0.068 {
            self.mask_progress = target.mask_progress;
        } else {
            self.mask_progress += mask_delta.signum() * 0.068;
        }
        self.gaze_x = lerp(self.gaze_x, target.gaze_x);
        self.gaze_y = lerp(self.gaze_y, target.gaze_y);
        self.look_x = lerp(self.look_x, target.look_x);
        self.look_y = lerp(self.look_y, target.look_y);
    }
}

struct GpSurface {
    bitmap: *mut c_void,
    graphics: *mut c_void,
}

impl GpSurface {
    fn attach(canvas: &mut Canvas) -> Option<Self> {
        unsafe {
            let mut bitmap: *mut c_void = null_mut();
            let stride = canvas.width * 4;
            if GdipCreateBitmapFromScan0(
                canvas.width,
                canvas.height,
                stride,
                PIXEL_FORMAT_32BPP_PARGB,
                canvas.pixels.as_mut_ptr().cast::<u8>(),
                &mut bitmap,
            ) != 0
                || bitmap.is_null()
            {
                return None;
            }
            let mut graphics: *mut c_void = null_mut();
            if GdipGetImageGraphicsContext(bitmap, &mut graphics) != 0 || graphics.is_null() {
                GdipDisposeImage(bitmap);
                return None;
            }
            GdipSetTextRenderingHint(graphics, TEXT_RENDERING_HINT_ANTI_ALIAS_GRID_FIT);
            GdipSetSmoothingMode(graphics, SMOOTHING_MODE_HIGH_QUALITY);
            Some(Self { bitmap, graphics })
        }
    }

    fn measure_wrapped(&self, font: *mut c_void, fmt: *mut c_void, text: &str, max_w: f32) -> f32 {
        if text.is_empty() || font.is_null() || max_w <= 8.0 {
            return 0.0;
        }
        let wide: Vec<u16> = text.encode_utf16().collect();
        let layout = GpRectF {
            x: 0.0,
            y: 0.0,
            width: max_w,
            height: 1200.0,
        };
        let mut bounds = GpRectF::default();
        unsafe {
            GdipMeasureString(
                self.graphics,
                wide.as_ptr(),
                wide.len() as i32,
                font,
                &layout,
                fmt,
                &mut bounds,
                null_mut(),
                null_mut(),
            );
        }
        (bounds.height.ceil() + 2.0).max(0.0)
    }

    fn measure_single_width(&self, font: *mut c_void, fmt: *mut c_void, text: &str) -> f32 {
        if text.is_empty() || font.is_null() {
            return 0.0;
        }
        let wide: Vec<u16> = text.encode_utf16().collect();
        let layout = GpRectF {
            x: 0.0,
            y: 0.0,
            width: 1200.0,
            height: 80.0,
        };
        let mut bounds = GpRectF::default();
        unsafe {
            GdipMeasureString(
                self.graphics,
                wide.as_ptr(),
                wide.len() as i32,
                font,
                &layout,
                fmt,
                &mut bounds,
                null_mut(),
                null_mut(),
            );
        }
        (bounds.width.ceil() + 4.0).max(0.0)
    }

    /// Render a crisp mini face portrait of a layered Coopanion puppet (e.g. DaFeiYu)
    /// into a square canvas for the top-left header avatar badge.
    fn draw_puppet_avatar(&self, model: &PuppetModel, cached: &CachedPuppet, size: f32) -> bool {
        if size <= 2.0 || cached.textures.is_empty() {
            return false;
        }
        // Focus tightly on head + bangs + ahoge centered around pivots.head
        let head = model.pivot("head", [134.0, 112.0]);
        let crop_w = 120.0f32;
        let crop_x = head[0] - crop_w * 0.50;
        let crop_y = head[1] - crop_w * 0.56;
        let scale = size / crop_w;

        unsafe {
            GdipSetInterpolationMode(self.graphics, INTERPOLATION_MODE_HIGH_QUALITY_BICUBIC);
            GdipSetPixelOffsetMode(self.graphics, PIXEL_OFFSET_MODE_HALF);
            GdipResetWorldTransform(self.graphics);
            GdipScaleWorldTransform(self.graphics, scale, scale, MATRIX_ORDER_PREPEND);
            GdipTranslateWorldTransform(self.graphics, -crop_x, -crop_y, MATRIX_ORDER_PREPEND);
        }

        let draw_feat_key = |key: &str, src_box: [f32; 4]| -> bool {
            let Some(&img) = cached.textures.get(&format!("feat:{key}")) else {
                return false;
            };
            if img.is_null() {
                return false;
            }
            let [bx, by, bw, bh] = model.feat_box(src_box);
            unsafe {
                GdipDrawImageRect(self.graphics, img, bx, by, bw, bh) == 0
            }
        };

        let draw_face_features = || {
            for eye_name in ["eyeL", "eyeR"] {
                if let Some(eye) = model.feat.eyes.get(eye_name) {
                    if let Some(r) = eye.ball {
                        draw_feat_key(&format!("{eye_name}_ball"), r);
                    }
                    if let Some(r) = eye.iris {
                        draw_feat_key(&format!("{eye_name}_iris"), r);
                    }
                    if let Some(r) = eye.hl {
                        draw_feat_key(&format!("{eye_name}_hl"), r);
                    }
                    if let Some(r) = eye.lash {
                        draw_feat_key(&format!("{eye_name}_lash"), r);
                    }
                }
            }
            for mk in ["happy_mouth", "neutral_mouth"] {
                if let Some(&rect) = model.feat.sprites.get(mk) {
                    if draw_feat_key(mk, rect) {
                        break;
                    }
                }
            }
        };

        let mut drew_feat = false;
        let mut drew_any = false;
        for part in &model.parts {
            if part.blend.as_deref() == Some("multiply")
                || matches!(part.parent.as_str(), "skirtSit" | "armMaskUp" | "armMaskDown")
            {
                continue;
            }
            if !drew_feat && part.z >= 9.0 {
                draw_face_features();
                drew_feat = true;
            }
            let Some(&img) = cached.textures.get(&format!("part:{}", part.id)) else {
                continue;
            };
            if img.is_null() {
                continue;
            }
            let [bx, by, bw, bh] = part.rect;
            unsafe {
                if GdipDrawImageRect(self.graphics, img, bx, by, bw, bh) == 0 {
                    drew_any = true;
                }
            }
            if part.parent == "eyemask" {
                if let Some(&rect) = model.feat.sprites.get("eyemask_cat") {
                    draw_feat_key("eyemask_cat", rect);
                }
            }
        }
        if !drew_feat {
            draw_face_features();
        }
        unsafe {
            GdipResetWorldTransform(self.graphics);
        }
        drew_any
    }

    fn draw_text(&self, font: *mut c_void, fmt: *mut c_void, color: Rgba, text: &str, rect: RectF) {
        if text.is_empty() || font.is_null() || rect.w <= 1.0 || rect.h <= 1.0 {
            return;
        }
        let wide: Vec<u16> = text.encode_utf16().collect();
        let gp_rect: GpRectF = rect.into();
        unsafe {
            let mut brush: *mut c_void = null_mut();
            if GdipCreateSolidFill(color.to_gdiplus_argb(), &mut brush) == 0 && !brush.is_null() {
                GdipDrawString(
                    self.graphics,
                    wide.as_ptr(),
                    wide.len() as i32,
                    font,
                    &gp_rect,
                    fmt,
                    brush,
                );
                GdipDeleteBrush(brush);
            }
        }
    }

    fn draw_cached_sprite(
        &self,
        cached: &CachedPetImage,
        src_rect: Option<(u32, u32, u32, u32)>,
        dst: RectF,
        gif_tick: u64,
        pixel_art: bool,
    ) -> bool {
        if cached.image.is_null() || cached.width == 0 || cached.height == 0 {
            return false;
        }
        let (sx, sy, sw, sh) = src_rect.unwrap_or((0, 0, cached.width, cached.height));
        if sw == 0 || sh == 0 {
            return false;
        }
        unsafe {
            if cached.is_gif && cached.gif_frames > 1 {
                let frame_idx = (gif_tick as u32) % cached.gif_frames;
                let _ = GdipImageSelectActiveFrame(cached.image, &FRAME_DIMENSION_TIME, frame_idx);
            }
            GdipSetInterpolationMode(
                self.graphics,
                if pixel_art {
                    INTERPOLATION_MODE_NEAREST_NEIGHBOR
                } else {
                    INTERPOLATION_MODE_HIGH_QUALITY_BICUBIC
                },
            );
            GdipSetPixelOffsetMode(self.graphics, PIXEL_OFFSET_MODE_HALF);

            let raw_scale = (dst.w / (sw as f32)).min(dst.h / (sh as f32));
            // Never upscale low-res 128x128 Shimeji/WindowPet raster frames above 1:1 native pixels
            // (prevents blurry bicubic artifacts on Hu Tao / Nahida while keeping hi-res PNGs crisp).
            let scale = if !pixel_art && sw <= 160 && sh <= 160 {
                raw_scale.min(1.0)
            } else {
                raw_scale
            };
            let draw_w = ((sw as f32) * scale).round();
            let draw_h = ((sh as f32) * scale).round();
            let draw_x = (dst.x + (dst.w - draw_w) * 0.5).round();
            let draw_y = (dst.y + dst.h - draw_h).round();

            let mut attrs: *mut c_void = null_mut();
            let attrs_ok = GdipCreateImageAttributes(&mut attrs) == 0 && !attrs.is_null();
            if attrs_ok {
                GdipSetImageAttributesWrapMode(attrs, WRAP_MODE_TILE_FLIP_XY, 0, 0);
            }
            let status = GdipDrawImageRectRect(
                self.graphics,
                cached.image,
                draw_x,
                draw_y,
                draw_w,
                draw_h,
                sx as f32,
                sy as f32,
                sw as f32,
                sh as f32,
                UNIT_PIXEL,
                if attrs_ok { attrs } else { null() },
                null(),
                null_mut(),
            );
            if attrs_ok {
                GdipDisposeImageAttributes(attrs);
            }
            status == 0
        }
    }

    fn draw_coopanion_puppet(
        &self,
        model: &PuppetModel,
        cached: &CachedPuppet,
        canvas_w: f32,
        canvas_h: f32,
        activity: PetActivity,
        tick: u64,
        action_tick: u64,
        speaking: bool,
        gaze: (f32, f32),
        face_vis: f32,
        pose: &mut PuppetPose,
    ) -> bool {
        let [vx, vy, vw, vh] = model.view;
        if vw <= 1.0 || vh <= 1.0 || cached.textures.is_empty() {
            return false;
        }
        let pad = (canvas_w * 0.035).max(4.0);
        let scale = ((canvas_w - pad * 2.0) / vw).min((canvas_h - pad * 2.0) / vh);
        let off_x = (canvas_w - vw * scale) * 0.5 - vx * scale;
        let off_y = (canvas_h - vh * scale) - pad - vy * scale;
        let facing_sign = if face_vis < 0.0 { -1.0 } else { 1.0 };
        let gaze_x_local = gaze.0 * facing_sign;

        // Use per-action elapsed time so every motion begins smoothly at phase 0
        let t = (action_tick as f32) * 0.062;
        let sit_part = model.parts.iter().find(|p| p.parent == "skirtSit");
        let is_sit = sit_part.is_some() && matches!(activity, PetActivity::Sleep | PetActivity::Waiting);
        let sit_drop = if is_sit {
            sit_part
                .map(|p| (256.0 - (p.rect[1] + p.rect[3])).clamp(14.0, 30.0))
                .unwrap_or(17.0)
        } else {
            2.2
        };

        let body_dy = match activity {
            PetActivity::Flap => -(t * 6.4).sin().abs() * 14.5,
            PetActivity::Greet | PetActivity::Done => -(t * 5.4).sin().abs() * 12.0,
            PetActivity::Wave => -(t * 4.0).sin().abs() * 4.2,
            PetActivity::Dance => -(t * 4.5).sin().abs() * 6.8,
            PetActivity::Headpat => 3.5 + (t * 3.8).sin() * 2.2,
            PetActivity::Bow => 5.0,
            PetActivity::Shiver => 4.0 + (t * 22.0).sin().abs() * 1.4,
            PetActivity::Running | PetActivity::WalkLeft | PetActivity::WalkRight => {
                -(t * 7.2).sin().abs() * 7.0
            }
            PetActivity::Dragging => (t * 4.0).sin() * 4.0 - 10.0,
            PetActivity::Sleep | PetActivity::Waiting => sit_drop + (t * 1.4).sin() * 1.2,
            _ => (t * 1.7).sin() * 1.6,
        };
        let body_rot = match activity {
            PetActivity::Dragging => (t * 5.2).sin() * 8.5,
            PetActivity::Error => (t * 11.0).sin() * 4.5,
            PetActivity::Dance => (t * 4.5).sin() * 6.8,
            PetActivity::Bow => 11.5 + (t * 2.0).sin() * 1.2,
            PetActivity::Shiver => (t * 24.0).sin() * 3.2,
            PetActivity::Flap => (t * 6.4).cos() * 4.2,
            PetActivity::Headpat => (t * 3.0).sin() * 3.2,
            PetActivity::Running | PetActivity::WalkLeft | PetActivity::WalkRight => {
                (t * 7.2).cos() * 2.4
            }
            PetActivity::Sleep => (t * 0.85).sin() * 0.9,
            _ => (t * 0.85).sin() * 1.0 + gaze_x_local * 2.2,
        };
        let breath_sy = match activity {
            PetActivity::Headpat => 0.97 + (t * 3.8).sin() * 0.02,
            PetActivity::Shiver => 0.96 + (t * 18.0).sin() * 0.012,
            _ => 1.0 + (t * 1.7).sin() * 0.013,
        };

        let head_rot = match activity {
            PetActivity::Thinking => 7.0 + (t * 1.5).sin() * 1.4,
            PetActivity::Look => (t * 2.1).sin() * 7.2,
            PetActivity::Sleep => 7.5 + (t * 1.1).sin() * 1.6,
            PetActivity::Bow => 9.0,
            PetActivity::Dance => -(t * 4.5).sin() * 6.2,
            PetActivity::Headpat => -5.5 + (t * 3.4).sin() * 3.6,
            PetActivity::Flap | PetActivity::Greet | PetActivity::Done => (t * 5.0).sin() * 5.0,
            PetActivity::Wave => -3.0 + (t * 3.5).sin() * 3.0,
            PetActivity::Shiver => (t * 26.0).sin() * 3.8,
            PetActivity::Error => (t * 10.0).sin() * 5.5,
            _ => (t * 1.2).sin() * 1.5 + gaze_x_local * 5.5 - gaze.1 * 2.0,
        };

        let excited = matches!(
            activity,
            PetActivity::Greet
                | PetActivity::Done
                | PetActivity::Wave
                | PetActivity::Flap
                | PetActivity::Dance
                | PetActivity::Headpat
                | PetActivity::Running
                | PetActivity::WalkLeft
                | PetActivity::WalkRight
        );
        let hair_rot = (t * 1.8 - 0.6).sin() * 2.6 + body_rot * 0.55;
        let bangs_rot = (t * 1.8 - 0.3).sin() * 1.5 + body_rot * 0.25;
        let twintail_l_rot = (t * 2.4 - 0.6).sin() * if excited { 9.5 } else { 5.5 } + body_rot * 0.65;
        let twintail_r_rot = -(t * 2.4 - 0.8).sin() * if excited { 9.5 } else { 5.5 } + body_rot * 0.65;
        let target_mask_progress = if model.mask_slide_max > 0.5
            && matches!(activity, PetActivity::Sleep | PetActivity::Waiting)
        {
            1.0
        } else {
            0.0
        };
        let ahoge_rot = match activity {
            PetActivity::Flap | PetActivity::Headpat => (t * 8.0).sin() * 14.0,
            PetActivity::Dance => (t * 4.5).cos() * 11.5,
            _ if excited => (t * 6.0).sin() * 10.5,
            _ => (t * 2.8).sin() * 4.4,
        };
        let tail_rot = match activity {
            PetActivity::Flap | PetActivity::Headpat => (t * 7.6).sin() * 17.0,
            PetActivity::Dance => (t * 4.5).sin() * 14.0,
            _ if excited => (t * 5.8).sin() * 13.0,
            _ => (t * 2.2).sin() * 7.0,
        };
        let fin_near_rot = match activity {
            PetActivity::Flap => (t * 9.0).sin() * 20.0,
            PetActivity::Dance => (t * 4.5).sin() * 13.0,
            PetActivity::Headpat => (t * 6.2).sin() * 11.5,
            PetActivity::Shiver => (t * 22.0).sin() * 6.5,
            _ if excited || activity == PetActivity::Dragging => (t * 6.4).sin() * 11.5,
            _ => (t * 2.0).sin() * 4.0,
        };
        let fin_far_rot = -fin_near_rot * 0.85;

        let arm_near_rot = match activity {
            PetActivity::Wave | PetActivity::Greet => -30.0 + (t * 7.2).sin() * 18.0,
            PetActivity::Flap | PetActivity::Done => -24.0 + (t * 8.4).sin() * 20.0,
            PetActivity::Dance => -15.0 + (t * 4.5).sin() * 18.0,
            PetActivity::Bow => 14.0,
            PetActivity::Shiver => 18.0 + (t * 24.0).sin() * 4.5,
            PetActivity::Headpat => -12.0 + (t * 3.8).sin() * 7.5,
            PetActivity::Dragging => -30.0 + (t * 8.0).sin() * 16.0,
            PetActivity::Running | PetActivity::WalkLeft | PetActivity::WalkRight => {
                (t * 7.2).sin() * 17.0
            }
            PetActivity::Thinking => -12.0,
            _ => (t * 1.7).sin() * 2.8,
        };
        let arm_far_rot = match activity {
            PetActivity::Flap | PetActivity::Done => 22.0 - (t * 8.4).sin() * 18.0,
            PetActivity::Dance => 14.0 - (t * 4.5).sin() * 16.0,
            PetActivity::Bow => 12.0,
            PetActivity::Shiver => -16.0 - (t * 24.0).sin() * 4.5,
            PetActivity::Dragging => 26.0 - (t * 8.0).sin() * 14.0,
            PetActivity::Running | PetActivity::WalkLeft | PetActivity::WalkRight => {
                -(t * 7.2).sin() * 17.0
            }
            _ => -(t * 1.7).sin() * 2.4,
        };
        let (leg_front_rot, leg_back_rot) = match activity {
            PetActivity::Running | PetActivity::WalkLeft | PetActivity::WalkRight => {
                let s = (t * 7.2).sin() * 16.5;
                (s, -s)
            }
            PetActivity::Dance => {
                let s = (t * 4.5).sin() * 7.5;
                (s, -s * 0.6)
            }
            PetActivity::Dragging => {
                let s = (t * 9.0).sin() * 19.0;
                (s, -s)
            }
            _ => (0.0, 0.0),
        };
        let (target_gx, target_gy) = match activity {
            PetActivity::Look => ((t * 2.1).sin() * 2.1, -0.3),
            PetActivity::Thinking => (1.5, -1.5),
            PetActivity::Running | PetActivity::WalkLeft | PetActivity::WalkRight => (1.6, 0.0),
            _ => (gaze_x_local * 2.3, gaze.1 * 1.25),
        };
        let (target_look_x, target_look_y) = match activity {
            PetActivity::Sleep | PetActivity::Dragging | PetActivity::Error | PetActivity::Bow => {
                (0.0, 0.0)
            }
            PetActivity::Look => ((t * 2.1).sin() * 0.85, -0.15),
            PetActivity::Thinking => (0.55, -0.45),
            _ => (gaze_x_local, gaze.1),
        };

        // Smooth exponential bone damping (~250ms glide) eliminates snapping between actions
        let lerp_alpha = if matches!(activity, PetActivity::Dragging | PetActivity::Shiver) {
            0.48
        } else {
            0.24
        };
        pose.approach(
            PuppetPose {
                initialized: true,
                body_dy,
                body_rot,
                breath_sy,
                head_rot,
                hair_rot,
                bangs_rot,
                twintail_l_rot,
                twintail_r_rot,
                ahoge_rot,
                tail_rot,
                fin_near_rot,
                fin_far_rot,
                arm_near_rot,
                arm_far_rot,
                leg_front_rot,
                leg_back_rot,
                mask_progress: target_mask_progress,
                gaze_x: target_gx,
                gaze_y: target_gy,
                look_x: target_look_x,
                look_y: target_look_y,
            },
            lerp_alpha,
        );
        let p = *pose;

        // Smooth ease-in-out slide curve for forehead eyemask (when model defines mask_slide_max)
        let mask_eased = {
            let x = p.mask_progress.clamp(0.0, 1.0);
            if x < 0.5 {
                2.0 * x * x
            } else {
                1.0 - (-2.0 * x + 2.0).powi(2) * 0.5
            }
        };
        let mask_slide_y = model.mask_slide_max * mask_eased;
        let mask_pulling = model.mask_slide_max > 0.5 && p.mask_progress > 0.04 && p.mask_progress < 0.96;
        let has_mask_arms = model
            .parts
            .iter()
            .any(|pt| matches!(pt.parent.as_str(), "armMaskUp" | "armMaskDown"));
        let show_arm_mask_up = has_mask_arms && mask_pulling && p.mask_progress < 0.48;
        let show_arm_mask_down = has_mask_arms && mask_pulling && p.mask_progress >= 0.48;

        let p_body = model.pivot("body", [128.0, 256.0]);
        let p_neck = model.pivot("neck", [128.0, 140.0]);
        let p_twintail_l = model.pivot("twintailL", [94.0, 110.0]);
        let p_twintail_r = model.pivot("twintailR", [164.0, 110.0]);
        let p_ahoge = model.pivot("ahoge", [120.0, 48.0]);
        let p_tail = model.pivot("tail", [88.0, 206.0]);
        let p_fin_near = model.pivot("finNear", [80.0, 128.0]);
        let p_fin_far = model.pivot("finFar", [173.0, 126.0]);
        let p_arm_near = model.pivot("armNear", [113.0, 160.0]);
        let p_arm_far = model.pivot("armFar", [150.0, 162.0]);
        let p_leg_front = model.pivot("legFront", [140.0, 200.0]);
        let p_leg_back = model.pivot("legBack", [112.0, 200.0]);

        unsafe {
            GdipSetInterpolationMode(self.graphics, INTERPOLATION_MODE_HIGH_QUALITY_BICUBIC);
            GdipSetPixelOffsetMode(self.graphics, PIXEL_OFFSET_MODE_HALF);
        }

        let center_x = off_x + 128.0 * scale;
        let fx = if face_vis.abs() < 0.08 {
            if face_vis < 0.0 {
                -0.08
            } else {
                0.08
            }
        } else {
            face_vis
        };

        // Optional native 3/4 walk-cycle sprites (e.g. HuGanJiang natural stride) when walking with eyemask up
        if matches!(activity, PetActivity::WalkLeft | PetActivity::WalkRight)
            && !model.walk_frames.is_empty()
            && p.mask_progress < 0.08
        {
            let frame_idx = ((action_tick / 3) as usize) % model.walk_frames.len();
            if let Some(&walk_img) = cached.textures.get(&format!("walk:{frame_idx}")) {
                if !walk_img.is_null() {
                    let [wx, wy, ww, wh] = model.walk_rect.unwrap_or([48.0, 12.0, 160.0, 244.0]);
                    let phase = (t * 1.65) % 1.0;
                    let bounce = -(phase * std::f32::consts::TAU).sin().abs() * 2.8;
                    let tilt = (phase * std::f32::consts::TAU).sin() * 1.8;
                    let stretch_y = 1.0 + (phase * std::f32::consts::TAU * 2.0).sin() * 0.014;
                    let stretch_x = 1.0 / stretch_y;
                    unsafe {
                        GdipResetWorldTransform(self.graphics);
                        GdipTranslateWorldTransform(self.graphics, center_x, off_y, MATRIX_ORDER_PREPEND);
                        GdipScaleWorldTransform(self.graphics, scale * fx, scale, MATRIX_ORDER_PREPEND);
                        GdipTranslateWorldTransform(self.graphics, -128.0, 0.0, MATRIX_ORDER_PREPEND);
                        GdipTranslateWorldTransform(
                            self.graphics,
                            p_body[0],
                            p_body[1] + bounce,
                            MATRIX_ORDER_PREPEND,
                        );
                        GdipRotateWorldTransform(self.graphics, tilt, MATRIX_ORDER_PREPEND);
                        GdipScaleWorldTransform(self.graphics, stretch_x, stretch_y, MATRIX_ORDER_PREPEND);
                        GdipTranslateWorldTransform(self.graphics, -p_body[0], -p_body[1], MATRIX_ORDER_PREPEND);
                        let ok = GdipDrawImageRect(self.graphics, walk_img, wx, wy, ww, wh) == 0;
                        GdipResetWorldTransform(self.graphics);
                        if ok {
                            return true;
                        }
                    }
                }
            }
        }

        let apply_part_transform = |parent: &str| unsafe {
            GdipResetWorldTransform(self.graphics);
            // Outer view-to-canvas transform with continuous 2.5D horizontal turn around x = 128
            GdipTranslateWorldTransform(self.graphics, center_x, off_y, MATRIX_ORDER_PREPEND);
            GdipScaleWorldTransform(self.graphics, scale * fx, scale, MATRIX_ORDER_PREPEND);
            GdipTranslateWorldTransform(self.graphics, -128.0, 0.0, MATRIX_ORDER_PREPEND);

            // Root body bounce, sway & breathing around pivots.body
            GdipTranslateWorldTransform(
                self.graphics,
                p_body[0],
                p_body[1] + p.body_dy,
                MATRIX_ORDER_PREPEND,
            );
            GdipRotateWorldTransform(self.graphics, p.body_rot, MATRIX_ORDER_PREPEND);
            GdipScaleWorldTransform(self.graphics, 1.0, p.breath_sy, MATRIX_ORDER_PREPEND);
            GdipTranslateWorldTransform(self.graphics, -p_body[0], -p_body[1], MATRIX_ORDER_PREPEND);

            // Head-attached hierarchy with 2.5D depth-layered parallax toward cursor
            let on_head = matches!(
                parent,
                "headMid"
                    | "headBack"
                    | "headFront"
                    | "headFeat"
                    | "eyemask"
                    | "hairSway"
                    | "bangsSway"
                    | "twintailL"
                    | "twintailR"
                    | "ahoge"
                    | "finNear"
                    | "finFar"
                    | "pony"
                    | "tieNear"
                    | "tieFar"
            );
            if on_head {
                GdipTranslateWorldTransform(self.graphics, p_neck[0], p_neck[1], MATRIX_ORDER_PREPEND);
                GdipRotateWorldTransform(self.graphics, p.head_rot, MATRIX_ORDER_PREPEND);
                GdipTranslateWorldTransform(self.graphics, -p_neck[0], -p_neck[1], MATRIX_ORDER_PREPEND);
                let (px, py) = match parent {
                    "headBack" | "hairSway" | "pony" | "finFar" | "twintailL" | "twintailR" => {
                        (-p.look_x * 2.6, -p.look_y * 1.1)
                    }
                    "headMid" | "finNear" => (p.look_x * 1.6, p.look_y * 0.9),
                    "headFeat" => (p.look_x * 3.2, p.look_y * 1.8),
                    "headFront" | "eyemask" | "bangsSway" | "ahoge" | "tieNear" | "tieFar" => {
                        (p.look_x * 3.8, p.look_y * 2.0)
                    }
                    _ => (0.0, 0.0),
                };
                if px.abs() > 0.01 || py.abs() > 0.01 {
                    GdipTranslateWorldTransform(self.graphics, px, py, MATRIX_ORDER_PREPEND);
                }
                if parent == "eyemask" && mask_slide_y.abs() > 0.01 {
                    GdipTranslateWorldTransform(self.graphics, 0.0, mask_slide_y, MATRIX_ORDER_PREPEND);
                }
            }

            // Secondary motion per bone
            let secondary: Option<([f32; 2], f32)> = match parent {
                "hairSway" | "pony" => Some((p_neck, p.hair_rot)),
                "bangsSway" | "tieNear" | "tieFar" => Some((p_neck, p.bangs_rot)),
                "twintailL" => Some((p_twintail_l, p.twintail_l_rot)),
                "twintailR" => Some((p_twintail_r, p.twintail_r_rot)),
                "ahoge" => Some((p_ahoge, p.ahoge_rot)),
                "tailBend" => Some((p_tail, p.tail_rot)),
                "finNear" => Some((p_fin_near, p.fin_near_rot)),
                "finFar" => Some((p_fin_far, p.fin_far_rot)),
                "armNear" => Some((p_arm_near, p.arm_near_rot)),
                "armFar" => Some((p_arm_far, p.arm_far_rot)),
                "armMaskUp" => Some((p_arm_near, p.head_rot * 0.25 - (1.0 - p.mask_progress * 2.0).max(0.0) * 10.0)),
                "armMaskDown" => Some((p_arm_near, p.head_rot * 0.25 + (1.0 - p.mask_progress) * 12.0)),
                "legFront" => Some((p_leg_front, p.leg_front_rot)),
                "legBack" => Some((p_leg_back, p.leg_back_rot)),
                _ => None,
            };
            if let Some((piv, ang)) = secondary {
                if ang.abs() > 0.01 {
                    GdipTranslateWorldTransform(self.graphics, piv[0], piv[1], MATRIX_ORDER_PREPEND);
                    GdipRotateWorldTransform(self.graphics, ang, MATRIX_ORDER_PREPEND);
                    GdipTranslateWorldTransform(self.graphics, -piv[0], -piv[1], MATRIX_ORDER_PREPEND);
                }
            }
        };

        let draw_feat_layer = || {
            apply_part_transform("headFeat");
            let draw_feat_key = |key: &str, src_box: [f32; 4], dx: f32, dy: f32| -> bool {
                let Some(&img) = cached.textures.get(&format!("feat:{key}")) else {
                    return false;
                };
                if img.is_null() {
                    return false;
                }
                let [bx, by, bw, bh] = model.feat_box(src_box);
                unsafe {
                    GdipDrawImageRect(self.graphics, img, bx + dx, by + dy, bw, bh);
                }
                true
            };

            let blink_now = matches!(
                activity,
                PetActivity::Idle
                    | PetActivity::Look
                    | PetActivity::Running
                    | PetActivity::WalkLeft
                    | PetActivity::WalkRight
                    | PetActivity::Thinking
                    | PetActivity::Waiting
            ) && (tick % 64) >= 62;

            let eye_mood: Option<&str> = match activity {
                PetActivity::Dragging | PetActivity::Shiver => Some("drag"),
                PetActivity::Error => Some("dizzy"),
                PetActivity::Sleep | PetActivity::Bow => Some("sleep"),
                PetActivity::Done | PetActivity::Headpat => Some("love"),
                PetActivity::Greet | PetActivity::Wave | PetActivity::Flap | PetActivity::Dance => {
                    Some("happy")
                }
                _ if blink_now => Some("sleep"),
                _ => None,
            };

            let mut drew_override_eyes = false;
            if let Some(mood_prefix) = eye_mood {
                let fallback_prefix = if mood_prefix == "love" { "happy" } else { mood_prefix };
                let mut left_ok = false;
                let mut right_ok = false;
                for pref in [mood_prefix, fallback_prefix] {
                    if !left_ok {
                        let k = format!("{pref}_eyeL");
                        if let Some(&rect) = model.feat.sprites.get(&k) {
                            left_ok = draw_feat_key(&k, rect, 0.0, 0.0);
                        }
                    }
                    if !right_ok {
                        let k = format!("{pref}_eyeR");
                        if let Some(&rect) = model.feat.sprites.get(&k) {
                            right_ok = draw_feat_key(&k, rect, 0.0, 0.0);
                        }
                    }
                }
                drew_override_eyes = left_ok || right_ok;
            }

            if !drew_override_eyes {
                for eye_name in ["eyeL", "eyeR"] {
                    if let Some(eye) = model.feat.eyes.get(eye_name) {
                        if let Some(r) = eye.ball {
                            draw_feat_key(&format!("{eye_name}_ball"), r, 0.0, 0.0);
                        }
                        if let Some(r) = eye.iris {
                            draw_feat_key(&format!("{eye_name}_iris"), r, p.gaze_x, p.gaze_y);
                        }
                        if let Some(r) = eye.hl {
                            draw_feat_key(
                                &format!("{eye_name}_hl"),
                                r,
                                p.gaze_x * 0.45,
                                p.gaze_y * 0.45,
                            );
                        }
                        if let Some(r) = eye.lash {
                            draw_feat_key(&format!("{eye_name}_lash"), r, 0.0, 0.0);
                        }
                    }
                }
            }

            // Mouth expression
            let mouth_candidates: &[&str] = match activity {
                PetActivity::Dragging | PetActivity::Shiver => {
                    &["drag_mouth", "surprised_mouth", "neutral_mouth"]
                }
                PetActivity::Error => &["dizzy_mouth", "surprised_mouth", "neutral_mouth"],
                PetActivity::Sleep => &["sleep_mouth", "neutral_mouth"],
                PetActivity::Done | PetActivity::Headpat => {
                    &["love_mouth", "happy_mouth", "neutral_mouth"]
                }
                PetActivity::Greet
                | PetActivity::Wave
                | PetActivity::Flap
                | PetActivity::Dance
                | PetActivity::Bow => &["happy_mouth", "neutral_mouth"],
                PetActivity::Running | PetActivity::WalkLeft | PetActivity::WalkRight => {
                    if speaking || ((tick / 4) % 2 == 0) {
                        &["happy_mouth", "neutral_mouth"]
                    } else {
                        &["neutral_mouth"]
                    }
                }
                _ => {
                    if speaking && ((tick / 3) % 2 == 0) {
                        &["happy_mouth", "neutral_mouth"]
                    } else {
                        &["neutral_mouth", "happy_mouth"]
                    }
                }
            };
            for &mk in mouth_candidates {
                if let Some(&rect) = model.feat.sprites.get(mk) {
                    if draw_feat_key(mk, rect, 0.0, 0.0) {
                        break;
                    }
                }
            }
        };

        let mut drew_feat = false;
        let mut drew_any = false;
        for part in &model.parts {
            // Skip multiply-blend shadow overlays on standard alpha-over surface
            if part.blend.as_deref() == Some("multiply") {
                continue;
            }
            if is_sit && matches!(part.parent.as_str(), "skirt" | "legFront" | "legBack") {
                continue;
            }
            if !is_sit && part.parent == "skirtSit" {
                continue;
            }
            if part.parent == "armNear" && (show_arm_mask_up || show_arm_mask_down) {
                continue;
            }
            if part.parent == "armMaskUp" && !show_arm_mask_up {
                continue;
            }
            if part.parent == "armMaskDown" && !show_arm_mask_down {
                continue;
            }
            if !drew_feat && part.z >= 9.0 {
                draw_feat_layer();
                drew_feat = true;
            }
            let Some(&img) = cached.textures.get(&format!("part:{}", part.id)) else {
                continue;
            };
            if img.is_null() {
                continue;
            }
            apply_part_transform(&part.parent);
            let [bx, by, bw, bh] = part.rect;
            unsafe {
                if GdipDrawImageRect(self.graphics, img, bx, by, bw, bh) == 0 {
                    drew_any = true;
                }
            }

            // Render reactive LED dot-matrix expression locked onto the eyemask layer
            if part.parent == "eyemask" {
                let led_key: &str = if p.mask_progress >= 0.45 {
                    match activity {
                        PetActivity::Waiting => "eyemask_zzz",
                        _ => {
                            if ((tick / 42) % 2) == 0 {
                                "eyemask_sleep_eyes"
                            } else {
                                "eyemask_zzz"
                            }
                        }
                    }
                } else {
                    match activity {
                        PetActivity::Running => "eyemask_auto",
                        PetActivity::Dragging | PetActivity::Error | PetActivity::Shiver => {
                            "eyemask_shock"
                        }
                        PetActivity::Done | PetActivity::Dance | PetActivity::Flap => {
                            "eyemask_star"
                        }
                        PetActivity::Headpat
                        | PetActivity::Greet
                        | PetActivity::Wave
                        | PetActivity::Bow => "eyemask_happy",
                        PetActivity::Sleep | PetActivity::Waiting => "eyemask_sleep_eyes",
                        _ => "eyemask_cat",
                    }
                };
                let led_pair = model
                    .feat
                    .sprites
                    .get(led_key)
                    .map(|&r| (led_key, r))
                    .or_else(|| model.feat.sprites.get("eyemask_cat").map(|&r| ("eyemask_cat", r)));
                if let Some((actual_key, src_box)) = led_pair {
                    if let Some(&led_img) = cached.textures.get(&format!("feat:{actual_key}")) {
                        if !led_img.is_null() {
                            let [lx, ly, lw, lh] = model.feat_box(src_box);
                            let keep_unmirrored = fx < 0.0
                                && matches!(actual_key, "eyemask_auto" | "eyemask_zzz");
                            unsafe {
                                if keep_unmirrored {
                                    let cx = lx + lw * 0.5;
                                    let cy = ly + lh * 0.5;
                                    GdipTranslateWorldTransform(
                                        self.graphics,
                                        cx,
                                        cy,
                                        MATRIX_ORDER_PREPEND,
                                    );
                                    GdipScaleWorldTransform(
                                        self.graphics,
                                        -1.0,
                                        1.0,
                                        MATRIX_ORDER_PREPEND,
                                    );
                                    GdipTranslateWorldTransform(
                                        self.graphics,
                                        -cx,
                                        -cy,
                                        MATRIX_ORDER_PREPEND,
                                    );
                                }
                                GdipDrawImageRect(self.graphics, led_img, lx, ly, lw, lh);
                            }
                        }
                    }
                }
            }
        }
        if !drew_feat {
            draw_feat_layer();
        }

        unsafe {
            GdipResetWorldTransform(self.graphics);
        }
        drew_any
    }
}

struct CachedPuppet {
    dir: PathBuf,
    textures: BTreeMap<String, *mut c_void>,
}

impl CachedPuppet {
    fn load(dir: &Path, model: &PuppetModel) -> Self {
        let mut textures = BTreeMap::new();
        let load_one = |path: &Path| -> Option<*mut c_void> {
            if !path.is_file() {
                return None;
            }
            let wide = to_wide(&path.to_string_lossy());
            let mut img: *mut c_void = null_mut();
            let ok = unsafe { GdipLoadImageFromFile(wide.as_ptr(), &mut img) == 0 && !img.is_null() };
            if ok { Some(img) } else { None }
        };

        for part in &model.parts {
            if part.blend.as_deref() == Some("multiply") {
                continue;
            }
            let key = format!("part:{}", part.id);
            if textures.contains_key(&key) {
                continue;
            }
            if let Some(path) = model.part_image_path(dir, part) {
                if let Some(img) = load_one(&path) {
                    textures.insert(key, img);
                }
            }
        }

        for eye_name in model.feat.eyes.keys() {
            for suffix in ["ball", "iris", "hl", "lash"] {
                let fk = format!("{eye_name}_{suffix}");
                let key = format!("feat:{fk}");
                if textures.contains_key(&key) {
                    continue;
                }
                if let Some(path) = PuppetModel::feat_image_path(dir, &fk) {
                    if let Some(img) = load_one(&path) {
                        textures.insert(key, img);
                    }
                }
            }
        }
        for sprite_key in model.feat.sprites.keys() {
            let key = format!("feat:{sprite_key}");
            if textures.contains_key(&key) {
                continue;
            }
            if let Some(path) = PuppetModel::feat_image_path(dir, sprite_key) {
                if let Some(img) = load_one(&path) {
                    textures.insert(key, img);
                }
            }
        }
        for (idx, rel_path) in model.walk_frames.iter().enumerate() {
            let key = format!("walk:{idx}");
            if textures.contains_key(&key) {
                continue;
            }
            if let Some(path) = PuppetModel::walk_frame_path(dir, rel_path) {
                if let Some(img) = load_one(&path) {
                    textures.insert(key, img);
                }
            }
        }

        Self {
            dir: dir.to_path_buf(),
            textures,
        }
    }
}

impl Drop for CachedPuppet {
    fn drop(&mut self) {
        for (_, img) in std::mem::take(&mut self.textures) {
            if !img.is_null() {
                unsafe {
                    GdipDisposeImage(img);
                }
            }
        }
    }
}

struct CachedPetImage {
    path: PathBuf,
    image: *mut c_void,
    width: u32,
    height: u32,
    is_gif: bool,
    gif_frames: u32,
}

impl CachedPetImage {
    fn load(path: &Path, is_gif: bool) -> Option<Self> {
        let wide = to_wide(&path.to_string_lossy());
        unsafe {
            let mut img: *mut c_void = null_mut();
            if GdipLoadImageFromFile(wide.as_ptr(), &mut img) != 0 || img.is_null() {
                return None;
            }
            let mut w: u32 = 0;
            let mut h: u32 = 0;
            if GdipGetImageWidth(img, &mut w) != 0
                || GdipGetImageHeight(img, &mut h) != 0
                || w == 0
                || h == 0
            {
                GdipDisposeImage(img);
                return None;
            }
            let mut gif_frames: u32 = 1;
            if is_gif {
                let mut count: u32 = 0;
                if GdipImageGetFrameCount(img, &FRAME_DIMENSION_TIME, &mut count) == 0 && count > 0 {
                    gif_frames = count;
                }
            }
            Some(Self {
                path: path.to_path_buf(),
                image: img,
                width: w,
                height: h,
                is_gif,
                gif_frames,
            })
        }
    }
}

impl Drop for CachedPetImage {
    fn drop(&mut self) {
        if !self.image.is_null() {
            unsafe {
                GdipDisposeImage(self.image);
            }
            self.image = null_mut();
        }
    }
}

impl Drop for GpSurface {
    fn drop(&mut self) {
        unsafe {
            if !self.graphics.is_null() {
                GdipDeleteGraphics(self.graphics);
            }
            if !self.bitmap.is_null() {
                GdipDisposeImage(self.bitmap);
            }
        }
    }
}

struct UiContext {
    state: SharedState,
    tray_hwnd: HWND,
    pet_hwnd: HWND,
    bubble_hwnd: HWND,
    hud_hwnd: HWND,
    dock_hwnd: HWND,
    tray_icon: HICON,
    owns_tray_icon: bool,
    taskbar_created_msg: u32,
    last_corner: Corner,
    pet_pos: Option<(i32, i32)>,
    pet_size: (i32, i32),
    hud_pos: Option<(i32, i32)>,
    hud_size: (i32, i32),
    bubble_size: (i32, i32),
    cached_pet: Option<CachedPetImage>,
    cached_puppet: Option<CachedPuppet>,
    anim_tick: u64,
    pet_hovered: bool,
    pet_hover_ticks: u32,
    idle_activity: PetActivity,
    last_non_idle_activity: PetActivity,
    idle_phase_ticks_left: u32,
    idle_rng: u64,
    last_rendered_pet: String,
    last_rendered_activity: Option<PetActivity>,
    activity_start_tick: u64,
    last_pet_canvas: Option<Canvas>,
    fade_from_canvas: Option<Canvas>,
    fade_ticks_left: u8,
    puppet_pose: PuppetPose,
    pet_facing: f32,
    pet_face_vis: f32,
    pet_turn_hold_ticks: u32,
    pet_tracking_mouse: bool,
    pet_pressed: bool,
    pet_dragging: bool,
    pet_press_cursor: POINT,
    pet_press_origin: POINT,
    preset_menu_names: Vec<String>,
    agent_tab_names: Vec<String>,
    pet_option_ids: Vec<String>,
    dpi: i32,
    hud_canvas: Option<Canvas>,
    hud_click_through_applied: bool,
    last_glass_sig: Option<(u32, u32, u8)>,
    hit_map: HitMap,
    dock_hit_map: HitMap,
    dock_offset: (i32, i32),
    hovered_zone: HitZone,
    dock_hovered_zone: HitZone,
    pressed_zone: Option<HitZone>,
    dock_pressed_zone: Option<HitZone>,
    tracking_mouse: bool,
    dock_tracking_mouse: bool,
    dragging: bool,
    sliding_opacity: bool,
    dock_dragging: bool,
    drag_cursor_origin: POINT,
    drag_window_origin: POINT,
    telemetry_timer_running: bool,
    anim_timer_running: bool,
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
    let _gdip = GdiplusSession::start()?;

    let h_instance = unsafe { GetModuleHandleW(null()) };
    let tray_class = to_wide("SaveMyLiverHudTrayClass");
    let pet_class = to_wide("SaveMyLiverHudPetClass");
    let bubble_class = to_wide("SaveMyLiverHudBubbleClass");
    let hud_class = to_wide("SaveMyLiverHudOverlayClass");
    let dock_class = to_wide("SaveMyLiverHudDockClass");

    unsafe {
        let class_icon = LoadImageW(
            h_instance,
            IDI_APP_ICON,
            IMAGE_ICON,
            0,
            0,
            LR_DEFAULTSIZE | LR_SHARED,
        ) as HICON;
        let class_icon_sm = LoadImageW(
            h_instance,
            IDI_APP_ICON,
            IMAGE_ICON,
            16,
            16,
            LR_SHARED,
        ) as HICON;

        let tray_wc = WNDCLASSEXW {
            cb_size: size_of::<WNDCLASSEXW>() as u32,
            style: 0,
            lpfn_wnd_proc: Some(tray_wnd_proc),
            cb_cls_extra: 0,
            cb_wnd_extra: 0,
            h_instance,
            h_icon: class_icon,
            h_cursor: null_mut(),
            h_br_background: null_mut(),
            lpsz_menu_name: null(),
            lpsz_class_name: tray_class.as_ptr(),
            h_icon_sm: class_icon_sm,
        };
        if RegisterClassExW(&tray_wc) == 0 {
            return Err("RegisterClassExW failed for tray window".into());
        }

        let pet_wc = WNDCLASSEXW {
            cb_size: size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW | CS_DBLCLKS,
            lpfn_wnd_proc: Some(pet_wnd_proc),
            cb_cls_extra: 0,
            cb_wnd_extra: 0,
            h_instance,
            h_icon: class_icon,
            h_cursor: LoadCursorW(null_mut(), IDC_HAND),
            h_br_background: null_mut(),
            lpsz_menu_name: null(),
            lpsz_class_name: pet_class.as_ptr(),
            h_icon_sm: class_icon_sm,
        };
        if RegisterClassExW(&pet_wc) == 0 {
            return Err("RegisterClassExW failed for pet mascot window".into());
        }

        let bubble_wc = WNDCLASSEXW {
            cb_size: size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfn_wnd_proc: Some(bubble_wnd_proc),
            cb_cls_extra: 0,
            cb_wnd_extra: 0,
            h_instance,
            h_icon: class_icon,
            h_cursor: LoadCursorW(null_mut(), IDC_ARROW),
            h_br_background: null_mut(),
            lpsz_menu_name: null(),
            lpsz_class_name: bubble_class.as_ptr(),
            h_icon_sm: class_icon_sm,
        };
        if RegisterClassExW(&bubble_wc) == 0 {
            return Err("RegisterClassExW failed for pet bubble window".into());
        }

        let hud_wc = WNDCLASSEXW {
            cb_size: size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW | CS_DBLCLKS,
            lpfn_wnd_proc: Some(hud_wnd_proc),
            cb_cls_extra: 0,
            cb_wnd_extra: 0,
            h_instance,
            h_icon: class_icon,
            h_cursor: LoadCursorW(null_mut(), IDC_ARROW),
            h_br_background: null_mut(),
            lpsz_menu_name: null(),
            lpsz_class_name: hud_class.as_ptr(),
            h_icon_sm: class_icon_sm,
        };
        if RegisterClassExW(&hud_wc) == 0 {
            return Err("RegisterClassExW failed for HUD overlay window".into());
        }

        let dock_wc = WNDCLASSEXW {
            cb_size: size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW | CS_DBLCLKS,
            lpfn_wnd_proc: Some(dock_wnd_proc),
            cb_cls_extra: 0,
            cb_wnd_extra: 0,
            h_instance,
            h_icon: class_icon,
            h_cursor: LoadCursorW(null_mut(), IDC_ARROW),
            h_br_background: null_mut(),
            lpsz_menu_name: null(),
            lpsz_class_name: dock_class.as_ptr(),
            h_icon_sm: class_icon_sm,
        };
        if RegisterClassExW(&dock_wc) == 0 {
            return Err("RegisterClassExW failed for HUD dock window".into());
        }

        let tray_hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            tray_class.as_ptr(),
            to_wide("SaveMyLiver HUD Tray").as_ptr(),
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

        let pet_hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_LAYERED | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
            pet_class.as_ptr(),
            to_wide("SaveMyLiver Mascot").as_ptr(),
            WS_POPUP,
            0,
            0,
            PET_LOGICAL_SIZE,
            PET_LOGICAL_SIZE,
            null_mut(),
            null_mut(),
            h_instance,
            null_mut(),
        );
        if pet_hwnd.is_null() {
            DestroyWindow(tray_hwnd);
            return Err("CreateWindowExW failed for pet mascot window".into());
        }

        let bubble_hwnd = CreateWindowExW(
            WS_EX_TOPMOST
                | WS_EX_LAYERED
                | WS_EX_NOACTIVATE
                | WS_EX_TOOLWINDOW
                | WS_EX_TRANSPARENT,
            bubble_class.as_ptr(),
            to_wide("SaveMyLiver Speech Bubble").as_ptr(),
            WS_POPUP,
            0,
            0,
            240,
            84,
            null_mut(),
            null_mut(),
            h_instance,
            null_mut(),
        );
        if bubble_hwnd.is_null() {
            DestroyWindow(pet_hwnd);
            DestroyWindow(tray_hwnd);
            return Err("CreateWindowExW failed for pet bubble window".into());
        }

        let start_click_through = state.lock().map(|s| s.click_through).unwrap_or(false);
        let mut hud_ex_style = WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW;
        if start_click_through {
            hud_ex_style |= WS_EX_TRANSPARENT;
        }
        let hud_hwnd = CreateWindowExW(
            hud_ex_style,
            hud_class.as_ptr(),
            to_wide("SaveMyLiver HUD").as_ptr(),
            WS_POPUP,
            0,
            0,
            396,
            260,
            null_mut(),
            null_mut(),
            h_instance,
            null_mut(),
        );
        if hud_hwnd.is_null() {
            DestroyWindow(bubble_hwnd);
            DestroyWindow(pet_hwnd);
            DestroyWindow(tray_hwnd);
            return Err("CreateWindowExW failed for HUD overlay window".into());
        }
        init_dwm_glass_window(hud_hwnd);

        let dock_hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_LAYERED | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
            dock_class.as_ptr(),
            to_wide("SaveMyLiver HUD Controls").as_ptr(),
            WS_POPUP,
            0,
            0,
            148,
            34,
            null_mut(),
            null_mut(),
            h_instance,
            null_mut(),
        );
        if dock_hwnd.is_null() {
            DestroyWindow(hud_hwnd);
            DestroyWindow(bubble_hwnd);
            DestroyWindow(pet_hwnd);
            DestroyWindow(tray_hwnd);
            return Err("CreateWindowExW failed for HUD dock window".into());
        }

        let pet_excluded = SetWindowDisplayAffinity(pet_hwnd, WDA_EXCLUDEFROMCAPTURE) != 0;
        let bubble_excluded = SetWindowDisplayAffinity(bubble_hwnd, WDA_EXCLUDEFROMCAPTURE) != 0;
        let hud_excluded = SetWindowDisplayAffinity(hud_hwnd, WDA_EXCLUDEFROMCAPTURE) != 0;
        let dock_excluded = SetWindowDisplayAffinity(dock_hwnd, WDA_EXCLUDEFROMCAPTURE) != 0;
        if let Ok(mut guard) = state.lock() {
            guard.capture_excluded = pet_excluded && bubble_excluded && hud_excluded && dock_excluded;
        }

        let taskbar_created_msg = RegisterWindowMessageW(to_wide("TaskbarCreated").as_ptr());
        let dpi = query_system_dpi(pet_hwnd);
        let tray_icon_px = si(32, dpi).clamp(32, 64);
        let (tray_icon, owns_tray_icon) = load_app_icon(h_instance, tray_icon_px)
            .unwrap_or_else(|| (LoadIconW(null_mut(), IDI_APPLICATION), false));
        let initial_corner = state
            .lock()
            .map(|s| s.corner)
            .unwrap_or(Corner::BottomLeft);
        let initial_facing = match initial_corner {
            Corner::TopRight | Corner::BottomRight => -1.0,
            Corner::TopLeft | Corner::BottomLeft => 1.0,
        };

        TRAY_HWND_ATOMIC.store(tray_hwnd as isize, Ordering::SeqCst);

        UI_CTX.with(|slot| {
            *slot.borrow_mut() = Some(UiContext {
                state: Arc::clone(&state),
                tray_hwnd,
                pet_hwnd,
                bubble_hwnd,
                hud_hwnd,
                dock_hwnd,
                tray_icon,
                owns_tray_icon,
                taskbar_created_msg,
                last_corner: initial_corner,
                pet_pos: None,
                pet_size: (si(PET_LOGICAL_SIZE, dpi), si(PET_LOGICAL_SIZE, dpi)),
                hud_pos: None,
                hud_size: (si(392, dpi), si(320, dpi)),
                bubble_size: (si(240, dpi), si(84, dpi)),
                cached_pet: None,
                cached_puppet: None,
                anim_tick: 0,
                pet_hovered: false,
                pet_hover_ticks: 0,
                idle_activity: PetActivity::Idle,
                last_non_idle_activity: PetActivity::Idle,
                idle_phase_ticks_left: 96,
                idle_rng: now_epoch_ms().wrapping_mul(6364136223846793005).wrapping_add(1),
                last_rendered_pet: String::new(),
                last_rendered_activity: None,
                activity_start_tick: 0,
                last_pet_canvas: None,
                fade_from_canvas: None,
                fade_ticks_left: 0,
                puppet_pose: PuppetPose::default(),
                pet_facing: initial_facing,
                pet_face_vis: initial_facing,
                pet_turn_hold_ticks: 0,
                pet_tracking_mouse: false,
                pet_pressed: false,
                pet_dragging: false,
                pet_press_cursor: POINT::default(),
                pet_press_origin: POINT::default(),
                preset_menu_names: Vec::new(),
                agent_tab_names: Vec::new(),
                pet_option_ids: Vec::new(),
                dpi,
                hud_canvas: None,
                hud_click_through_applied: start_click_through,
                last_glass_sig: None,
                hit_map: HitMap::default(),
                dock_hit_map: HitMap::default(),
                dock_offset: (0, 0),
                hovered_zone: HitZone::None,
                dock_hovered_zone: HitZone::None,
                pressed_zone: None,
                dock_pressed_zone: None,
                tracking_mouse: false,
                dock_tracking_mouse: false,
                dragging: false,
                sliding_opacity: false,
                dock_dragging: false,
                drag_cursor_origin: POINT::default(),
                drag_window_origin: POINT::default(),
                telemetry_timer_running: false,
                anim_timer_running: false,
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
        let taken = UI_CTX.with(|slot| slot.borrow_mut().take());
        if let Some(ctx) = taken {
            if ctx.owns_tray_icon && !ctx.tray_icon.is_null() {
                DestroyIcon(ctx.tray_icon);
            }
            drop(ctx); // disposes cached_pet cleanly BEFORE GdiplusShutdown runs!
        }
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
        dpi.max(96)
    }
}

#[inline]
fn sf(px: f32, dpi: i32) -> f32 {
    px * (dpi as f32) / 96.0
}

#[inline]
fn si(px: i32, dpi: i32) -> i32 {
    ((px as f32) * (dpi as f32) / 96.0).round() as i32
}

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn select_ico_frame(ico: &[u8], target_size: u32) -> Option<&[u8]> {
    if ico.len() < 6 {
        return None;
    }
    let reserved = u16::from_le_bytes([ico[0], ico[1]]);
    let res_type = u16::from_le_bytes([ico[2], ico[3]]);
    let count = usize::from(u16::from_le_bytes([ico[4], ico[5]]));
    if reserved != 0 || res_type != 1 || count == 0 {
        return None;
    }
    let dir_end = 6usize.checked_add(count.checked_mul(16)?)?;
    if ico.len() < dir_end {
        return None;
    }

    let mut best_ge: Option<(u32, &[u8])> = None;
    let mut largest: Option<(u32, &[u8])> = None;
    for i in 0..count {
        let entry = ico.get(6 + i * 16..6 + (i + 1) * 16)?;
        let raw_w = entry[0];
        let width = if raw_w == 0 { 256 } else { u32::from(raw_w) };
        let bytes_in_res = u32::from_le_bytes([entry[8], entry[9], entry[10], entry[11]]) as usize;
        let image_offset =
            u32::from_le_bytes([entry[12], entry[13], entry[14], entry[15]]) as usize;
        let image_end = image_offset.checked_add(bytes_in_res)?;
        let slice = ico.get(image_offset..image_end)?;
        if slice.is_empty() {
            continue;
        }
        if width >= target_size && best_ge.is_none_or(|(best_w, _)| width < best_w) {
            best_ge = Some((width, slice));
        }
        if largest.is_none_or(|(max_w, _)| width > max_w) {
            largest = Some((width, slice));
        }
    }

    best_ge.or(largest).map(|(_, slice)| slice)
}

fn load_app_icon(h_instance: HINSTANCE, size_px: i32) -> Option<(HICON, bool)> {
    let target = size_px.clamp(16, 256);
    unsafe {
        let from_res = LoadImageW(
            h_instance,
            IDI_APP_ICON,
            IMAGE_ICON,
            target,
            target,
            LR_DEFAULTCOLOR,
        ) as HICON;
        if !from_res.is_null() {
            return Some((from_res, true));
        }

        let frame = select_ico_frame(APP_ICO_BYTES, target as u32)?;
        let from_mem = CreateIconFromResourceEx(
            frame.as_ptr(),
            u32::try_from(frame.len()).ok()?,
            1,
            0x0003_0000,
            target,
            target,
            LR_DEFAULTCOLOR,
        );
        if from_mem.is_null() {
            None
        } else {
            Some((from_mem, true))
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
        Some((
            ctx.tray_hwnd,
            ctx.tray_icon,
            format!("SaveMyLiver HUD ({listen})"),
        ))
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

mod menu;
mod channels;
use menu::show_tray_menu;

unsafe fn cursor_position() -> POINT {
    let mut point = POINT::default();
    unsafe { GetCursorPos(&mut point) };
    point
}

unsafe fn track_mouse_leave(hwnd: HWND) {
    let mut event = TRACKMOUSEEVENT {
        cb_size: size_of::<TRACKMOUSEEVENT>() as u32,
        dw_flags: TME_LEAVE,
        hwnd_track: hwnd,
        dw_hover_time: 0,
    };
    unsafe { TrackMouseEvent(&mut event) };
}

fn trigger_daily_launch_async() {
    let state_opt = UI_CTX.with(|slot| slot.borrow().as_ref().map(|c| Arc::clone(&c.state)));
    let Some(state) = state_opt else {
        return;
    };
    let notifier = create_ui_notifier();

    thread::spawn(move || {
        let targets = match state.lock() {
            Ok(mut guard) => guard.daily_launch_targets(),
            Err(_) => return,
        };

        if targets.is_empty() {
            if let Ok(mut guard) = state.lock() {
                guard.push_log(
                    "失败",
                    "未配置启动项（请设置 local/companion.json）",
                    LogTone::Error,
                );
                let _ = guard.upsert_card(
                    Some("启动器"),
                    Some("一键启动失败"),
                    Some("尚未配置任何本地启动项（local/companion.json）"),
                    Some(""),
                    Some("error"),
                    Some(None),
                );
            }
            notifier();
            return;
        }

        let total = targets.len();
        if let Ok(mut guard) = state.lock() {
            guard.push_log(
                "启动",
                &format!("开始启动 {total} 项：{}", targets.join("、")),
                LogTone::Primary,
            );
            let _ = guard.upsert_card(
                Some("启动器"),
                Some(&format!("一键启动 ({total} 项)")),
                Some(&format!("正在启动：{}", targets[0])),
                Some(""),
                Some("running"),
                Some(Some(10)),
            );
        }
        notifier();

        let mut ok_count = 0usize;
        let mut err_messages: Vec<String> = Vec::new();
        for (idx, name) in targets.iter().enumerate() {
            let prepared = match state.lock() {
                Ok(mut guard) => guard.prepare_launch(name),
                Err(_) => Err("state lock poisoned".to_string()),
            };
            let res = prepared.and_then(|prep| execute_prepared_launch(prep, false));
            let pct = (((idx + 1) as f32 / (total as f32)) * 100.0).round() as i64;
            if let Ok(mut guard) = state.lock() {
                match res {
                    Ok(outcome) => {
                        ok_count += 1;
                        let tone = if outcome.launched {
                            LogTone::Success
                        } else {
                            LogTone::Primary
                        };
                        guard.push_log("启动", &outcome.message, tone);
                        let _ = guard.upsert_card(
                            Some("启动器"),
                            Some(&format!("一键启动 ({}/{total})", idx + 1)),
                            Some(&outcome.message),
                            Some(""),
                            Some(if idx + 1 < total { "running" } else { "done" }),
                            Some(Some(pct)),
                        );
                    }
                    Err(err) => {
                        err_messages.push(format!("{name}: {err}"));
                        guard.push_log("失败", &format!("{name}: {err}"), LogTone::Error);
                    }
                }
            }
            notifier();
        }

        if !err_messages.is_empty() {
            if let Ok(mut guard) = state.lock() {
                let _ = guard.upsert_card(
                    Some("启动器"),
                    Some(&format!("启动部分失败（成功 {ok_count}/{total}，失败 {}）", err_messages.len())),
                    Some(&err_messages.join("；")),
                    Some(""),
                    Some("error"),
                    Some(Some(100)),
                );
            }
            notifier();
        }
    });
}

fn trigger_single_preset_async(name: String) {
    let state_opt = UI_CTX.with(|slot| slot.borrow().as_ref().map(|c| Arc::clone(&c.state)));
    let Some(state) = state_opt else {
        return;
    };
    let notifier = create_ui_notifier();
    thread::spawn(move || {
        let prepared = match state.lock() {
            Ok(mut guard) => guard.prepare_launch(&name),
            Err(_) => Err("state lock poisoned".to_string()),
        };
        let res = prepared.and_then(|prep| execute_prepared_launch(prep, false));
        if let Ok(mut guard) = state.lock() {
            match res {
                Ok(outcome) => {
                    guard.push_log("启动", &outcome.message, LogTone::Success);
                    let _ = guard.upsert_card(
                        Some("护肝启动器"),
                        Some(&format!("预设启动：{name}")),
                        Some(&outcome.message),
                        None,
                        Some("done"),
                        Some(Some(100)),
                    );
                }
                Err(err) => {
                    guard.push_log("异常", &err, LogTone::Error);
                    let _ = guard.upsert_card(
                        Some("护肝启动器"),
                        Some(&format!("预设启动失败：{name}")),
                        Some(&err),
                        None,
                        Some("error"),
                        Some(None),
                    );
                }
            }
        }
        notifier();
    });
}

fn handle_command(cmd_id: usize) {
    let mut should_exit = false;
    let mut launch_daily = false;
    let mut launch_single: Option<String> = None;

    UI_CTX.with(|slot| {
        let mut borrow = slot.borrow_mut();
        let Some(ctx) = borrow.as_mut() else {
            return;
        };
        match cmd_id {
            ID_MENU_RESTORE_PET => {
                if let Ok(mut guard) = ctx.state.lock() {
                    guard.pet.clear();
                    guard.reload_pets();
                    if guard.pet != "none" {
                        guard.visible = true;
                        guard.dialog_open = false;
                        if guard.auto_theme {
                            guard.sync_theme_to_active_pet();
                        }
                        let _ = guard.save_prefs();
                    }
                }
            }
            ID_MENU_TOGGLE_VISIBLE => {
                if let Ok(mut guard) = ctx.state.lock() {
                    guard.visible = !guard.visible;
                }
            }
            ID_MENU_TOGGLE_DIALOG => {
                if let Ok(mut guard) = ctx.state.lock() {
                    guard.visible = true;
                    if guard.pet == "none" {
                        guard.dialog_open = true;
                    } else {
                        guard.dialog_open = !guard.dialog_open;
                        if guard.dialog_open {
                            guard.view = HudView::Monitor;
                            guard.collapsed = false;
                        }
                    }
                }
                ctx.hud_pos = None;
                ctx.hovered_zone = HitZone::None;
            }
            ID_MENU_TOGGLE_SPEECH => {
                if let Ok(mut guard) = ctx.state.lock() {
                    guard.speech_enabled = !guard.speech_enabled;
                    let on = guard.speech_enabled;
                    guard.push_log(
                        "冒泡",
                        if on {
                            "已开启小人自动冒泡说话"
                        } else {
                            "已静音小人冒泡气泡"
                        },
                        LogTone::Primary,
                    );
                    if on {
                        guard.trigger_poke_reaction(Some("小气泡回来啦～有消息我会第一时间喊你！"));
                    }
                }
            }
            ID_MENU_TOGGLE_CLICK_THROUGH => {
                if let Ok(mut guard) = ctx.state.lock() {
                    guard.click_through = !guard.click_through;
                    let msg = if guard.click_through {
                        "已开启对话框鼠标穿透（小人与右上胶囊仍可点）"
                    } else {
                        "已恢复对话框正常交互"
                    };
                    guard.push_log("穿透", msg, LogTone::Primary);
                }
                ctx.hovered_zone = HitZone::None;
                ctx.dock_hovered_zone = HitZone::None;
                ctx.pressed_zone = None;
                ctx.dock_pressed_zone = None;
            }
            ID_MENU_TOGGLE_COLLAPSED => {
                if let Ok(mut guard) = ctx.state.lock() {
                    guard.collapsed = !guard.collapsed;
                    if guard.collapsed {
                        guard.view = HudView::Monitor;
                    }
                }
            }
            ID_MENU_OPEN_SETTINGS | ID_MENU_SETUP_DAILY => {
                if let Ok(mut guard) = ctx.state.lock() {
                    guard.visible = true;
                    guard.dialog_open = true;
                    guard.collapsed = false;
                    guard.click_through = false;
                    guard.reload_pets();
                    guard.view = if cmd_id == ID_MENU_SETUP_DAILY {
                        HudView::Channels
                    } else {
                        HudView::Settings
                    };
                }
                ctx.hud_pos = None;
                ctx.hovered_zone = HitZone::None;
            }
            ID_MENU_DAILY_LAUNCH => {
                launch_daily = true;
            }
            ID_MENU_CYCLE_CORNER => {
                if let Ok(mut guard) = ctx.state.lock() {
                    guard.corner = guard.corner.next();
                }
                ctx.pet_pos = None;
                ctx.hud_pos = None;
            }
            ID_MENU_CLEAR_CARDS => {
                if let Ok(mut guard) = ctx.state.lock() {
                    let _ = guard.clear_cards(None);
                }
            }
            ID_MENU_RELOAD_CONFIG => {
                if let Ok(mut guard) = ctx.state.lock() {
                    guard.reload_presets();
                    guard.reload_pets();
                    let msg = format!(
                        "已重载：{} 个启动预设，{} 个桌宠角色",
                        guard.presets.len(),
                        guard.available_pets.len()
                    );
                    guard.push_log("配置", &msg, LogTone::Neutral);
                }
            }
            ID_MENU_EXIT => {
                should_exit = true;
            }
            id if id >= ID_MENU_PRESET_BASE => {
                let idx = id - ID_MENU_PRESET_BASE;
                if let Some(name) = ctx.preset_menu_names.get(idx).cloned() {
                    launch_single = Some(name);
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
        return;
    }

    if launch_daily {
        trigger_daily_launch_async();
    } else if let Some(name) = launch_single {
        trigger_single_preset_async(name);
    }

    sync_hud_window();
}

fn handle_tray_left_click() {
    UI_CTX.with(|slot| {
        let mut borrow = slot.borrow_mut();
        let Some(ctx) = borrow.as_mut() else {
            return;
        };
        if let Ok(mut guard) = ctx.state.lock() {
            if !guard.visible {
                guard.visible = true;
                guard.trigger_poke_reaction(Some("我回来啦～点我展开面板！"));
            } else if guard.click_through {
                guard.click_through = false;
            } else if !guard.dialog_open && guard.pet != "none" {
                guard.dialog_open = true;
                guard.view = HudView::Monitor;
            } else {
                guard.visible = false;
            }
        }
        ctx.hovered_zone = HitZone::None;
        ctx.dock_hovered_zone = HitZone::None;
    });
    sync_hud_window();
}

fn sync_timer_state(need_telemetry: bool, need_anim: bool) {
    let actions = UI_CTX.with(|slot| {
        let mut borrow = slot.borrow_mut();
        let ctx = borrow.as_mut()?;
        let tel_change = if ctx.telemetry_timer_running != need_telemetry {
            ctx.telemetry_timer_running = need_telemetry;
            Some(need_telemetry)
        } else {
            None
        };
        let anim_change = if ctx.anim_timer_running != need_anim {
            ctx.anim_timer_running = need_anim;
            Some(need_anim)
        } else {
            None
        };
        Some((ctx.tray_hwnd, tel_change, anim_change))
    });
    if let Some((tray_hwnd, tel_change, anim_change)) = actions {
        unsafe {
            if let Some(start) = tel_change {
                if start {
                    SetTimer(tray_hwnd, TIMER_ID_TELEMETRY, 1000, null());
                } else {
                    KillTimer(tray_hwnd, TIMER_ID_TELEMETRY);
                }
            }
            if let Some(start) = anim_change {
                if start {
                    SetTimer(tray_hwnd, TIMER_ID_ANIM, ANIM_INTERVAL_MS, null());
                } else {
                    KillTimer(tray_hwnd, TIMER_ID_ANIM);
                }
            }
        }
    }
}

fn next_idle_rng(seed: &mut u64) -> u64 {
    *seed = seed
        .wrapping_mul(6364136223846793005)
        .wrapping_add(1442695040888963407);
    *seed >> 32
}

#[inline]
fn sprite_ticks_per_frame(activity: PetActivity) -> u64 {
    match activity {
        // Serene, unhurried idle breathing & blinking (~248ms / frame ≈ 4 FPS)
        PetActivity::Idle => 4,
        // Crisp walking / running stride (~124ms / frame ≈ 8 FPS)
        PetActivity::WalkLeft | PetActivity::WalkRight | PetActivity::Running => 2,
        // Graceful expressive actions (~186ms / frame ≈ 5.4 FPS)
        _ => 3,
    }
}

fn pick_next_idle_choreography(
    pack: Option<&crate::pet::PetPack>,
    prev_idle: PetActivity,
    last_non_idle: PetActivity,
    allow_stroll: bool,
    rng: &mut u64,
) -> (PetActivity, u32) {
    // Calm-first breathing rhythm ("动静结合"):
    // Always settle back into calm Idle (6.2s–11.5s) after every expressive action so
    // the mascot never spams motions back-to-back.
    if prev_idle != PetActivity::Idle {
        let rest = 100 + ((next_idle_rng(rng) as u32) % 86);
        return (PetActivity::Idle, rest);
    }

    let pool: &[PetActivity] = if allow_stroll {
        &[
            PetActivity::Wave,
            PetActivity::Dance,
            PetActivity::Flap,
            PetActivity::Look,
            PetActivity::Bow,
            PetActivity::Thinking,
            PetActivity::Shiver,
            PetActivity::WalkRight,
            PetActivity::WalkLeft,
            PetActivity::Sleep,
        ]
    } else {
        &[
            PetActivity::Wave,
            PetActivity::Dance,
            PetActivity::Flap,
            PetActivity::Look,
            PetActivity::Bow,
            PetActivity::Thinking,
            PetActivity::Shiver,
            PetActivity::Sleep,
        ]
    };

    let mut chosen = PetActivity::Wave;
    for _ in 0..6 {
        let idx = (next_idle_rng(rng) as usize) % pool.len();
        if pool[idx] != last_non_idle {
            chosen = pool[idx];
            break;
        }
    }

    // Match exact 1-cycle frame duration for sprite sheets (0 -> N-1 ONCE, never 3–5× loops!)
    let dur = match pack {
        Some(p) if !p.is_puppet() => {
            let frames = p.frame_count_for(chosen).max(1);
            let step = sprite_ticks_per_frame(chosen) as u32;
            match chosen {
                // Sit down once (0..N-1) then rest quietly on the cozy sleep pose (~3s)
                PetActivity::Sleep => frames * step + 48,
                // Two smooth walking strides (~2.0s–2.8s), then calmly stop
                PetActivity::WalkLeft | PetActivity::WalkRight => (frames * step * 2).clamp(28, 46),
                // Expressive one-shot actions: play cleanly ONCE from frame 0 to frame N-1
                _ => frames * step + 2,
            }
        }
        _ => match chosen {
            // Single natural expressive phrase for layered 2D puppets (DaFeiYu / ClaudeChan)
            PetActivity::Wave | PetActivity::Bow => 28,
            PetActivity::Flap | PetActivity::Shiver => 24,
            PetActivity::Look => 36,
            PetActivity::Thinking => 40,
            PetActivity::Dance => 50,
            PetActivity::WalkLeft | PetActivity::WalkRight => {
                40 + ((next_idle_rng(rng) as u32) % 18)
            }
            PetActivity::Sleep => 78 + ((next_idle_rng(rng) as u32) % 22),
            _ => 110,
        },
    };

    (chosen, dur)
}

fn compute_pet_activity(
    snap: &HudSnapshot,
    pet_dragging: bool,
    pet_hovered: bool,
    pet_hover_ticks: u32,
    idle_activity: PetActivity,
) -> PetActivity {
    if pet_dragging {
        return PetActivity::Dragging;
    }
    if let Some(hero) = select_hero_card(snap) {
        if hero.status != AgentStatus::Idle {
            return PetActivity::from_status(hero.status);
        }
    }
    if snap.greet_active {
        return PetActivity::Greet;
    }
    if pet_hovered && pet_hover_ticks >= 9 {
        return PetActivity::Headpat;
    }
    idle_activity
}

fn default_pet_pos(corner: Corner, pet_w: i32, pet_h: i32, dpi: i32) -> (i32, i32) {
    let work = get_work_area();
    let mx = si(16, dpi);
    let my = si(8, dpi);
    match corner {
        Corner::BottomLeft => (work.left + mx, (work.bottom - pet_h - my).max(work.top)),
        Corner::BottomRight => (
            (work.right - pet_w - mx).max(work.left),
            (work.bottom - pet_h - my).max(work.top),
        ),
        Corner::TopLeft => (work.left + mx, work.top + si(16, dpi)),
        Corner::TopRight => ((work.right - pet_w - mx).max(work.left), work.top + si(16, dpi)),
    }
}

fn ensure_cached_pet_image(sprite: &SpriteFrame) -> Option<(u32, u32)> {
    let existing = UI_CTX.with(|slot| {
        let borrow = slot.borrow();
        let ctx = borrow.as_ref()?;
        let cached = ctx.cached_pet.as_ref()?;
        if cached.path == sprite.image_path {
            Some((cached.width, cached.height))
        } else {
            None
        }
    });
    if existing.is_some() {
        return existing;
    }

    let loaded = CachedPetImage::load(&sprite.image_path, sprite.is_gif)?;
    let dims = (loaded.width, loaded.height);
    let (old_img, old_pup) = UI_CTX.with(|slot| {
        let mut borrow = slot.borrow_mut();
        match borrow.as_mut() {
            Some(ctx) => (ctx.cached_pet.replace(loaded), ctx.cached_puppet.take()),
            None => (None, None),
        }
    });
    drop(old_img);
    drop(old_pup);
    Some(dims)
}

fn ensure_cached_puppet(dir: &Path, model: &PuppetModel) {
    let already = UI_CTX.with(|slot| {
        slot.borrow()
            .as_ref()
            .and_then(|ctx| ctx.cached_puppet.as_ref())
            .map(|p| p.dir == dir)
            .unwrap_or(false)
    });
    if already {
        return;
    }

    let loaded = CachedPuppet::load(dir, model);
    let (old_pup, old_img) = UI_CTX.with(|slot| {
        let mut borrow = slot.borrow_mut();
        match borrow.as_mut() {
            Some(ctx) => (ctx.cached_puppet.replace(loaded), ctx.cached_pet.take()),
            None => (None, None),
        }
    });
    drop(old_pup);
    drop(old_img);
}

fn clear_cached_pet_assets() {
    let (old_img, old_pup) = UI_CTX.with(|slot| {
        let mut borrow = slot.borrow_mut();
        match borrow.as_mut() {
            Some(ctx) => {
                ctx.last_pet_canvas = None;
                ctx.fade_from_canvas = None;
                ctx.fade_ticks_left = 0;
                ctx.last_rendered_activity = None;
                ctx.puppet_pose = PuppetPose::default();
                (ctx.cached_pet.take(), ctx.cached_puppet.take())
            }
            None => (None, None),
        }
    });
    drop(old_img);
    drop(old_pup);
}

fn render_pet_window(snap: &HudSnapshot, dpi: i32, pet_x: i32, pet_y: i32) {
    let info = UI_CTX.with(|slot| {
        let borrow = slot.borrow();
        let ctx = borrow.as_ref()?;
        Some((
            ctx.pet_hwnd,
            ctx.anim_tick,
            ctx.pet_hovered,
            ctx.pet_hover_ticks,
            ctx.pet_dragging,
            ctx.idle_activity,
        ))
    });
    let Some((pet_hwnd, tick, hovered, hover_ticks, dragging, idle_activity)) = info else {
        return;
    };

    let pet_w = si(PET_LOGICAL_SIZE, dpi);
    let pet_h = si(PET_LOGICAL_SIZE, dpi);
    let activity = compute_pet_activity(snap, dragging, hovered, hover_ticks, idle_activity);
    let pal = snap.effective_palette();
    let speaking = !snap.dialog_open && snap.speech_enabled && !snap.bubble_text.is_empty();

    let pack_opt = snap
        .available_pets
        .iter()
        .find(|p| p.id == snap.pet)
        .and_then(|p| p.pack.clone());
    let is_puppet = pack_opt.as_ref().map(|p| p.is_puppet()).unwrap_or(false);

    // Read live cursor delta relative to mascot's eyes before updating facing & gaze
    let (has_cursor, cursor_dx, cursor_dist, gaze) = unsafe {
        let mut cur = POINT::default();
        if GetCursorPos(&mut cur) != 0 {
            let eye_x = (pet_x as f32) + (pet_w as f32) * 0.5;
            let eye_y = (pet_y as f32) + (pet_h as f32) * 0.42;
            let dx = cur.x as f32 - eye_x;
            let dy = cur.y as f32 - eye_y;
            let span = (pet_w as f32) * 1.65;
            (
                true,
                dx,
                dx.hypot(dy),
                ((dx / span).clamp(-1.0, 1.0), (dy / span).clamp(-1.0, 1.0)),
            )
        } else {
            (false, 0.0, 0.0, (0.0, 0.0))
        }
    };

    // Track per-action start tick, smooth cursor-following turn (face_vis) & 240ms crossfade
    let (action_elapsed, face_vis) = UI_CTX.with(|slot| {
        let mut borrow = slot.borrow_mut();
        let Some(ctx) = borrow.as_mut() else {
            return (0u64, 1.0f32);
        };
        if ctx.last_rendered_pet != snap.pet {
            ctx.last_rendered_pet = snap.pet.clone();
            ctx.last_rendered_activity = Some(activity);
            ctx.activity_start_tick = tick;
            ctx.last_pet_canvas = None;
            ctx.fade_from_canvas = None;
            ctx.fade_ticks_left = 0;
            ctx.puppet_pose = PuppetPose::default();
            ctx.pet_turn_hold_ticks = 0;
            ctx.idle_activity = PetActivity::Idle;
            ctx.idle_phase_ticks_left = 90;
            return (0u64, ctx.pet_face_vis);
        }
        if ctx.last_rendered_activity != Some(activity) {
            let prev_act = ctx.last_rendered_activity;
            ctx.last_rendered_activity = Some(activity);
            ctx.activity_start_tick = tick;
            let need_crossfade = if !is_puppet {
                true
            } else {
                let prev_sit = matches!(prev_act, Some(PetActivity::Sleep | PetActivity::Waiting));
                let curr_sit = matches!(activity, PetActivity::Sleep | PetActivity::Waiting);
                prev_sit != curr_sit
            };
            if need_crossfade {
                if let Some(prev_canvas) = ctx.last_pet_canvas.clone() {
                    ctx.fade_from_canvas = Some(prev_canvas);
                    ctx.fade_ticks_left = PET_CROSSFADE_TICKS;
                }
            }
        }

        // Update puppet facing direction: follow stroll direction, or smoothly turn around
        // when the mouse lingers behind the mascot (~0.3s debounce avoids accidental jitter)
        if activity == PetActivity::WalkLeft {
            ctx.pet_facing = -1.0;
            ctx.pet_turn_hold_ticks = 0;
        } else if activity == PetActivity::WalkRight {
            ctx.pet_facing = 1.0;
            ctx.pet_turn_hold_ticks = 0;
        } else if !matches!(
            activity,
            PetActivity::Sleep | PetActivity::Dragging | PetActivity::Error
        ) {
            let deadzone = sf(36.0, dpi);
            let max_range = sf(960.0, dpi);
            if has_cursor && cursor_dx * ctx.pet_facing < -deadzone && cursor_dist < max_range {
                ctx.pet_turn_hold_ticks = ctx.pet_turn_hold_ticks.saturating_add(1);
                if ctx.pet_turn_hold_ticks >= 5 {
                    ctx.pet_facing = -ctx.pet_facing;
                    ctx.pet_turn_hold_ticks = 0;
                }
            } else {
                ctx.pet_turn_hold_ticks = 0;
            }
        }
        let face_diff = ctx.pet_facing - ctx.pet_face_vis;
        if face_diff.abs() < 0.015 {
            ctx.pet_face_vis = ctx.pet_facing;
        } else {
            ctx.pet_face_vis += face_diff * 0.34;
        }

        (tick.saturating_sub(ctx.activity_start_tick), ctx.pet_face_vis)
    });

    let mut canvas = Canvas::new(pet_w, pet_h);
    let mut drew_any = false;

    if let Some(pack) = pack_opt {
        if hovered {
            canvas.fill_ellipse(
                (pet_w as f32) * 0.5,
                (pet_h as f32) - sf(8.0, dpi),
                sf(44.0, dpi),
                sf(9.0, dpi),
                Rgba::new(pal.primary.r, pal.primary.g, pal.primary.b, 64),
            );
        }

        if let Some(model) = pack.puppet.as_ref() {
            ensure_cached_puppet(&pack.dir, model);
            if let Some(surf) = GpSurface::attach(&mut canvas) {
                drew_any = UI_CTX.with(|slot| {
                    let mut borrow = slot.borrow_mut();
                    let Some(ctx) = borrow.as_mut() else {
                        return false;
                    };
                    let Some(cached) = ctx.cached_puppet.as_ref() else {
                        return false;
                    };
                    let mut pose = ctx.puppet_pose;
                    let ok = surf.draw_coopanion_puppet(
                        model,
                        cached,
                        pet_w as f32,
                        pet_h as f32,
                        activity,
                        tick,
                        action_elapsed,
                        speaking,
                        gaze,
                        face_vis,
                        &mut pose,
                    );
                    ctx.puppet_pose = pose;
                    ok
                });
            }
        } else {
            // Per-action frame index always starts at 0 and plays one-shot actions cleanly ONCE
            let step = sprite_ticks_per_frame(activity);
            let frame_tick = action_elapsed / step;
            let clamp_last = activity.is_one_shot();
            if let Some(initial_frame) =
                pack.resolve_frame_with_clamp(activity, frame_tick, None, clamp_last)
            {
                if let Some(dims) = ensure_cached_pet_image(&initial_frame) {
                    if let Some(resolved) = pack.resolve_frame_with_clamp(
                        activity,
                        frame_tick,
                        Some(dims),
                        clamp_last,
                    ) {
                        let static_bob = if resolved.frame_count <= 1 && !resolved.is_gif {
                            ((tick as f32) * 0.14).sin() * sf(2.0, dpi)
                        } else {
                            0.0
                        };
                        let pad = sf(6.0, dpi);
                        let dst = RectF::new(
                            pad,
                            pad + static_bob,
                            (pet_w as f32) - pad * 2.0,
                            (pet_h as f32) - pad * 2.0,
                        );
                        if let Some(surf) = GpSurface::attach(&mut canvas) {
                            drew_any = UI_CTX.with(|slot| {
                                let borrow = slot.borrow();
                                let Some(ctx) = borrow.as_ref() else {
                                    return false;
                                };
                                let Some(cached) = ctx.cached_pet.as_ref() else {
                                    return false;
                                };
                                surf.draw_cached_sprite(
                                    cached,
                                    resolved.src_rect,
                                    dst,
                                    frame_tick,
                                    resolved.pixel_art,
                                )
                            });
                        }
                    }
                }
            }
        }
    } else {
        clear_cached_pet_assets();
    }

    if !drew_any {
        unsafe {
            ShowWindow(pet_hwnd, SW_HIDE);
        }
        return;
    }

    // Minimalist floating emotion accents (sleep "Z", thinking dots, dance music note, headpat heart)
    if activity == PetActivity::Sleep {
        let rise = ((tick % 44) as f32) / 44.0;
        let zx = (pet_w as f32) * 0.76 + rise * sf(9.0, dpi);
        let zy = (pet_h as f32) * 0.24 - rise * sf(16.0, dpi);
        let za = ((1.0 - rise) * 225.0) as u8;
        let zc = Rgba::new(pal.primary.r, pal.primary.g, pal.primary.b, za);
        let zs = sf(4.5, dpi);
        canvas.draw_line_aa(zx - zs, zy - zs, zx + zs, zy - zs, sf(1.7, dpi), zc);
        canvas.draw_line_aa(zx + zs, zy - zs, zx - zs, zy + zs, sf(1.7, dpi), zc);
        canvas.draw_line_aa(zx - zs, zy + zs, zx + zs, zy + zs, sf(1.7, dpi), zc);
    } else if activity == PetActivity::Thinking {
        let phase = (tick as f32) * 0.20;
        for i in 0..3 {
            let db = (phase + (i as f32) * 0.9).sin() * sf(2.4, dpi);
            canvas.fill_circle(
                (pet_w as f32) * 0.72 + (i as f32) * sf(6.0, dpi),
                (pet_h as f32) * 0.18 + db,
                sf(2.3, dpi),
                pal.primary,
            );
        }
    } else if activity == PetActivity::Dance {
        let rise = ((tick % 36) as f32) / 36.0;
        let nx = (pet_w as f32) * 0.76 + (rise * 5.0).sin() * sf(5.0, dpi);
        let ny = (pet_h as f32) * 0.24 - rise * sf(18.0, dpi);
        let na = ((1.0 - rise) * 235.0) as u8;
        let nc = Rgba::new(pal.primary.r, pal.primary.g, pal.primary.b, na);
        canvas.fill_circle(nx, ny, sf(3.0, dpi), nc);
        canvas.draw_line_aa(
            nx + sf(2.4, dpi),
            ny,
            nx + sf(2.4, dpi),
            ny - sf(10.5, dpi),
            sf(1.6, dpi),
            nc,
        );
        canvas.draw_line_aa(
            nx + sf(2.4, dpi),
            ny - sf(10.5, dpi),
            nx + sf(7.8, dpi),
            ny - sf(8.0, dpi),
            sf(1.7, dpi),
            nc,
        );
    } else if matches!(activity, PetActivity::Headpat | PetActivity::Done) {
        let rise = ((tick % 32) as f32) / 32.0;
        let hx = (pet_w as f32) * 0.75 + (rise * 4.5).sin() * sf(4.5, dpi);
        let hy = (pet_h as f32) * 0.22 - rise * sf(16.0, dpi);
        let ha = ((1.0 - rise) * 235.0) as u8;
        let hc = Rgba::new(251, 113, 133, ha);
        let r = sf(3.2, dpi);
        canvas.fill_circle(hx - r * 0.72, hy, r, hc);
        canvas.fill_circle(hx + r * 0.72, hy, r, hc);
        canvas.fill_triangle(
            (hx - r * 1.55, hy + r * 0.3),
            (hx + r * 1.55, hy + r * 0.3),
            (hx, hy + r * 2.2),
            hc,
        );
    }

    // Store un-blended current frame for next transition snapshot, then apply smoothstep crossfade
    UI_CTX.with(|slot| {
        if let Some(ctx) = slot.borrow_mut().as_mut() {
            ctx.pet_size = (pet_w, pet_h);
            ctx.last_pet_canvas = Some(canvas.clone());
            if ctx.fade_ticks_left > 0 {
                if let Some(prev) = ctx.fade_from_canvas.as_ref() {
                    let u = (1.0
                        - (f32::from(ctx.fade_ticks_left) / f32::from(PET_CROSSFADE_TICKS + 1)))
                    .clamp(0.0, 1.0);
                    let smooth = u * u * (3.0 - 2.0 * u);
                    canvas.blend_from(prev, smooth);
                }
                ctx.fade_ticks_left -= 1;
                if ctx.fade_ticks_left == 0 {
                    ctx.fade_from_canvas = None;
                }
            }
        }
    });

    present_layered_canvas(pet_hwnd, &canvas, pet_x, pet_y);
}

fn compute_bubble_pos(
    pet_x: i32,
    pet_y: i32,
    pet_w: i32,
    pet_h: i32,
    bub_w: i32,
    bub_h: i32,
    dpi: i32,
) -> (i32, i32, bool, f32) {
    let work = get_work_area();
    let gap = si(4, dpi);
    let pet_cx = pet_x + pet_w / 2;
    let margin = si(8, dpi);
    let max_x = (work.right - bub_w - margin).max(work.left + margin);
    let bx = (pet_cx - bub_w / 2).clamp(work.left + margin, max_x);

    let above_y = pet_y - bub_h - gap;
    let (by, points_down) = if above_y >= work.top + margin {
        (above_y, true)
    } else {
        ((pet_y + pet_h + gap).min((work.bottom - bub_h - margin).max(work.top)), false)
    };

    let tail_x = ((pet_cx - bx) as f32).clamp(sf(28.0, dpi), (bub_w as f32) - sf(28.0, dpi));
    (bx, by, points_down, tail_x)
}

fn render_bubble_canvas(
    snap: &HudSnapshot,
    dpi: i32,
    points_down: bool,
    tail_x_hint: Option<f32>,
) -> Option<Canvas> {
    if snap.bubble_text.is_empty() {
        return None;
    }
    let fonts = GpFontSet::new(dpi)?;
    let pal = snap.effective_palette();

    let shadow_pad = sf(10.0, dpi);
    let tail_h = sf(8.0, dpi);
    let box_w = sf(268.0, dpi);
    let pad_x = sf(14.0, dpi);
    let text_w = box_w - pad_x * 2.0;

    let text_h = {
        let mut scratch = Canvas::new(1, 1);
        let surf = GpSurface::attach(&mut scratch)?;
        surf.measure_wrapped(fonts.body_md, fonts.fmt_wrap, &snap.bubble_text, text_w)
            .clamp(sf(20.0, dpi), sf(66.0, dpi))
    };

    let header_h = sf(20.0, dpi);
    let box_h = sf(11.0, dpi) + header_h + sf(4.0, dpi) + text_h + sf(11.0, dpi);
    let win_w = (box_w + shadow_pad * 2.0).ceil() as i32;
    let win_h = (box_h + tail_h + shadow_pad * 2.0).ceil() as i32;

    let mut canvas = Canvas::new(win_w, win_h);
    let alpha_scale = (f32::from(snap.opacity) / 255.0).clamp(0.28, 1.0);
    let box_y = if points_down {
        shadow_pad
    } else {
        shadow_pad + tail_h
    };
    let box_rc = RectF::new(shadow_pad, box_y, box_w, box_h);
    let r = sf(12.0, dpi);

    canvas.draw_drop_shadow(
        box_rc,
        r,
        sf(9.0, dpi),
        sf(2.5, dpi),
        (110.0 * alpha_scale) as u8,
    );
    let fill = pal.shell_bg.with_alpha_scale(alpha_scale);
    let border_col = Rgba::new(
        pal.primary.r,
        pal.primary.g,
        pal.primary.b,
        (115.0 * alpha_scale.max(0.45)) as u8,
    );
    canvas.fill_round_rect(box_rc, r, fill);
    canvas.stroke_round_rect(box_rc, r, sf(1.0, dpi), border_col);
    canvas.draw_specular_rim(
        box_rc.x + r,
        box_rc.y + sf(1.0, dpi),
        box_rc.w - r * 2.0,
        sf(1.0, dpi),
        Rgba::new(pal.primary.r, pal.primary.g, pal.primary.b, (110.0 * alpha_scale.max(0.45)) as u8),
    );

    // Speech pointer triangle aimed at the mascot's head
    let tx = tail_x_hint
        .unwrap_or((win_w as f32) * 0.5)
        .clamp(box_rc.x + sf(22.0, dpi), box_rc.x + box_rc.w - sf(22.0, dpi));
    let half_base = sf(7.0, dpi);
    if points_down {
        let base_y = box_rc.y + box_rc.h - sf(1.0, dpi);
        let tip_y = base_y + tail_h;
        canvas.fill_triangle((tx - half_base, base_y), (tx + half_base, base_y), (tx, tip_y), fill);
        canvas.draw_line_aa(tx - half_base, base_y, tx, tip_y, sf(1.0, dpi), border_col);
        canvas.draw_line_aa(tx + half_base, base_y, tx, tip_y, sf(1.0, dpi), border_col);
    } else {
        let base_y = box_rc.y + sf(1.0, dpi);
        let tip_y = base_y - tail_h;
        canvas.fill_triangle((tx - half_base, base_y), (tx + half_base, base_y), (tx, tip_y), fill);
        canvas.draw_line_aa(tx - half_base, base_y, tx, tip_y, sf(1.0, dpi), border_col);
        canvas.draw_line_aa(tx + half_base, base_y, tx, tip_y, sf(1.0, dpi), border_col);
    }

    let dot_col = match snap.bubble_status {
        AgentStatus::Running | AgentStatus::Done => pal.success,
        AgentStatus::Error => pal.error,
        AgentStatus::Thinking | AgentStatus::Waiting => pal.primary,
        AgentStatus::Idle => pal.primary,
    };
    canvas.fill_circle(
        box_rc.x + pad_x + sf(4.0, dpi),
        box_rc.y + sf(20.5, dpi),
        sf(3.4, dpi),
        dot_col,
    );

    {
        let surf = GpSurface::attach(&mut canvas)?;
        let speaker = if snap.bubble_speaker.is_empty() {
            snap.pet_display_name.as_str()
        } else {
            snap.bubble_speaker.as_str()
        };
        surf.draw_text(
            fonts.label_sm,
            fonts.fmt_single_left,
            pal.primary,
            speaker,
            RectF::new(
                box_rc.x + pad_x + sf(12.0, dpi),
                box_rc.y + sf(10.0, dpi),
                text_w - sf(12.0, dpi),
                header_h,
            ),
        );
        surf.draw_text(
            fonts.body_md,
            fonts.fmt_wrap,
            pal.on_surface,
            &snap.bubble_text,
            RectF::new(
                box_rc.x + pad_x,
                box_rc.y + sf(11.0, dpi) + header_h + sf(3.0, dpi),
                text_w,
                text_h,
            ),
        );
    }

    Some(canvas)
}

fn sync_bubble_window(snap: &HudSnapshot, dpi: i32, pet_x: i32, pet_y: i32, pet_w: i32, pet_h: i32) {
    let bubble_hwnd = UI_CTX.with(|slot| slot.borrow().as_ref().map(|c| c.bubble_hwnd));
    let Some(bubble_hwnd) = bubble_hwnd else {
        return;
    };

    let show_bubble = snap.visible
        && snap.pet != "none"
        && !snap.dialog_open
        && snap.speech_enabled
        && !snap.bubble_text.is_empty();

    if !show_bubble {
        unsafe {
            ShowWindow(bubble_hwnd, SW_HIDE);
        }
        return;
    }

    // First pass measures exact size; second pass aligns tail right over mascot center
    let Some(draft) = render_bubble_canvas(snap, dpi, true, None) else {
        return;
    };
    let (bx, by, points_down, tail_x) =
        compute_bubble_pos(pet_x, pet_y, pet_w, pet_h, draft.width, draft.height, dpi);
    let Some(final_canvas) = render_bubble_canvas(snap, dpi, points_down, Some(tail_x)) else {
        return;
    };

    UI_CTX.with(|slot| {
        if let Some(ctx) = slot.borrow_mut().as_mut() {
            ctx.bubble_size = (final_canvas.width, final_canvas.height);
        }
    });

    present_layered_canvas(bubble_hwnd, &final_canvas, bx, by);
}

fn compute_dialog_pos(
    snap: &HudSnapshot,
    hud_pos: Option<(i32, i32)>,
    pet_rect: Option<(i32, i32, i32, i32)>,
    win_w: i32,
    win_h: i32,
    dpi: i32,
) -> (i32, i32) {
    // Win11 DWM handles hardware rounded corners and native drop shadow with zero outer padding
    let work = get_work_area();
    let margin = si(14, dpi);

    if let Some((dx, dy)) = hud_pos {
        let vrect = get_virtual_screen_rect();
        let max_x = (vrect.right - win_w).max(vrect.left);
        let max_y = (vrect.bottom - win_h).max(vrect.top);
        return (dx.clamp(vrect.left, max_x), dy.clamp(vrect.top, max_y));
    }

    if let Some((px, py, pw, ph)) = pet_rect {
        let gap = si(10, dpi);
        let work_mid_x = (work.left + work.right) / 2;
        let pet_cx = px + pw / 2;
        let prefer_right = pet_cx < work_mid_x;

        let right_x = px + pw + gap;
        let left_x = px - gap - win_w;
        let x = if prefer_right && right_x + win_w <= work.right - margin {
            right_x
        } else if !prefer_right && left_x >= work.left + margin {
            left_x
        } else if right_x + win_w <= work.right - margin {
            right_x
        } else {
            (pet_cx - win_w / 2).clamp(work.left + margin, (work.right - win_w - margin).max(work.left))
        };

        // Bottom-align cleanly with mascot's feet (clamped inside work area)
        let desired_y = py + ph - win_h;
        let min_y = work.top + margin;
        let max_y = (work.bottom - win_h - margin).max(min_y);
        let y = desired_y.clamp(min_y, max_y);
        return (x, y);
    }

    match snap.corner {
        Corner::TopRight => ((work.right - win_w - margin).max(work.left), work.top + margin),
        Corner::BottomRight => (
            (work.right - win_w - margin).max(work.left),
            (work.bottom - win_h - margin).max(work.top),
        ),
        Corner::TopLeft => (work.left + margin, work.top + margin),
        Corner::BottomLeft => (work.left + margin, (work.bottom - win_h - margin).max(work.top)),
    }
}

fn on_anim_timer_tick() {
    let info = UI_CTX.with(|slot| {
        let mut borrow = slot.borrow_mut();
        let ctx = borrow.as_mut()?;
        ctx.anim_tick = ctx.anim_tick.wrapping_add(1);
        let tick = ctx.anim_tick;
        if ctx.pet_hovered && !ctx.pet_dragging {
            ctx.pet_hover_ticks = ctx.pet_hover_ticks.saturating_add(1);
        } else {
            ctx.pet_hover_ticks = 0;
        }
        let chatter_changed = if tick % 16 == 0 {
            ctx.state
                .lock()
                .ok()
                .map(|mut g| g.tick_autonomous_chatter(now_epoch_ms()))
                .unwrap_or(false)
        } else {
            false
        };
        let snap = ctx.state.lock().ok()?.snapshot();

        // Advance autonomous idle choreography & smooth bottom-edge desktop strolling
        let can_stroll = !snap.dialog_open
            && !ctx.pet_dragging
            && !ctx.pet_hovered
            && snap.cards.is_empty()
            && !snap.greet_active;
        let active_pack = snap
            .available_pets
            .iter()
            .find(|p| p.id == snap.pet)
            .and_then(|p| p.pack.as_ref());
        if ctx.idle_phase_ticks_left == 0 {
            let (next_act, dur) = pick_next_idle_choreography(
                active_pack,
                ctx.idle_activity,
                ctx.last_non_idle_activity,
                can_stroll,
                &mut ctx.idle_rng,
            );
            ctx.idle_activity = next_act;
            if next_act != PetActivity::Idle {
                ctx.last_non_idle_activity = next_act;
            }
            ctx.idle_phase_ticks_left = dur;
        } else {
            ctx.idle_phase_ticks_left -= 1;
            if !can_stroll
                && matches!(ctx.idle_activity, PetActivity::WalkLeft | PetActivity::WalkRight)
            {
                ctx.idle_activity = PetActivity::Idle;
                ctx.idle_phase_ticks_left = 100;
            }
        }

        let (pw, ph) = ctx.pet_size;
        let mut moved = false;
        let (mut pet_x, pet_y) = ctx
            .pet_pos
            .unwrap_or_else(|| default_pet_pos(snap.corner, pw, ph, ctx.dpi));

        if can_stroll && matches!(ctx.idle_activity, PetActivity::WalkLeft | PetActivity::WalkRight)
        {
            let work = get_work_area();
            let margin = si(20, ctx.dpi);
            let min_x = work.left + margin;
            let max_x = (work.right - pw - margin).max(min_x);
            let step = si(2, ctx.dpi).max(1);
            if ctx.idle_activity == PetActivity::WalkRight {
                if pet_x + step >= max_x {
                    pet_x = max_x;
                    ctx.idle_activity = PetActivity::WalkLeft;
                } else {
                    pet_x += step;
                }
            } else if pet_x - step <= min_x {
                pet_x = min_x;
                ctx.idle_activity = PetActivity::WalkRight;
            } else {
                pet_x -= step;
            }
            ctx.pet_pos = Some((pet_x, pet_y));
            moved = true;
        }

        Some((
            snap,
            ctx.dpi,
            pet_x,
            pet_y,
            pw,
            ph,
            chatter_changed,
            moved,
            ctx.bubble_hwnd,
            ctx.bubble_size,
        ))
    });

    let Some((snap, dpi, pet_x, pet_y, pw, ph, chatter_changed, moved, bubble_hwnd, (bw, bh))) =
        info
    else {
        return;
    };

    if !snap.visible || snap.pet == "none" {
        sync_timer_state(false, false);
        return;
    }

    render_pet_window(&snap, dpi, pet_x, pet_y);
    if chatter_changed {
        sync_bubble_window(&snap, dpi, pet_x, pet_y, pw, ph);
    } else if moved && !snap.dialog_open && snap.speech_enabled && !snap.bubble_text.is_empty() {
        let (bx, by, _, _) = compute_bubble_pos(pet_x, pet_y, pw, ph, bw, bh, dpi);
        unsafe {
            SetWindowPos(
                bubble_hwnd,
                HWND_TOPMOST,
                bx,
                by,
                0,
                0,
                SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
    }
}

fn init_dwm_glass_window(hwnd: HWND) {
    unsafe {
        let margins = MARGINS {
            cx_left_width: -1,
            cx_right_width: -1,
            cy_top_height: -1,
            cy_bottom_height: -1,
        };
        let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);
        let dark: u32 = 1;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            (&dark as *const u32).cast::<c_void>(),
            size_of::<u32>() as u32,
        );
        let corner: u32 = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            (&corner as *const u32).cast::<c_void>(),
            size_of::<u32>() as u32,
        );
    }
}

fn apply_glass_backdrop(hwnd: HWND, pal: &ThemePalette, opacity: u8, has_error: bool) {
    // Map opacity slider (30%..100%) to a smooth, airy frosted-glass Acrylic tint alpha (18..208)
    let norm = ((f32::from(opacity) - f32::from(MIN_OPACITY)) / f32::from(255 - MIN_OPACITY))
        .clamp(0.0, 1.0);
    let tint_alpha = (18.0 + norm.powf(1.35) * 190.0).round() as u8;
    let tint = pal.shell_bg;
    let gradient_color: u32 = (u32::from(tint_alpha) << 24)
        | (u32::from(tint.b) << 16)
        | (u32::from(tint.g) << 8)
        | u32::from(tint.r);

    // Subtle luminous glass rim border tinted to theme (or coral-red when any task failed)
    let (br, bg, bb) = if has_error {
        (pal.error.r, pal.error.g, pal.error.b)
    } else {
        (
            ((u16::from(pal.primary.r) * 2 + 120) / 3).min(255) as u8,
            ((u16::from(pal.primary.g) * 2 + 120) / 3).min(255) as u8,
            ((u16::from(pal.primary.b) * 2 + 120) / 3).min(255) as u8,
        )
    };
    let border_colorref: u32 = (u32::from(bb) << 16) | (u32::from(bg) << 8) | u32::from(br);
    let sig = (gradient_color, border_colorref, opacity);

    let unchanged = UI_CTX.with(|slot| {
        slot.borrow()
            .as_ref()
            .and_then(|c| c.last_glass_sig)
            == Some(sig)
    });
    if unchanged {
        return;
    }

    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_BORDER_COLOR,
            (&border_colorref as *const u32).cast::<c_void>(),
            size_of::<u32>() as u32,
        );

        let user32 = GetModuleHandleW(to_wide("user32.dll").as_ptr());
        if !user32.is_null() {
            let proc = GetProcAddress(user32, b"SetWindowCompositionAttribute\0".as_ptr());
            if !proc.is_null() {
                let set_wca: unsafe extern "system" fn(
                    HWND,
                    *mut WindowCompositionAttributeData,
                ) -> BOOL = std::mem::transmute(proc);
                let mut policy = AccentPolicy {
                    accent_state: ACCENT_ENABLE_ACRYLICBLURBEHIND,
                    accent_flags: 2,
                    gradient_color,
                    animation_id: 0,
                };
                let mut data = WindowCompositionAttributeData {
                    attribute: WCA_ACCENT_POLICY,
                    data: (&mut policy as *mut AccentPolicy).cast::<c_void>(),
                    size_of_data: size_of::<AccentPolicy>(),
                };
                let _ = set_wca(hwnd, &mut data);
            }
        }
    }

    if unsafe { SetLayeredWindowAttributes(hwnd, 0, opacity, LWA_ALPHA) } == 0 {
        return;
    }
    UI_CTX.with(|slot| {
        if let Some(ctx) = slot.borrow_mut().as_mut() {
            ctx.last_glass_sig = Some(sig);
        }
    });
}

fn paint_glass_canvas(hwnd: HWND) {
    let canvas_opt = UI_CTX.with(|slot| slot.borrow().as_ref().and_then(|c| c.hud_canvas.clone()));
    unsafe {
        let mut ps: PAINTSTRUCT = zeroed();
        let hdc = BeginPaint(hwnd, &mut ps);
        if !hdc.is_null() {
            if let Some(canvas) = canvas_opt {
                let mem_dc = CreateCompatibleDC(hdc);
                if !mem_dc.is_null() {
                    let bmi = BITMAPINFO {
                        bmi_header: BITMAPINFOHEADER {
                            bi_size: size_of::<BITMAPINFOHEADER>() as u32,
                            bi_width: canvas.width,
                            bi_height: -canvas.height,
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
                    let dib = CreateDIBSection(mem_dc, &bmi, 0, &mut bits, null_mut(), 0);
                    if !dib.is_null() && !bits.is_null() {
                        std::ptr::copy_nonoverlapping(
                            canvas.pixels.as_ptr(),
                            bits as *mut u32,
                            canvas.pixels.len(),
                        );
                        let old_bmp = SelectObject(mem_dc, dib);
                        BitBlt(hdc, 0, 0, canvas.width, canvas.height, mem_dc, 0, 0, SRCCOPY);
                        SelectObject(mem_dc, old_bmp);
                        DeleteObject(dib);
                    }
                    DeleteDC(mem_dc);
                }
            }
            EndPaint(hwnd, &ps);
        }
    }
}

fn render_active_pet_avatar(snap: &HudSnapshot, size_px: i32) -> Option<Canvas> {
    if size_px < 8 || snap.pet == "none" {
        return None;
    }
    let pack = snap
        .available_pets
        .iter()
        .find(|p| p.id == snap.pet)
        .and_then(|p| p.pack.as_ref())?;
    let model = pack.puppet.as_ref()?;
    ensure_cached_puppet(&pack.dir, model);

    let mut avatar = Canvas::new(size_px, size_px);
    let ok = if let Some(surf) = GpSurface::attach(&mut avatar) {
        UI_CTX.with(|slot| {
            let borrow = slot.borrow();
            let ctx = borrow.as_ref()?;
            let cached = ctx.cached_puppet.as_ref()?;
            Some(surf.draw_puppet_avatar(model, cached, size_px as f32))
        })
        .unwrap_or(false)
    } else {
        false
    };
    if ok {
        Some(avatar)
    } else {
        None
    }
}

fn sync_hud_window() {
    let prepared = UI_CTX.with(|slot| {
        let mut borrow = slot.borrow_mut();
        let ctx = borrow.as_mut()?;
        let snap = {
            let mut guard = ctx.state.lock().ok()?;
            if guard.visible
                && (guard.dialog_open || guard.pet == "none")
                && !guard.collapsed
                && guard.view == HudView::Monitor
                && (guard.observed.is_none() || guard.selected_agent.as_deref().is_some_and(|s| s != crate::run_feed::SOURCE))
            {
                guard.refresh_service_metrics(1400);
            }
            guard.snapshot()
        };

        if snap.corner != ctx.last_corner {
            ctx.last_corner = snap.corner;
            ctx.pet_pos = None;
            ctx.hud_pos = None;
            ctx.pet_facing = match snap.corner {
                Corner::TopRight | Corner::BottomRight => -1.0,
                Corner::TopLeft | Corner::BottomLeft => 1.0,
            };
            ctx.pet_turn_hold_ticks = 0;
        }

        let pet_hwnd = ctx.pet_hwnd;
        let bubble_hwnd = ctx.bubble_hwnd;
        let hud_hwnd = ctx.hud_hwnd;
        let dock_hwnd = ctx.dock_hwnd;
        let dpi = query_system_dpi(pet_hwnd);
        ctx.dpi = dpi;
        ctx.agent_tab_names = snap.cards.iter().take(4).map(|c| c.agent.clone()).collect();
        ctx.pet_option_ids = snap.available_pets.iter().map(|p| p.id.clone()).collect();
        Some((
            pet_hwnd,
            bubble_hwnd,
            hud_hwnd,
            dock_hwnd,
            snap,
            dpi,
            ctx.pet_pos,
            ctx.hud_pos,
            ctx.hovered_zone,
            ctx.dock_hovered_zone,
        ))
    });

    let Some((
        pet_hwnd,
        bubble_hwnd,
        hud_hwnd,
        dock_hwnd,
        snap,
        dpi,
        pet_pos,
        hud_pos,
        hovered_zone,
        dock_hovered_zone,
    )) = prepared
    else {
        return;
    };

    let has_pet = snap.pet != "none";
    let show_dialog = snap.visible && snap.dialog_open;
    let need_anim = snap.visible && has_pet;
    let need_telemetry = show_dialog
        && ((!snap.collapsed && snap.view == HudView::Monitor && (snap.observed.is_none() || snap.selected_agent.as_deref().is_some_and(|s| s != crate::run_feed::SOURCE)))
            || snap.saved_toast_active);
    sync_timer_state(need_telemetry, need_anim);

    let ct_changed = UI_CTX.with(|slot| {
        let mut borrow = slot.borrow_mut();
        let Some(ctx) = borrow.as_mut() else {
            return false;
        };
        if ctx.hud_click_through_applied != snap.click_through {
            ctx.hud_click_through_applied = snap.click_through;
            ctx.last_glass_sig = None;
            true
        } else {
            false
        }
    });

    unsafe {
        if ct_changed {
            let mut ex_style = GetWindowLongPtrW(hud_hwnd, GWL_EXSTYLE) as u32;
            ex_style |= WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW;
            if snap.click_through {
                ex_style |= WS_EX_LAYERED | WS_EX_TRANSPARENT;
            } else {
                ex_style &= !WS_EX_TRANSPARENT;
            }
            SetWindowLongPtrW(hud_hwnd, GWL_EXSTYLE, ex_style as isize);
            SetWindowPos(
                hud_hwnd,
                HWND_TOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            );
            init_dwm_glass_window(hud_hwnd);
        }

        if !snap.visible {
            ShowWindow(dock_hwnd, SW_HIDE);
            ShowWindow(hud_hwnd, SW_HIDE);
            ShowWindow(bubble_hwnd, SW_HIDE);
            ShowWindow(pet_hwnd, SW_HIDE);
            return;
        }
    }

    // 1. Standalone animated mascot + speech bubble
    let pet_rect = if has_pet {
        let pet_w = si(PET_LOGICAL_SIZE, dpi);
        let pet_h = si(PET_LOGICAL_SIZE, dpi);
        let (px, py) = pet_pos.unwrap_or_else(|| default_pet_pos(snap.corner, pet_w, pet_h, dpi));
        render_pet_window(&snap, dpi, px, py);
        sync_bubble_window(&snap, dpi, px, py, pet_w, pet_h);
        Some((px, py, pet_w, pet_h))
    } else {
        clear_cached_pet_assets();
        unsafe {
            ShowWindow(pet_hwnd, SW_HIDE);
            ShowWindow(bubble_hwnd, SW_HIDE);
        }
        None
    };

    // 2. Native Win11 Frosted Acrylic Glass HUD Panel (only when dialog_open or pet == "none")
    if !show_dialog {
        unsafe {
            ShowWindow(dock_hwnd, SW_HIDE);
            ShowWindow(hud_hwnd, SW_HIDE);
        }
        return;
    }

    let Some((canvas, hit_map)) = render_hud_canvas(&snap, dpi, hovered_zone) else {
        return;
    };

    let win_w = canvas.width;
    let win_h = canvas.height;
    let (x, y) = compute_dialog_pos(&snap, hud_pos, pet_rect, win_w, win_h, dpi);
    let pal = snap.effective_palette();
    let has_error = snap.cards.iter().any(|c| c.status == AgentStatus::Error);

    if snap.click_through {
        let (dock_canvas, dock_hit_map) = render_dock_canvas(&snap, dpi, dock_hovered_zone);
        let dock_off_x =
            (hit_map.panel.x + hit_map.panel.w - sf(10.0, dpi)).round() as i32 - dock_canvas.width;
        let dock_off_y = (hit_map.header.y
            + (hit_map.header.h - dock_canvas.height as f32) * 0.5)
            .round() as i32;

        UI_CTX.with(|slot| {
            if let Some(ctx) = slot.borrow_mut().as_mut() {
                ctx.hud_canvas = Some(canvas);
                ctx.hit_map = hit_map;
                ctx.hud_size = (win_w, win_h);
                ctx.dock_hit_map = dock_hit_map;
                ctx.dock_offset = (dock_off_x, dock_off_y);
            }
        });

        apply_glass_backdrop(hud_hwnd, &pal, snap.opacity, has_error);
        unsafe {
            SetWindowPos(
                hud_hwnd,
                HWND_TOPMOST,
                x,
                y,
                win_w,
                win_h,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
            InvalidateRect(hud_hwnd, null(), 0);
            UpdateWindow(hud_hwnd);
        }
        present_layered_canvas(dock_hwnd, &dock_canvas, x + dock_off_x, y + dock_off_y);
    } else {
        UI_CTX.with(|slot| {
            if let Some(ctx) = slot.borrow_mut().as_mut() {
                ctx.hud_canvas = Some(canvas);
                ctx.hit_map = hit_map;
                ctx.hud_size = (win_w, win_h);
            }
        });
        apply_glass_backdrop(hud_hwnd, &pal, snap.opacity, has_error);
        unsafe {
            SetWindowPos(
                hud_hwnd,
                HWND_TOPMOST,
                x,
                y,
                win_w,
                win_h,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
            InvalidateRect(hud_hwnd, null(), 0);
            UpdateWindow(hud_hwnd);
            ShowWindow(dock_hwnd, SW_HIDE);
        }
    }
}

fn render_dock_only() {
    let info = UI_CTX.with(|slot| {
        let borrow = slot.borrow();
        let ctx = borrow.as_ref()?;
        let snap = ctx.state.lock().ok()?.snapshot();
        if !snap.visible || !snap.dialog_open || !snap.click_through {
            return None;
        }
        Some((ctx.dock_hwnd, snap, ctx.dpi, ctx.dock_hovered_zone))
    });
    let Some((dock_hwnd, snap, dpi, hovered)) = info else {
        return;
    };
    let mut rc = RECT::default();
    unsafe {
        if GetWindowRect(dock_hwnd, &mut rc) == 0 {
            return;
        }
    }
    let (dock_canvas, dock_hit_map) = render_dock_canvas(&snap, dpi, hovered);
    UI_CTX.with(|slot| {
        if let Some(ctx) = slot.borrow_mut().as_mut() {
            ctx.dock_hit_map = dock_hit_map;
        }
    });
    present_layered_canvas(dock_hwnd, &dock_canvas, rc.left, rc.top);
}

fn present_layered_canvas(hwnd: HWND, canvas: &Canvas, x: i32, y: i32) {
    unsafe {
        let screen_dc = GetDC(null_mut());
        if screen_dc.is_null() {
            return;
        }
        let mem_dc = CreateCompatibleDC(screen_dc);
        if mem_dc.is_null() {
            ReleaseDC(null_mut(), screen_dc);
            return;
        }

        let bmi = BITMAPINFO {
            bmi_header: BITMAPINFOHEADER {
                bi_size: size_of::<BITMAPINFOHEADER>() as u32,
                bi_width: canvas.width,
                bi_height: -canvas.height,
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
        let dib = CreateDIBSection(mem_dc, &bmi, 0, &mut bits, null_mut(), 0);
        if !dib.is_null() && !bits.is_null() {
            std::ptr::copy_nonoverlapping(
                canvas.pixels.as_ptr(),
                bits as *mut u32,
                canvas.pixels.len(),
            );
            let old_bmp = SelectObject(mem_dc, dib);
            let pt_dst = POINT { x, y };
            let size = SIZE {
                cx: canvas.width,
                cy: canvas.height,
            };
            let pt_src = POINT { x: 0, y: 0 };
            let blend = BLENDFUNCTION {
                blend_op: AC_SRC_OVER,
                blend_flags: 0,
                source_constant_alpha: 255,
                alpha_format: AC_SRC_ALPHA,
            };
            UpdateLayeredWindow(
                hwnd,
                screen_dc,
                &pt_dst,
                &size,
                mem_dc,
                &pt_src,
                0,
                &blend,
                ULW_ALPHA,
            );
            SetWindowPos(
                hwnd,
                HWND_TOPMOST,
                x,
                y,
                canvas.width,
                canvas.height,
                SWP_NOACTIVATE | SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE,
            );
            ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            SelectObject(mem_dc, old_bmp);
            DeleteObject(dib);
        }

        DeleteDC(mem_dc);
        ReleaseDC(null_mut(), screen_dc);
    }
}

fn select_hero_card(snap: &HudSnapshot) -> Option<&AgentCard> {
    if let Some(sel) = snap.selected_agent.as_deref() {
        if let Some(found) = snap.cards.iter().find(|c| c.agent == sel) {
            return Some(found);
        }
    }
    snap.cards.first()
}

fn render_dock_canvas(snap: &HudSnapshot, dpi: i32, hovered: HitZone) -> (Canvas, HitMap) {
    let pal = snap.effective_palette();
    let btn = sf(28.0, dpi);
    let gap = sf(6.0, dpi);
    let pad_x = sf(8.0, dpi);
    let grip_w = sf(12.0, dpi);
    let dock_w = (pad_x * 2.0 + grip_w + sf(6.0, dpi) + btn * 3.0 + gap * 2.0).ceil() as i32;
    let dock_h = si(38, dpi);
    let mut canvas = Canvas::new(dock_w, dock_h);

    let pill = RectF::new(0.5, 0.5, dock_w as f32 - 1.0, dock_h as f32 - 1.0);
    let r = sf(10.0, dpi);
    let alpha_scale = (f32::from(snap.opacity) / 255.0).clamp(0.32, 1.0);

    canvas.fill_round_rect(pill, r, pal.shell_bg.with_alpha_scale(alpha_scale));
    canvas.stroke_round_rect(
        pill,
        r,
        sf(1.0, dpi),
        Rgba::new(pal.primary.r, pal.primary.g, pal.primary.b, 140),
    );

    // 6-dot drag handle
    let grip_col = Rgba::new(pal.outline.r, pal.outline.g, pal.outline.b, 205);
    let dot_r = sf(1.2, dpi);
    let gx = pad_x + sf(2.0, dpi);
    let gy = (dock_h as f32) * 0.5 - sf(4.8, dpi);
    for row in 0..3 {
        for col in 0..2 {
            canvas.fill_circle(
                gx + (col as f32) * sf(4.0, dpi),
                gy + (row as f32) * sf(4.8, dpi),
                dot_r,
                grip_col,
            );
        }
    }

    let by = (dock_h as f32 - btn) * 0.5;
    let bx0 = pad_x + grip_w + sf(6.0, dpi);
    let b_settings = RectF::new(bx0, by, btn, btn);
    let b_pin = RectF::new(bx0 + (btn + gap), by, btn, btn);
    let b_hide = RectF::new(bx0 + (btn + gap) * 2.0, by, btn, btn);

    draw_micro_button(
        &mut canvas,
        b_settings,
        dpi,
        &pal,
        hovered == HitZone::BtnSettings,
        false,
        false,
        MicroIcon::Gear,
    );
    draw_micro_button(
        &mut canvas,
        b_pin,
        dpi,
        &pal,
        hovered == HitZone::BtnClickThrough,
        true,
        false,
        MicroIcon::Pin,
    );
    draw_micro_button(
        &mut canvas,
        b_hide,
        dpi,
        &pal,
        hovered == HitZone::BtnHide,
        false,
        true,
        MicroIcon::Close,
    );

    let mut map = HitMap {
        panel: pill,
        header: pill,
        slider_track: RectF::default(),
        controls: Vec::new(),
    };
    map.push(HitZone::BtnSettings, b_settings);
    map.push(HitZone::BtnClickThrough, b_pin);
    map.push(HitZone::BtnHide, b_hide);
    (canvas, map)
}

fn render_hud_canvas(snap: &HudSnapshot, dpi: i32, hovered: HitZone) -> Option<(Canvas, HitMap)> {
    match snap.view {
        HudView::Monitor => render_monitor_view(snap, dpi, hovered),
        HudView::Settings | HudView::Channels => render_settings_view(snap, dpi, hovered),
    }
}

fn format_elapsed_mmss(elapsed_ms: u64) -> String {
    let total_secs = elapsed_ms / 1000;
    let h = total_secs / 3600;
    let m = (total_secs % 3600) / 60;
    let s = total_secs % 60;
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m:02}:{s:02}")
    }
}

fn load_tone_color(pct: f32, warn_hi: f32, crit_hi: f32, pal: &ThemePalette) -> Rgba {
    if pct >= crit_hi {
        pal.error
    } else if pct >= warn_hi {
        pal.primary
    } else {
        pal.success
    }
}

fn render_monitor_view(snap: &HudSnapshot, dpi: i32, hovered: HitZone) -> Option<(Canvas, HitMap)> {
    let fonts = GpFontSet::new(dpi)?;
    let pal = snap.effective_palette();

    // Zero outer shadow padding: Win11 DWM DWMWCP_ROUND renders crisp hardware rounded corners & shadow
    let panel_w = sf(388.0, dpi);
    let header_h = sf(50.0, dpi);
    let pad = sf(14.0, dpi);
    let gap = sf(10.0, dpi);
    let inner_w = panel_w - pad * 2.0;

    let hero = select_hero_card(snap);
    let run = snap.observed.as_ref().filter(|_| {
        hero.is_some_and(|card| card.agent == crate::run_feed::SOURCE)
    });
    let stop = run.filter(|r| r.can_stop).map(|r| HitZone::BtnStopRun(r.id));
    let show_secondary = run.map_or(!snap.cards.is_empty(), |r| r.can_stop);
    let has_tabs = snap.cards.len() > 1;
    let failed_cards = snap
        .cards
        .iter()
        .filter(|c| c.status == AgentStatus::Error)
        .count();

    let header_title = if snap.collapsed && run.is_some() {
        hero.map(|c| c.title.clone()).unwrap_or_default()
    } else if snap.pet == "none" {
        "护肝酱".to_string()
    } else {
        snap.pet_display_name.clone()
    };

    // Measure actual GDI+ text widths & wrapped task heights so titles like "大肥鱼" never clip
    let (measured_title_w, step_text, next_text, step_h, next_h) = {
        let mut scratch = Canvas::new(1, 1);
        let surf = GpSurface::attach(&mut scratch)?;
        let title_w = surf.measure_single_width(fonts.headline_sm, fonts.fmt_single_left, &header_title);
        if let Some(card) = hero {
            let text_w = inner_w - sf(30.0, dpi);
            let s_txt = card.thought.clone();
            let n_txt = card.next_action.clone();
            let sh = if !s_txt.is_empty() {
                surf.measure_wrapped(fonts.body_md, fonts.fmt_wrap, &s_txt, text_w)
                    .clamp(sf(19.0, dpi), sf(52.0, dpi))
            } else {
                0.0
            };
            let nh = if !n_txt.is_empty() {
                surf.measure_wrapped(
                    fonts.body_sm,
                    fonts.fmt_wrap,
                    &format!("下一步 · {n_txt}"),
                    text_w,
                )
                .clamp(sf(18.0, dpi), sf(38.0, dpi))
            } else {
                0.0
            };
            (title_w, s_txt, n_txt, sh, nh)
        } else {
            (title_w, String::new(), String::new(), 0.0, 0.0)
        }
    };

    let cta_h = sf(38.0, dpi);
    // Give the activity priority over hardware charts. Keep the same tab and card layout.
    let hw_count = if run.is_some() { 0 } else { 3 };
    let hw_h = sf(74.0, dpi);
    let hw_space = if hw_count == 0 { 0.0 } else { hw_h + gap };
    let tab_bar_h = if has_tabs { sf(28.0, dpi) } else { 0.0 };
    let task_h = if hero.is_some() {
        sf(54.0, dpi)
            + if step_h > 0.0 { step_h + sf(6.0, dpi) } else { 0.0 }
            + if next_h > 0.0 { next_h + sf(5.0, dpi) } else { 0.0 }
            + sf(22.0, dpi)
    } else {
        sf(36.0, dpi)
    };

    let panel_h = if snap.collapsed {
        header_h
    } else {
        header_h
            + sf(12.0, dpi)
            + cta_h
            + gap
            + hw_space
            + if has_tabs { tab_bar_h + sf(8.0, dpi) } else { 0.0 }
            + task_h
            + pad
    };

    let win_w = panel_w.ceil() as i32;
    let win_h = panel_h.ceil() as i32;
    // Start fully transparent (A = 0): Windows 11 DWM Acrylic paints true live frosted blur underneath!
    let mut canvas = Canvas::new(win_w, win_h);
    let panel = RectF::new(0.0, 0.0, panel_w, panel_h);

    // DeskBox / Win11 Fluent luminous glass tokens (subtle translucent white frost over real Acrylic blur)
    let frost_tile = Rgba::new(255, 255, 255, 16);
    let frost_elev = Rgba::new(255, 255, 255, 22);
    let frost_hover = Rgba::new(255, 255, 255, 32);
    let frost_border = Rgba::new(255, 255, 255, 28);
    let frost_div = Rgba::new(255, 255, 255, 20);
    let frost_track = Rgba::new(255, 255, 255, 26);

    // Delicate top specular frost rim catching ambient light
    let rim_col = if failed_cards > 0 {
        Rgba::new(pal.error.r, pal.error.g, pal.error.b, 145)
    } else {
        Rgba::new(255, 255, 255, 58)
    };
    canvas.draw_specular_rim(
        sf(14.0, dpi),
        sf(0.8, dpi),
        panel.w - sf(28.0, dpi),
        sf(1.0, dpi),
        rim_col,
    );

    let mut hit_map = HitMap {
        panel,
        header: RectF::new(panel.x, panel.y, panel.w, header_h),
        slider_track: RectF::default(),
        controls: Vec::new(),
    };

    // 2. Crisp Fluent Header: Circular Mini DaFeiYu Avatar + Measured Name + Status Pill + Borderless Icons
    let overall_status = hero.map(|c| c.status).unwrap_or(AgentStatus::Idle);
    let (badge_bg, badge_border, badge_dot, badge_fg, badge_label) = if failed_cards > 0 {
        let lbl = if failed_cards > 1 {
            format!("失败 {failed_cards}")
        } else {
            "有失败".to_string()
        };
        (
            Rgba::new(239, 68, 68, 56),
            Rgba::new(252, 165, 165, 120),
            pal.error,
            Rgba::new(255, 224, 220, 255),
            lbl,
        )
    } else if snap.click_through {
        (
            Rgba::new(pal.primary.r, pal.primary.g, pal.primary.b, 40),
            Rgba::new(pal.primary.r, pal.primary.g, pal.primary.b, 110),
            pal.primary,
            pal.on_surface,
            "穿透中".to_string(),
        )
    } else {
        match overall_status {
            AgentStatus::Running | AgentStatus::Done => (
                Rgba::new(16, 185, 129, 44),
                Rgba::new(110, 231, 183, 105),
                pal.success,
                Rgba::new(186, 247, 222, 255),
                overall_status.label_zh().to_string(),
            ),
            AgentStatus::Error => (
                Rgba::new(239, 68, 68, 56),
                Rgba::new(252, 165, 165, 120),
                pal.error,
                Rgba::new(255, 224, 220, 255),
                "失败".to_string(),
            ),
            AgentStatus::Thinking | AgentStatus::Waiting => (
                Rgba::new(pal.primary.r, pal.primary.g, pal.primary.b, 42),
                Rgba::new(pal.primary.r, pal.primary.g, pal.primary.b, 110),
                pal.primary,
                pal.on_surface,
                overall_status.label_zh().to_string(),
            ),
            AgentStatus::Idle => (
                Rgba::new(255, 255, 255, 18),
                Rgba::new(255, 255, 255, 34),
                pal.success,
                pal.on_surface_variant,
                "空闲".to_string(),
            ),
        }
    };

    // Real circular mini DaFeiYu portrait badge in top-left header
    let avatar_r = sf(14.0, dpi);
    let avatar_cx = panel.x + pad + avatar_r;
    let avatar_cy = panel.y + header_h * 0.5;
    let avatar_px = (avatar_r * 2.0).round() as i32;
    let avatar_canvas = render_active_pet_avatar(snap, avatar_px);
    if let Some(av) = avatar_canvas.as_ref() {
        canvas.fill_circle(
            avatar_cx,
            avatar_cy,
            avatar_r,
            Rgba::new(pal.primary_container.r, pal.primary_container.g, pal.primary_container.b, 44),
        );
        canvas.blit_circle_avatar(av, avatar_cx, avatar_cy, avatar_r - sf(0.8, dpi));
        canvas.stroke_circle(
            avatar_cx,
            avatar_cy,
            avatar_r,
            sf(1.2, dpi),
            Rgba::new(pal.primary.r, pal.primary.g, pal.primary.b, 160),
        );
        // Live status dot nestled cleanly at bottom-right rim of the portrait
        let sdx = avatar_cx + avatar_r * 0.68;
        let sdy = avatar_cy + avatar_r * 0.68;
        canvas.fill_circle(sdx, sdy, sf(4.4, dpi), Rgba::new(16, 18, 24, 220));
        canvas.fill_circle(sdx, sdy, sf(3.0, dpi), badge_dot);
    } else {
        canvas.fill_circle(
            avatar_cx - sf(4.0, dpi),
            avatar_cy,
            sf(7.5, dpi),
            Rgba::new(badge_dot.r, badge_dot.g, badge_dot.b, 44),
        );
        canvas.fill_circle(avatar_cx - sf(4.0, dpi), avatar_cy, sf(4.2, dpi), badge_dot);
    }

    let btn = sf(28.0, dpi);
    let bgap = sf(4.0, dpi);
    let by = panel.y + (header_h - btn) * 0.5;
    let right_edge = panel.x + panel.w - pad;
    let b_hide = RectF::new(right_edge - btn, by, btn, btn);
    let b_pin = RectF::new(b_hide.x - bgap - btn, by, btn, btn);
    let b_settings = RectF::new(b_pin.x - bgap - btn, by, btn, btn);

    if !snap.click_through {
        draw_micro_button(
            &mut canvas,
            b_settings,
            dpi,
            &pal,
            hovered == HitZone::BtnSettings,
            false,
            false,
            MicroIcon::Gear,
        );
        draw_micro_button(
            &mut canvas,
            b_pin,
            dpi,
            &pal,
            hovered == HitZone::BtnClickThrough,
            false,
            false,
            MicroIcon::Pin,
        );
        draw_micro_button(
            &mut canvas,
            b_hide,
            dpi,
            &pal,
            hovered == HitZone::BtnHide,
            false,
            true,
            MicroIcon::Close,
        );
        hit_map.push(HitZone::BtnSettings, b_settings);
        hit_map.push(HitZone::BtnClickThrough, b_pin);
        hit_map.push(HitZone::BtnHide, b_hide);
    }

    let title_x = if avatar_canvas.is_some() {
        avatar_cx + avatar_r + sf(10.0, dpi)
    } else {
        panel.x + pad + sf(20.0, dpi)
    };
    let badge_label = run.map(|r| r.label.to_owned()).unwrap_or(badge_label);
    let pill_w = sf(54.0, dpi);
    let pill_h = sf(21.0, dpi);
    let max_title_w = (b_settings.x - sf(10.0, dpi) - pill_w - sf(8.0, dpi) - title_x).max(sf(64.0, dpi));
    let actual_title_w = (measured_title_w + sf(4.0, dpi)).clamp(sf(44.0, dpi), max_title_w);
    let status_pill_rc = RectF::new(
        title_x + actual_title_w + sf(6.0, dpi),
        panel.y + (header_h - pill_h) * 0.5,
        pill_w,
        pill_h,
    );
    canvas.fill_round_rect(status_pill_rc, pill_h * 0.5, badge_bg);
    canvas.stroke_round_rect(status_pill_rc, pill_h * 0.5, sf(1.0, dpi), badge_border);

    if !snap.collapsed {
        canvas.draw_line_aa(
            panel.x + pad,
            panel.y + header_h,
            panel.x + panel.w - pad,
            panel.y + header_h,
            sf(1.0, dpi),
            frost_div,
        );
    }

    // 3. Body Layout: Accent Glass CTA -> 3-Tile Hardware Strip -> Live Task & Failure Status
    let mut y = panel.y + header_h + sf(12.0, dpi);
    let mut launch_btn_rc = RectF::default();
    let mut stop_btn_rc = RectF::default();
    let mut hw_tiles: [RectF; 3] = [RectF::default(); 3];
    let mut tab_rects: Vec<(RectF, String, AgentStatus, bool)> = Vec::new();
    let mut task_rc = RectF::default();

    let sys = &snap.system_metrics;
    let cpu_tone = load_tone_color(sys.cpu_pct, 75.0, 90.0, &pal);
    let mem_tone = load_tone_color(sys.mem_pct, 80.0, 92.0, &pal);
    let vram_tone = if sys.vram_available {
        load_tone_color(sys.vram_pct, 80.0, 92.0, &pal)
    } else {
        pal.outline
    };

    if !snap.collapsed {
        // Zone 1: Luminous Accent Glass CTA ("一键启动") + Optional "清空"
        if show_secondary {
            let fgap = sf(8.0, dpi);
            let launch_w = (inner_w - fgap) * 0.74;
            let stop_w = inner_w - fgap - launch_w;
            launch_btn_rc = RectF::new(panel.x + pad, y, launch_w, cta_h);
            stop_btn_rc = RectF::new(launch_btn_rc.x + launch_w + fgap, y, stop_w, cta_h);
        } else {
            launch_btn_rc = RectF::new(panel.x + pad, y, inner_w, cta_h);
        }

        let (cta_l, cta_r) = if hovered == HitZone::BtnDailyLaunch {
            (
                Rgba::new(pal.primary.r, pal.primary.g, pal.primary.b, 235),
                Rgba::new(pal.primary.r, pal.primary.g, pal.primary.b, 235),
            )
        } else {
            (
                Rgba::new(pal.primary_container.r, pal.primary_container.g, pal.primary_container.b, 224),
                Rgba::new(pal.primary.r, pal.primary.g, pal.primary.b, 214),
            )
        };
        canvas.fill_round_rect_hgradient(launch_btn_rc, sf(9.0, dpi), cta_l, cta_r);
        canvas.stroke_round_rect(
            launch_btn_rc,
            sf(9.0, dpi),
            sf(1.0, dpi),
            Rgba::new(255, 255, 255, 58),
        );
        canvas.draw_specular_rim(
            launch_btn_rc.x + sf(12.0, dpi),
            launch_btn_rc.y + sf(1.0, dpi),
            launch_btn_rc.w - sf(24.0, dpi),
            sf(1.0, dpi),
            Rgba::new(255, 255, 255, 110),
        );
        if !run.is_some_and(|r| r.live) {
            let play_cx = launch_btn_rc.x + launch_btn_rc.w * 0.5 - sf(42.0, dpi);
            let play_cy = launch_btn_rc.y + launch_btn_rc.h * 0.5;
            canvas.fill_triangle(
                (play_cx - sf(4.0, dpi), play_cy - sf(5.2, dpi)),
                (play_cx + sf(5.4, dpi), play_cy),
                (play_cx - sf(4.0, dpi), play_cy + sf(5.2, dpi)),
                pal.on_primary_container,
            );
            hit_map.push(HitZone::BtnDailyLaunch, launch_btn_rc);
        }

        if show_secondary {
            let action = stop.unwrap_or(HitZone::BtnClearCards);
            let stop_bg = if hovered == action {
                Rgba::new(239, 68, 68, 210)
            } else {
                Rgba::new(239, 68, 68, 48)
            };
            canvas.fill_round_rect(stop_btn_rc, sf(9.0, dpi), stop_bg);
            canvas.stroke_round_rect(
                stop_btn_rc,
                sf(9.0, dpi),
                sf(1.0, dpi),
                Rgba::new(252, 165, 165, 110),
            );
            let stop_fg = Rgba::new(255, 232, 230, 255);
            draw_stop_icon(
                &mut canvas,
                stop_btn_rc.x + sf(20.0, dpi),
                stop_btn_rc.y + stop_btn_rc.h * 0.5,
                sf(9.0, dpi),
                stop_fg,
            );
            hit_map.push(action, stop_btn_rc);
        }

        y += cta_h + gap;

        // Zone 2: 3-Tile Frosted Glass Hardware Strip (CPU / 内存 / 显存)
        let hgap = sf(8.0, dpi);
        let tile_w = (inner_w - hgap * 2.0) / 3.0;
        let tile_specs = [
            (sys.cpu_pct, cpu_tone, true),
            (sys.mem_pct, mem_tone, sys.mem_total_gb > 0.0),
            (sys.vram_pct, vram_tone, sys.vram_available),
        ];
        for (i, (pct_val, tone, avail)) in tile_specs.iter().take(hw_count).enumerate() {
            let rc = RectF::new(panel.x + pad + (i as f32) * (tile_w + hgap), y, tile_w, hw_h);
            hw_tiles[i] = rc;
            canvas.fill_round_rect(rc, sf(10.0, dpi), frost_tile);
            let tile_border = if *avail && *pct_val >= 85.0 {
                Rgba::new(tone.r, tone.g, tone.b, 125)
            } else {
                frost_border
            };
            canvas.stroke_round_rect(rc, sf(10.0, dpi), sf(1.0, dpi), tile_border);
            canvas.fill_circle(
                rc.x + rc.w - sf(12.0, dpi),
                rc.y + sf(14.5, dpi),
                sf(2.9, dpi),
                *tone,
            );
            let bx = rc.x + sf(10.0, dpi);
            let bw = rc.w - sf(20.0, dpi);
            let by_bar = rc.y + sf(47.0, dpi);
            let bh = sf(3.6, dpi);
            canvas.fill_round_rect(RectF::new(bx, by_bar, bw, bh), bh * 0.5, frost_track);
            if *avail && *pct_val > 0.5 {
                let fw = (bw * (*pct_val / 100.0).clamp(0.0, 1.0)).max(bh);
                canvas.fill_round_rect(RectF::new(bx, by_bar, fw, bh), bh * 0.5, *tone);
            }
        }
        y += hw_space;

        // Zone 3: Live Task & Failure Status
        if has_tabs {
            let mut tx = panel.x + pad;
            let count = snap.cards.len().min(4);
            let tw = ((inner_w - sf(6.0, dpi) * ((count - 1) as f32)) / (count as f32)).min(sf(120.0, dpi));
            for (idx, card) in snap.cards.iter().take(count).enumerate() {
                let active = hero.map(|h| h.agent == card.agent).unwrap_or(idx == 0);
                let rc = RectF::new(tx, y, tw, tab_bar_h);
                let fill = if active {
                    if card.status == AgentStatus::Error {
                        Rgba::new(239, 68, 68, 64)
                    } else {
                        Rgba::new(pal.primary_container.r, pal.primary_container.g, pal.primary_container.b, 210)
                    }
                } else if hovered == HitZone::AgentTab(idx) {
                    frost_hover
                } else {
                    frost_tile
                };
                canvas.fill_round_rect(rc, sf(7.0, dpi), fill);
                let tab_border = if card.status == AgentStatus::Error {
                    Rgba::new(252, 165, 165, 130)
                } else {
                    frost_border
                };
                if !active || card.status == AgentStatus::Error {
                    canvas.stroke_round_rect(rc, sf(7.0, dpi), sf(1.0, dpi), tab_border);
                }
                let tdot = match card.status {
                    AgentStatus::Error => pal.error,
                    AgentStatus::Running | AgentStatus::Done => pal.success,
                    _ => pal.primary,
                };
                canvas.fill_circle(
                    rc.x + sf(10.0, dpi),
                    rc.y + rc.h * 0.5,
                    sf(3.0, dpi),
                    if active && card.status != AgentStatus::Error {
                        pal.on_primary_container
                    } else {
                        tdot
                    },
                );
                let tab_label = if !card.title.is_empty() {
                    card.title.clone()
                } else {
                    card.agent.clone()
                };
                hit_map.push(HitZone::AgentTab(idx), rc);
                tab_rects.push((rc, tab_label, card.status, active));
                tx += tw + sf(6.0, dpi);
            }
            y += tab_bar_h + sf(8.0, dpi);
        }

        task_rc = RectF::new(panel.x + pad, y, inner_w, task_h);
        if let Some(card) = hero {
            let is_err = card.status == AgentStatus::Error;
            let card_bg = if is_err {
                Rgba::new(239, 68, 68, 42)
            } else {
                frost_elev
            };
            let card_border = if is_err {
                Rgba::new(252, 165, 165, 128)
            } else {
                frost_border
            };
            let stripe_col = match card.status {
                AgentStatus::Error => pal.error,
                AgentStatus::Running | AgentStatus::Done => pal.success,
                _ => pal.primary,
            };
            canvas.fill_round_rect(task_rc, sf(10.0, dpi), card_bg);
            canvas.stroke_round_rect(task_rc, sf(10.0, dpi), sf(1.0, dpi), card_border);
            canvas.fill_round_rect(
                RectF::new(
                    task_rc.x + sf(8.0, dpi),
                    task_rc.y + sf(10.0, dpi),
                    sf(3.5, dpi),
                    task_rc.h - sf(20.0, dpi),
                ),
                sf(2.0, dpi),
                stripe_col,
            );

            let content_x = task_rc.x + sf(20.0, dpi);
            let content_w = task_rc.w - sf(32.0, dpi);
            let bar_y = task_rc.y + sf(38.0, dpi);
            let bar_h = sf(5.0, dpi);
            if card.progress.is_some() {
                canvas.fill_round_rect(RectF::new(content_x, bar_y, content_w, bar_h), bar_h * 0.5, frost_track);
            }
            let pct_val = card.progress.unwrap_or(0);
            if pct_val > 0 {
                let fill_w = (content_w * (f32::from(pct_val.min(100)) / 100.0)).max(bar_h);
                if is_err {
                    canvas.fill_round_rect(
                        RectF::new(content_x, bar_y, fill_w, bar_h),
                        bar_h * 0.5,
                        pal.error,
                    );
                } else if card.status == AgentStatus::Done {
                    canvas.fill_round_rect(
                        RectF::new(content_x, bar_y, fill_w, bar_h),
                        bar_h * 0.5,
                        pal.success,
                    );
                } else {
                    canvas.fill_round_rect_hgradient(
                        RectF::new(content_x, bar_y, fill_w, bar_h),
                        bar_h * 0.5,
                        pal.primary_container,
                        pal.primary,
                    );
                }
            }
        } else {
            let has_fail_hist = snap.session_failed_count > 0;
            canvas.fill_round_rect(task_rc, sf(9.0, dpi), frost_tile);
            canvas.stroke_round_rect(
                task_rc,
                sf(9.0, dpi),
                sf(1.0, dpi),
                if has_fail_hist {
                    Rgba::new(252, 165, 165, 120)
                } else {
                    frost_border
                },
            );
            canvas.fill_circle(
                task_rc.x + sf(15.0, dpi),
                task_rc.y + task_rc.h * 0.5,
                sf(3.3, dpi),
                if has_fail_hist { pal.error } else { pal.success },
            );
        }
    }

    // 4. Crisp GDI+ Typography (Full Contrast Alpha = 255 over Real Win11 Acrylic Glass)
    {
        let surf = GpSurface::attach(&mut canvas)?;

        // Full unclipped title ("大肥鱼") & dynamic status pill
        surf.draw_text(
            fonts.headline_sm,
            fonts.fmt_single_left,
            pal.on_surface,
            &header_title,
            RectF::new(
                title_x,
                panel.y + (header_h - sf(24.0, dpi)) * 0.5,
                actual_title_w + sf(4.0, dpi),
                sf(24.0, dpi),
            ),
        );
        surf.draw_text(
            fonts.label_sm,
            fonts.fmt_single_center,
            badge_fg,
            &badge_label,
            status_pill_rc,
        );

        if !snap.collapsed {
            surf.draw_text(
                fonts.title_md,
                fonts.fmt_single_center,
                pal.on_primary_container,
                match run {
                    Some(r) if r.can_stop => "本机活动正在执行",
                    Some(r) if r.live => "等待执行器确认",
                    _ if menu::needs_setup(snap) => "配置每日",
                    _ => "一键启动",
                },
                RectF::new(
                    launch_btn_rc.x + sf(14.0, dpi),
                    launch_btn_rc.y,
                    launch_btn_rc.w - sf(14.0, dpi),
                    launch_btn_rc.h,
                ),
            );
            if show_secondary {
                surf.draw_text(
                    fonts.label_lg,
                    fonts.fmt_single_center,
                    Rgba::new(255, 232, 230, 255),
                    if stop.is_some() { "停止" } else { "清空" },
                    RectF::new(
                        stop_btn_rc.x + sf(18.0, dpi),
                        stop_btn_rc.y,
                        stop_btn_rc.w - sf(20.0, dpi),
                        stop_btn_rc.h,
                    ),
                );
            }

            // Zone 2: 3-Tile Hardware Telemetry Typography (CPU / 内存 / 显存)
            let cpu_big = format!("{:.0}%", sys.cpu_pct);
            let cpu_sub = format!("峰值 {:.0}%", sys.cpu_peak_pct.max(sys.cpu_pct));
            let mem_big = if sys.mem_total_gb > 0.0 {
                format!("{:.0}%", sys.mem_pct)
            } else {
                "--".to_string()
            };
            let mem_sub = if sys.mem_total_gb > 0.0 {
                format!("{:.1}/{:.0}G", sys.mem_used_gb, sys.mem_total_gb)
            } else {
                "--".to_string()
            };
            let vram_big = if sys.vram_available {
                format!("{:.0}%", sys.vram_pct)
            } else {
                "--".to_string()
            };
            let vram_sub = if sys.vram_available {
                format!("{:.1}/{:.0}G", sys.vram_used_gb, sys.vram_total_gb)
            } else {
                "--".to_string()
            };

            let tile_texts = [
                ("CPU", cpu_big, cpu_sub, cpu_tone, sys.cpu_pct >= 75.0),
                ("内存", mem_big, mem_sub, mem_tone, sys.mem_pct >= 80.0),
                (
                    "显存",
                    vram_big,
                    vram_sub,
                    vram_tone,
                    sys.vram_available && sys.vram_pct >= 80.0,
                ),
            ];
            for (i, (lbl, big, sub, tone, hot)) in tile_texts.iter().take(hw_count).enumerate() {
                let rc = hw_tiles[i];
                let tx = rc.x + sf(10.0, dpi);
                let tw = rc.w - sf(20.0, dpi);
                surf.draw_text(
                    fonts.label_sm,
                    fonts.fmt_single_left,
                    pal.on_surface_variant,
                    lbl,
                    RectF::new(tx, rc.y + sf(7.0, dpi), tw - sf(12.0, dpi), sf(15.0, dpi)),
                );
                surf.draw_text(
                    fonts.mono_metric,
                    fonts.fmt_single_left,
                    if *hot { *tone } else { pal.on_surface },
                    big,
                    RectF::new(tx, rc.y + sf(22.0, dpi), tw, sf(23.0, dpi)),
                );
                surf.draw_text(
                    fonts.mono_sm,
                    fonts.fmt_single_left,
                    pal.on_surface_variant,
                    sub,
                    RectF::new(tx, rc.y + sf(54.0, dpi), tw, sf(16.0, dpi)),
                );
            }

            // Zone 3: Optional Multi-Task Tabs
            for (rc, name, status, active) in &tab_rects {
                let fg = if *active {
                    if *status == AgentStatus::Error {
                        pal.on_error_container
                    } else {
                        pal.on_primary_container
                    }
                } else if *status == AgentStatus::Error {
                    pal.error
                } else {
                    pal.on_surface_variant
                };
                surf.draw_text(
                    fonts.label_sm,
                    fonts.fmt_single_left,
                    fg,
                    name,
                    RectF::new(
                        rc.x + sf(18.0, dpi),
                        rc.y,
                        (rc.w - sf(22.0, dpi)).max(24.0),
                        rc.h,
                    ),
                );
            }

            // Zone 3: Live Task Card / Compact Idle Strip Typography
            if let Some(card) = hero {
                let is_err = card.status == AgentStatus::Error;
                let content_x = task_rc.x + sf(20.0, dpi);
                let content_w = task_rc.w - sf(32.0, dpi);
                let task_title = if !card.title.is_empty() {
                    card.title.as_str()
                } else {
                    card.agent.as_str()
                };
                let elapsed_ms = if run.is_some_and(|r| !r.live) {
                    card.updated_at_ms.saturating_sub(card.started_at_ms)
                } else if matches!(
                    card.status,
                    AgentStatus::Running | AgentStatus::Thinking | AgentStatus::Waiting
                ) {
                    now_epoch_ms().saturating_sub(card.started_at_ms)
                } else {
                    card.updated_at_ms.saturating_sub(card.started_at_ms)
                };
                let elapsed_str = format_elapsed_mmss(elapsed_ms);

                let right_val = if let Some(r) = run {
                    card.progress.filter(|_| r.live).map(|p| format!("{p}%")).unwrap_or_else(|| r.label.into())
                } else if is_err {
                    "失败".to_string()
                } else if let Some(p) = card.progress {
                    format!("{p}%")
                } else {
                    card.status.label_zh().to_string()
                };
                let right_col = match card.status {
                    AgentStatus::Error => pal.error,
                    AgentStatus::Done => pal.success,
                    _ => pal.primary,
                };

                surf.draw_text(
                    fonts.title_md,
                    fonts.fmt_single_left,
                    if is_err { pal.on_error_container } else { pal.on_surface },
                    task_title,
                    RectF::new(
                        content_x,
                        task_rc.y + sf(10.0, dpi),
                        (content_w - sf(66.0, dpi)).max(40.0),
                        sf(22.0, dpi),
                    ),
                );
                surf.draw_text(
                    fonts.mono_metric,
                    fonts.fmt_single_right,
                    right_col,
                    &right_val,
                    RectF::new(
                        content_x + content_w - sf(64.0, dpi),
                        task_rc.y + sf(9.0, dpi),
                        sf(64.0, dpi),
                        sf(24.0, dpi),
                    ),
                );

                let mut sy = task_rc.y + sf(49.0, dpi);
                if !step_text.is_empty() && step_h > 0.0 {
                    surf.draw_text(
                        fonts.body_md,
                        fonts.fmt_wrap,
                        if is_err { pal.on_error_container } else { pal.on_surface },
                        &step_text,
                        RectF::new(content_x, sy, content_w, step_h),
                    );
                    sy += step_h + sf(6.0, dpi);
                }
                if !next_text.is_empty() && next_h > 0.0 {
                    surf.draw_text(
                        fonts.body_sm,
                        fonts.fmt_wrap,
                        pal.tertiary,
                        &format!("下一步 · {next_text}"),
                        RectF::new(content_x, sy, content_w, next_h),
                    );
                }

                // Bottom live meta row: elapsed timer + task failure count
                let meta_y = task_rc.y + task_rc.h - sf(22.0, dpi);
                let left_meta = if !card.title.is_empty() && card.title != card.agent {
                    format!("{} · {}", elapsed_str, card.agent)
                } else {
                    format!("耗时 {elapsed_str}")
                };
                surf.draw_text(
                    fonts.mono_sm,
                    fonts.fmt_single_left,
                    pal.on_surface_variant,
                    &left_meta,
                    RectF::new(content_x, meta_y, content_w * 0.56, sf(16.0, dpi)),
                );

                let (right_meta, right_meta_col) = if let Some(r) = run {
                    (format!("#{:08x}", r.id >> 96), pal.on_surface_variant)
                } else if failed_cards > 0 && !is_err {
                    (format!("另有 {failed_cards} 项失败"), pal.error)
                } else if snap.session_failed_count > 0 {
                    (
                        format!("失败 {} · 完成 {}", snap.session_failed_count, snap.session_done_count),
                        pal.error,
                    )
                } else if snap.session_done_count > 0 {
                    (format!("已完成 {}", snap.session_done_count), pal.success)
                } else {
                    ("无失败".to_string(), pal.on_surface_variant)
                };
                surf.draw_text(
                    fonts.mono_sm,
                    fonts.fmt_single_right,
                    right_meta_col,
                    &right_meta,
                    RectF::new(
                        content_x + content_w * 0.52,
                        meta_y,
                        content_w * 0.48,
                        sf(16.0, dpi),
                    ),
                );
            } else {
                // Single-row live status when idle
                surf.draw_text(
                    fonts.label_lg,
                    fonts.fmt_single_left,
                    pal.on_surface_variant,
                    "无运行任务",
                    RectF::new(
                        task_rc.x + sf(26.0, dpi),
                        task_rc.y,
                        sf(120.0, dpi),
                        task_rc.h,
                    ),
                );
                let (stat_str, stat_col) = if snap.session_failed_count > 0 {
                    (
                        format!("失败 {} · 完成 {}", snap.session_failed_count, snap.session_done_count),
                        pal.error,
                    )
                } else if snap.session_done_count > 0 {
                    (format!("已完成 {} · 无失败", snap.session_done_count), pal.success)
                } else {
                    ("无失败".to_string(), pal.on_surface_variant)
                };
                surf.draw_text(
                    fonts.mono_sm,
                    fonts.fmt_single_right,
                    stat_col,
                    &stat_str,
                    RectF::new(
                        task_rc.x + sf(148.0, dpi),
                        task_rc.y,
                        task_rc.w - sf(162.0, dpi),
                        task_rc.h,
                    ),
                );
            }
        }
    }

    Some((canvas, hit_map))
}

fn render_settings_view(
    snap: &HudSnapshot,
    dpi: i32,
    hovered: HitZone,
) -> Option<(Canvas, HitMap)> {
    let fonts = GpFontSet::new(dpi)?;
    let pal = snap.effective_palette();

    // Native Win11 DWM rounded corners & Acrylic backdrop — zero fake outer shadow pad
    let panel_w = sf(388.0, dpi);
    let header_h = sf(50.0, dpi);
    let pad = sf(14.0, dpi);
    let gap = sf(10.0, dpi);
    let inner_w = panel_w - pad * 2.0;

    let sec_theme_h = sf(138.0, dpi);
    let sec_opacity_h = sf(78.0, dpi);
    let pet_rows = snap.available_pets.len().min(8).div_ceil(2).max(1);
    let sec_pet_h = sf(42.0, dpi) + (pet_rows as f32) * sf(40.0, dpi);
    let sec_toggles_h = sf(82.0, dpi);
    let footer_h = sf(40.0, dpi);

    let panel_h = header_h
        + sf(12.0, dpi)
        + sec_theme_h
        + gap
        + sec_opacity_h
        + gap
        + sec_pet_h
        + gap
        + sec_toggles_h
        + gap
        + footer_h
        + pad;

    let win_w = panel_w.ceil() as i32;
    let win_h = panel_h.ceil() as i32;
    let mut canvas = Canvas::new(win_w, win_h);
    let panel = RectF::new(0.0, 0.0, panel_w, panel_h);

    let frost_tile = Rgba::new(255, 255, 255, 16);
    let frost_elev = Rgba::new(255, 255, 255, 22);
    let frost_hover = Rgba::new(255, 255, 255, 32);
    let frost_border = Rgba::new(255, 255, 255, 28);
    let frost_div = Rgba::new(255, 255, 255, 20);
    let frost_track = Rgba::new(255, 255, 255, 28);

    canvas.draw_specular_rim(
        sf(14.0, dpi),
        sf(0.8, dpi),
        panel.w - sf(28.0, dpi),
        sf(1.0, dpi),
        Rgba::new(255, 255, 255, 58),
    );

    let mut hit_map = HitMap {
        panel,
        header: RectF::new(panel.x, panel.y, panel.w, header_h),
        slider_track: RectF::default(),
        controls: Vec::new(),
    };

    // Header: Back Button + Crisp Title + Saved Toast
    let back_rc = RectF::new(
        panel.x + pad,
        panel.y + (header_h - sf(28.0, dpi)) * 0.5,
        sf(28.0, dpi),
        sf(28.0, dpi),
    );
    draw_micro_button(
        &mut canvas,
        back_rc,
        dpi,
        &pal,
        hovered == HitZone::BtnBack,
        false,
        false,
        MicroIcon::Back,
    );
    hit_map.push(HitZone::BtnBack, back_rc);

    let toast_rc = RectF::new(
        panel.x + panel.w - pad - sf(62.0, dpi),
        panel.y + (header_h - sf(22.0, dpi)) * 0.5,
        sf(62.0, dpi),
        sf(22.0, dpi),
    );
    if snap.saved_toast_active {
        canvas.fill_round_rect(toast_rc, sf(11.0, dpi), Rgba::new(16, 185, 129, 54));
        canvas.stroke_round_rect(
            toast_rc,
            sf(11.0, dpi),
            sf(1.0, dpi),
            Rgba::new(110, 231, 183, 120),
        );
    }

    canvas.draw_line_aa(
        panel.x + pad,
        panel.y + header_h,
        panel.x + panel.w - pad,
        panel.y + header_h,
        sf(1.0, dpi),
        frost_div,
    );

    let mut y = panel.y + header_h + sf(12.0, dpi);

    channels::tabs(&mut canvas, &mut hit_map, snap, dpi, hovered, &fonts)?;
    if snap.view == HudView::Channels {
        channels::draw(&mut canvas, &mut hit_map, dpi, hovered, &fonts, &pal)?;
        return Some((canvas, hit_map));
    }

    // Section 1: 4 Theme Presets (2x2 Grid) + Clickable "随角色自动" Pill
    let sec1 = RectF::new(panel.x + pad, y, inner_w, sec_theme_h);
    canvas.fill_round_rect(sec1, sf(10.0, dpi), frost_elev);
    canvas.stroke_round_rect(sec1, sf(10.0, dpi), sf(1.0, dpi), frost_border);
    let auto_pill_w = sf(136.0, dpi);
    let auto_pill_h = sf(22.0, dpi);
    let auto_pill_rc = RectF::new(
        sec1.x + sec1.w - sf(12.0, dpi) - auto_pill_w,
        sec1.y + sf(8.0, dpi),
        auto_pill_w,
        auto_pill_h,
    );
    let auto_bg = if snap.auto_theme {
        Rgba::new(pal.primary_container.r, pal.primary_container.g, pal.primary_container.b, 224)
    } else if hovered == HitZone::BtnAutoTheme {
        frost_hover
    } else {
        frost_tile
    };
    canvas.fill_round_rect(auto_pill_rc, auto_pill_h * 0.5, auto_bg);
    if !snap.auto_theme {
        canvas.stroke_round_rect(auto_pill_rc, auto_pill_h * 0.5, sf(1.0, dpi), frost_border);
    }
    hit_map.push(HitZone::BtnAutoTheme, auto_pill_rc);

    let mut theme_rects: Vec<(ThemeId, RectF)> = Vec::new();
    let tgap = sf(8.0, dpi);
    let tw = (sec1.w - sf(24.0, dpi) - tgap) * 0.5;
    let th = sf(42.0, dpi);
    for (idx, tid) in ThemeId::ALL.iter().enumerate() {
        let col = (idx % 2) as f32;
        let row = (idx / 2) as f32;
        let rc = RectF::new(
            sec1.x + sf(12.0, dpi) + col * (tw + tgap),
            sec1.y + sf(36.0, dpi) + row * (th + tgap),
            tw,
            th,
        );
        let active = !snap.auto_theme && *tid == snap.theme;
        let tp = tid.palette();
        canvas.fill_round_rect(
            rc,
            sf(8.0, dpi),
            if hovered == HitZone::ThemeCard(*tid) {
                frost_hover
            } else {
                frost_tile
            },
        );
        let border = if active {
            pal.primary
        } else if hovered == HitZone::ThemeCard(*tid) {
            Rgba::new(255, 255, 255, 64)
        } else {
            frost_border
        };
        canvas.stroke_round_rect(rc, sf(8.0, dpi), sf(if active { 1.4 } else { 1.0 }, dpi), border);
        for (si_idx, col_dot) in tp.swatch.iter().enumerate() {
            let cx = rc.x + sf(14.0, dpi) + (si_idx as f32) * sf(8.0, dpi);
            let cy = rc.y + rc.h * 0.5;
            canvas.fill_circle(cx, cy, sf(6.0, dpi), *col_dot);
            canvas.stroke_circle(
                cx,
                cy,
                sf(6.0, dpi),
                sf(0.9, dpi),
                Rgba::new(255, 255, 255, 68),
            );
        }
        hit_map.push(HitZone::ThemeCard(*tid), rc);
        theme_rects.push((*tid, rc));
    }
    y += sec_theme_h + gap;

    // Section 2: Interactive Frosted Glass Opacity Slider (30% - 100%)
    let sec2 = RectF::new(panel.x + pad, y, inner_w, sec_opacity_h);
    canvas.fill_round_rect(sec2, sf(10.0, dpi), frost_tile);
    canvas.stroke_round_rect(sec2, sf(10.0, dpi), sf(1.0, dpi), frost_border);
    let track_rc = RectF::new(
        sec2.x + sf(14.0, dpi),
        sec2.y + sf(40.0, dpi),
        sec2.w - sf(28.0, dpi),
        sf(6.0, dpi),
    );
    let slider_hit_rc = RectF::new(
        track_rc.x - sf(4.0, dpi),
        track_rc.y - sf(10.0, dpi),
        track_rc.w + sf(8.0, dpi),
        sf(26.0, dpi),
    );
    let frac = ((f32::from(snap.opacity) - f32::from(MIN_OPACITY))
        / f32::from(255 - MIN_OPACITY))
    .clamp(0.0, 1.0);
    canvas.fill_round_rect(track_rc, sf(3.0, dpi), frost_track);
    canvas.fill_round_rect(
        RectF::new(track_rc.x, track_rc.y, (track_rc.w * frac).max(sf(6.0, dpi)), track_rc.h),
        sf(3.0, dpi),
        pal.primary_container,
    );
    let thumb_x = track_rc.x + track_rc.w * frac;
    let thumb_y = track_rc.y + track_rc.h * 0.5;
    let thumb_r = if hovered == HitZone::OpacitySlider {
        sf(8.4, dpi)
    } else {
        sf(7.2, dpi)
    };
    canvas.fill_circle(thumb_x, thumb_y, thumb_r, Rgba::new(255, 255, 255, 255));
    canvas.stroke_circle(thumb_x, thumb_y, thumb_r, sf(1.8, dpi), pal.primary_container);
    hit_map.slider_track = track_rc;
    hit_map.push(HitZone::OpacitySlider, slider_hit_rc);
    y += sec_opacity_h + gap;

    // Section 3: Desktop Pet Selector
    let sec3 = RectF::new(panel.x + pad, y, inner_w, sec_pet_h);
    canvas.fill_round_rect(sec3, sf(10.0, dpi), frost_tile);
    canvas.stroke_round_rect(sec3, sf(10.0, dpi), sf(1.0, dpi), frost_border);
    let mut pet_rects: Vec<(usize, RectF, String, bool)> = Vec::new();
    let pgap = sf(8.0, dpi);
    let pw = (sec3.w - sf(24.0, dpi) - pgap) * 0.5;
    let ph = sf(32.0, dpi);
    for (idx, opt) in snap.available_pets.iter().take(8).enumerate() {
        let col = (idx % 2) as f32;
        let row = (idx / 2) as f32;
        let rc = RectF::new(
            sec3.x + sf(12.0, dpi) + col * (pw + pgap),
            sec3.y + sf(34.0, dpi) + row * (ph + sf(8.0, dpi)),
            pw,
            ph,
        );
        let active = opt.id == snap.pet;
        let fill = if active {
            Rgba::new(pal.primary_container.r, pal.primary_container.g, pal.primary_container.b, 224)
        } else if hovered == HitZone::PetOption(idx) {
            frost_hover
        } else {
            frost_tile
        };
        canvas.fill_round_rect(rc, sf(8.0, dpi), fill);
        if !active {
            canvas.stroke_round_rect(rc, sf(8.0, dpi), sf(1.0, dpi), frost_border);
        }
        if let Some([r, g, b]) = opt.pack.as_ref().and_then(|p| p.accent_rgb) {
            let dot_col = if active {
                pal.on_primary_container
            } else {
                Rgba::new(r, g, b, 255)
            };
            canvas.fill_circle(
                rc.x + sf(14.0, dpi),
                rc.y + rc.h * 0.5,
                sf(4.0, dpi),
                dot_col,
            );
        }
        hit_map.push(HitZone::PetOption(idx), rc);
        pet_rects.push((idx, rc, opt.label.clone(), active));
    }
    y += sec_pet_h + gap;

    // Section 4: Overlay Switches (Speech & Click-through)
    let sec4 = RectF::new(panel.x + pad, y, inner_w, sec_toggles_h);
    canvas.fill_round_rect(sec4, sf(10.0, dpi), frost_tile);
    canvas.stroke_round_rect(sec4, sf(10.0, dpi), sf(1.0, dpi), frost_border);
    let sw_w = sf(40.0, dpi);
    let sw_h = sf(22.0, dpi);
    let sw1_rc = RectF::new(
        sec4.x + sec4.w - sf(14.0, dpi) - sw_w,
        sec4.y + sf(9.5, dpi),
        sw_w,
        sw_h,
    );
    let sw2_rc = RectF::new(
        sec4.x + sec4.w - sf(14.0, dpi) - sw_w,
        sec4.y + sf(50.5, dpi),
        sw_w,
        sw_h,
    );
    draw_toggle_switch(&mut canvas, sw1_rc, dpi, &pal, snap.speech_enabled);
    draw_toggle_switch(&mut canvas, sw2_rc, dpi, &pal, snap.click_through);
    canvas.draw_line_aa(
        sec4.x + sf(14.0, dpi),
        sec4.y + sf(41.0, dpi),
        sec4.x + sec4.w - sf(14.0, dpi),
        sec4.y + sf(41.0, dpi),
        sf(1.0, dpi),
        frost_div,
    );
    hit_map.push(HitZone::SwitchSpeech, sw1_rc);
    hit_map.push(HitZone::SwitchClickThrough, sw2_rc);
    y += sec_toggles_h + gap;

    // Footer: Reset Default (32%) + Save & Apply (68%)
    let fgap = sf(8.0, dpi);
    let reset_w = (inner_w - fgap) * 0.32;
    let save_w = inner_w - fgap - reset_w;
    let reset_rc = RectF::new(panel.x + pad, y, reset_w, footer_h);
    let save_rc = RectF::new(reset_rc.x + reset_w + fgap, y, save_w, footer_h);

    canvas.fill_round_rect(
        reset_rc,
        sf(9.0, dpi),
        if hovered == HitZone::BtnResetPrefs {
            frost_hover
        } else {
            frost_tile
        },
    );
    canvas.stroke_round_rect(reset_rc, sf(9.0, dpi), sf(1.0, dpi), frost_border);

    let (save_l, save_r) = if hovered == HitZone::BtnSavePrefs {
        (
            Rgba::new(pal.primary.r, pal.primary.g, pal.primary.b, 235),
            Rgba::new(pal.primary.r, pal.primary.g, pal.primary.b, 235),
        )
    } else {
        (
            Rgba::new(pal.primary_container.r, pal.primary_container.g, pal.primary_container.b, 224),
            Rgba::new(pal.primary.r, pal.primary.g, pal.primary.b, 214),
        )
    };
    canvas.fill_round_rect_hgradient(save_rc, sf(9.0, dpi), save_l, save_r);
    canvas.stroke_round_rect(save_rc, sf(9.0, dpi), sf(1.0, dpi), Rgba::new(255, 255, 255, 58));
    draw_check_icon(
        &mut canvas,
        save_rc.x + save_rc.w * 0.5 - sf(44.0, dpi),
        save_rc.y + save_rc.h * 0.5,
        sf(12.0, dpi),
        pal.on_primary_container,
    );
    hit_map.push(HitZone::BtnResetPrefs, reset_rc);
    hit_map.push(HitZone::BtnSavePrefs, save_rc);

    // GDI+ Typography for Settings View
    {
        let surf = GpSurface::attach(&mut canvas)?;
        if snap.saved_toast_active {
            surf.draw_text(
                fonts.label_sm,
                fonts.fmt_single_center,
                pal.on_success_container,
                "已应用",
                toast_rc,
            );
        }

        // Section 1 header & auto-theme pill + manual preset cards
        surf.draw_text(
            fonts.label_lg,
            fonts.fmt_single_left,
            pal.on_surface,
            "主题配色",
            RectF::new(sec1.x + sf(14.0, dpi), sec1.y + sf(9.0, dpi), sf(110.0, dpi), sf(20.0, dpi)),
        );
        let auto_label = if snap.auto_theme {
            format!("✦ {}", snap.active_theme_label)
        } else {
            "随角色自动换色".to_string()
        };
        surf.draw_text(
            fonts.label_sm,
            fonts.fmt_single_center,
            if snap.auto_theme {
                pal.on_primary_container
            } else {
                pal.on_surface_variant
            },
            &auto_label,
            auto_pill_rc,
        );
        for (tid, rc) in &theme_rects {
            let label_x = rc.x + sf(44.0, dpi);
            let label_w = rc.w - sf(50.0, dpi);
            surf.draw_text(
                fonts.label_lg,
                fonts.fmt_single_left,
                pal.on_surface,
                tid.name_zh(),
                RectF::new(label_x, rc.y + sf(5.0, dpi), label_w, sf(18.0, dpi)),
            );
            surf.draw_text(
                fonts.label_sm,
                fonts.fmt_single_left,
                pal.on_surface_variant,
                tid.tagline_zh(),
                RectF::new(label_x, rc.y + sf(23.0, dpi), label_w, sf(16.0, dpi)),
            );
        }

        // Section 2: Opacity Slider
        let pct = ((f32::from(snap.opacity) / 255.0) * 100.0).round() as u32;
        surf.draw_text(
            fonts.label_lg,
            fonts.fmt_single_left,
            pal.on_surface,
            "窗口不透明度",
            RectF::new(sec2.x + sf(14.0, dpi), sec2.y + sf(11.0, dpi), sf(150.0, dpi), sf(20.0, dpi)),
        );
        surf.draw_text(
            fonts.mono_metric,
            fonts.fmt_single_right,
            pal.primary,
            &format!("{pct}%"),
            RectF::new(sec2.x + sec2.w - sf(74.0, dpi), sec2.y + sf(10.0, dpi), sf(60.0, dpi), sf(22.0, dpi)),
        );
        surf.draw_text(
            fonts.mono_sm,
            fonts.fmt_single_left,
            pal.outline,
            "30%",
            RectF::new(sec2.x + sf(14.0, dpi), sec2.y + sf(56.0, dpi), sf(64.0, dpi), sf(18.0, dpi)),
        );
        surf.draw_text(
            fonts.mono_sm,
            fonts.fmt_single_right,
            pal.outline,
            "100%",
            RectF::new(sec2.x + sec2.w - sf(78.0, dpi), sec2.y + sf(56.0, dpi), sf(64.0, dpi), sf(18.0, dpi)),
        );

        // Section 3: Desktop Pet
        surf.draw_text(
            fonts.label_lg,
            fonts.fmt_single_left,
            pal.on_surface,
            "桌宠角色",
            RectF::new(sec3.x + sf(14.0, dpi), sec3.y + sf(9.0, dpi), sf(150.0, dpi), sf(20.0, dpi)),
        );
        for (_, rc, label, active) in &pet_rects {
            surf.draw_text(
                fonts.label_lg,
                fonts.fmt_single_center,
                if *active {
                    pal.on_primary_container
                } else {
                    pal.on_surface
                },
                label,
                *rc,
            );
        }

        // Section 4: Switches
        surf.draw_text(
            fonts.label_lg,
            fonts.fmt_single_left,
            pal.on_surface,
            "自动冒泡说话",
            RectF::new(sec4.x + sf(14.0, dpi), sec4.y + sf(10.0, dpi), sf(220.0, dpi), sf(21.0, dpi)),
        );
        surf.draw_text(
            fonts.label_lg,
            fonts.fmt_single_left,
            pal.on_surface,
            "面板鼠标穿透",
            RectF::new(sec4.x + sf(14.0, dpi), sec4.y + sf(51.0, dpi), sf(220.0, dpi), sf(21.0, dpi)),
        );

        // Footer buttons
        surf.draw_text(
            fonts.label_lg,
            fonts.fmt_single_center,
            pal.on_surface,
            "恢复默认",
            reset_rc,
        );
        surf.draw_text(
            fonts.title_md,
            fonts.fmt_single_center,
            pal.on_primary_container,
            "保存并应用",
            RectF::new(save_rc.x + sf(14.0, dpi), save_rc.y, save_rc.w - sf(14.0, dpi), save_rc.h),
        );
    }

    Some((canvas, hit_map))
}

fn draw_toggle_switch(canvas: &mut Canvas, rc: RectF, dpi: i32, pal: &ThemePalette, on: bool) {
    let r = rc.h * 0.5;
    let track = if on {
        Rgba::new(pal.primary_container.r, pal.primary_container.g, pal.primary_container.b, 230)
    } else {
        Rgba::new(255, 255, 255, 32)
    };
    canvas.fill_round_rect(rc, r, track);
    if !on {
        canvas.stroke_round_rect(rc, r, sf(1.0, dpi), Rgba::new(255, 255, 255, 48));
    }
    let knob_r = rc.h * 0.36;
    let kx = if on {
        rc.x + rc.w - rc.h * 0.5
    } else {
        rc.x + rc.h * 0.5
    };
    let ky = rc.y + rc.h * 0.5;
    let knob_col = if on {
        pal.on_primary_container
    } else {
        Rgba::new(240, 244, 250, 235)
    };
    canvas.fill_circle(kx, ky, knob_r, knob_col);
}

enum MicroIcon {
    Gear,
    Pin,
    Close,
    Back,
}

fn draw_micro_button(
    canvas: &mut Canvas,
    rc: RectF,
    dpi: i32,
    pal: &ThemePalette,
    hovered: bool,
    active: bool,
    danger: bool,
    icon: MicroIcon,
) {
    // Minimalist Fluent/DeskBox style: borderless transparent icon at rest, soft glass pill on hover
    let r = sf(7.0, dpi);
    let (fill_opt, border_opt, fg) = if active {
        (
            Some(Rgba::new(
                pal.primary_container.r,
                pal.primary_container.g,
                pal.primary_container.b,
                if hovered { 76 } else { 48 },
            )),
            Some(Rgba::new(pal.primary.r, pal.primary.g, pal.primary.b, 130)),
            pal.primary,
        )
    } else if hovered && danger {
        (
            Some(Rgba::new(239, 68, 68, 175)),
            Some(Rgba::new(252, 165, 165, 130)),
            Rgba::new(255, 240, 240, 255),
        )
    } else if hovered {
        (
            Some(Rgba::new(255, 255, 255, 30)),
            Some(Rgba::new(255, 255, 255, 42)),
            Rgba::new(250, 252, 255, 255),
        )
    } else {
        (None, None, Rgba::new(220, 228, 242, 220))
    };
    if let Some(fill) = fill_opt {
        canvas.fill_round_rect(rc, r, fill);
    }
    if let Some(border) = border_opt {
        canvas.stroke_round_rect(rc, r, sf(1.0, dpi), border);
    }

    let cx = rc.x + rc.w * 0.5;
    let cy = rc.y + rc.h * 0.5;
    let lw = sf(1.45, dpi);
    match icon {
        MicroIcon::Gear => {
            canvas.stroke_circle(cx, cy, sf(3.2, dpi), lw, fg);
            for i in 0..6 {
                let ang = (i as f32) * std::f32::consts::PI / 3.0;
                let x0 = cx + ang.cos() * sf(3.8, dpi);
                let y0 = cy + ang.sin() * sf(3.8, dpi);
                let x1 = cx + ang.cos() * sf(5.4, dpi);
                let y1 = cy + ang.sin() * sf(5.4, dpi);
                canvas.draw_line_aa(x0, y0, x1, y1, lw, fg);
            }
        }
        MicroIcon::Pin => {
            canvas.stroke_circle(cx, cy, sf(4.8, dpi), lw, fg);
            canvas.fill_circle(cx, cy, sf(1.6, dpi), fg);
        }
        MicroIcon::Close => {
            let h = sf(3.8, dpi);
            canvas.draw_line_aa(cx - h, cy - h, cx + h, cy + h, lw, fg);
            canvas.draw_line_aa(cx + h, cy - h, cx - h, cy + h, lw, fg);
        }
        MicroIcon::Back => {
            canvas.draw_line_aa(cx + sf(2.0, dpi), cy - sf(4.2, dpi), cx - sf(2.4, dpi), cy, lw, fg);
            canvas.draw_line_aa(cx - sf(2.4, dpi), cy, cx + sf(2.0, dpi), cy + sf(4.2, dpi), lw, fg);
        }
    }
}

fn draw_stop_icon(canvas: &mut Canvas, cx: f32, cy: f32, size: f32, color: Rgba) {
    let h = size * 0.5;
    canvas.stroke_round_rect(
        RectF::new(cx - h, cy - h, size, size),
        size * 0.18,
        (size * 0.16).max(1.3),
        color,
    );
}

fn draw_check_icon(canvas: &mut Canvas, cx: f32, cy: f32, size: f32, color: Rgba) {
    let s = size * 0.5;
    let lw = (size * 0.16).max(1.4);
    canvas.draw_line_aa(cx - s * 0.72, cy + s * 0.05, cx - s * 0.15, cy + s * 0.62, lw, color);
    canvas.draw_line_aa(cx - s * 0.15, cy + s * 0.62, cx + s * 0.78, cy - s * 0.55, lw, color);
}

fn update_opacity_from_client_x(lx: f32) -> bool {
    UI_CTX.with(|slot| {
        let borrow = slot.borrow();
        let Some(ctx) = borrow.as_ref() else {
            return false;
        };
        let track = ctx.hit_map.slider_track;
        if track.w <= 1.0 {
            return false;
        }
        let frac = ((lx - track.x) / track.w).clamp(0.0, 1.0);
        let next = (f32::from(MIN_OPACITY) + frac * f32::from(255 - MIN_OPACITY)).round() as u8;
        if let Ok(mut guard) = ctx.state.lock() {
            if guard.opacity != next {
                guard.opacity = next;
                return true;
            }
        }
        false
    })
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

fn get_virtual_screen_rect() -> RECT {
    unsafe {
        let left = GetSystemMetrics(SM_XVIRTUALSCREEN);
        let top = GetSystemMetrics(SM_YVIRTUALSCREEN);
        let w = GetSystemMetrics(SM_CXVIRTUALSCREEN);
        let h = GetSystemMetrics(SM_CYVIRTUALSCREEN);
        if w > 0 && h > 0 {
            RECT {
                left,
                top,
                right: left + w,
                bottom: top + h,
            }
        } else {
            get_work_area()
        }
    }
}

fn lparam_xy(l_param: isize) -> (f32, f32) {
    let x = (l_param & 0xFFFF) as u16 as i16 as f32;
    let y = ((l_param >> 16) & 0xFFFF) as u16 as i16 as f32;
    (x, y)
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
        WM_TIMER => {
            if w_param == TIMER_ID_ANIM {
                on_anim_timer_tick();
            } else {
                sync_hud_window();
            }
            0
        }
        WM_TRAYICON => {
            let ev = (l_param as u32) & 0xFFFF;
            match ev {
                WM_LBUTTONUP | WM_LBUTTONDBLCLK => handle_tray_left_click(),
                WM_RBUTTONUP | WM_CONTEXTMENU => show_tray_menu(),
                _ => {}
            }
            0
        }
        WM_COMMAND => {
            handle_command(w_param & 0xFFFF);
            0
        }
        WM_DESTROY => {
            KillTimer(hwnd, TIMER_ID_TELEMETRY);
            KillTimer(hwnd, TIMER_ID_ANIM);
            remove_tray_icon(hwnd);
            let handles = UI_CTX.with(|slot| {
                slot.borrow()
                    .as_ref()
                    .map(|c| (c.dock_hwnd, c.hud_hwnd, c.bubble_hwnd, c.pet_hwnd))
            });
            if let Some((dock_h, hud_h, bubble_h, pet_h)) = handles {
                for h in [dock_h, hud_h, bubble_h, pet_h] {
                    if !h.is_null() {
                        DestroyWindow(h);
                    }
                }
            }
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(hwnd, msg, w_param, l_param),
    }
}

unsafe extern "system" fn bubble_wnd_proc(
    hwnd: HWND,
    msg: u32,
    w_param: usize,
    l_param: isize,
) -> isize {
    match msg {
        WM_ERASEBKGND => 1,
        WM_MOUSEACTIVATE => MA_NOACTIVATE,
        _ => DefWindowProcW(hwnd, msg, w_param, l_param),
    }
}

unsafe extern "system" fn pet_wnd_proc(
    hwnd: HWND,
    msg: u32,
    w_param: usize,
    l_param: isize,
) -> isize {
    match msg {
        WM_ERASEBKGND => 1,
        WM_MOUSEACTIVATE => MA_NOACTIVATE,
        WM_SETCURSOR => {
            if (l_param & 0xFFFF) == HTCLIENT {
                let is_dragging = UI_CTX.with(|slot| {
                    slot.borrow()
                        .as_ref()
                        .map(|c| c.pet_dragging)
                        .unwrap_or(false)
                });
                let cursor_id = if is_dragging { IDC_SIZEALL } else { IDC_HAND };
                SetCursor(LoadCursorW(null_mut(), cursor_id));
                return 1;
            }
            DefWindowProcW(hwnd, msg, w_param, l_param)
        }
        WM_LBUTTONDOWN => {
            let mut rc = RECT::default();
            let cur = cursor_position();
            GetWindowRect(hwnd, &mut rc);
            UI_CTX.with(|slot| {
                if let Some(ctx) = slot.borrow_mut().as_mut() {
                    ctx.pet_pressed = true;
                    ctx.pet_dragging = false;
                    ctx.pet_press_cursor = cur;
                    ctx.pet_press_origin = POINT {
                        x: rc.left,
                        y: rc.top,
                    };
                }
            });
            SetCapture(hwnd);
            0
        }
        WM_MOUSEMOVE => {
            let drag_state = UI_CTX.with(|slot| {
                let borrow = slot.borrow();
                let ctx = borrow.as_ref()?;
                if ctx.pet_pressed {
                    Some((
                        ctx.pet_dragging,
                        ctx.pet_press_cursor,
                        ctx.pet_press_origin,
                        ctx.pet_size,
                        ctx.bubble_hwnd,
                        ctx.bubble_size,
                        ctx.hud_hwnd,
                        ctx.hud_size,
                        ctx.dock_hwnd,
                        ctx.dock_offset,
                        ctx.dpi,
                    ))
                } else {
                    None
                }
            });

            if let Some((
                was_dragging,
                orig_cur,
                orig_win,
                (pw, ph),
                bubble_hwnd,
                (bw, bh),
                hud_hwnd,
                (hw, hh),
                dock_hwnd,
                (dock_ox, dock_oy),
                dpi,
            )) = drag_state
            {
                let cur = cursor_position();
                let dx = cur.x - orig_cur.x;
                let dy = cur.y - orig_cur.y;
                if was_dragging || dx.abs() > 4 || dy.abs() > 4 {
                    let vrect = get_virtual_screen_rect();
                    let new_x = (orig_win.x + dx).clamp(vrect.left, (vrect.right - pw).max(vrect.left));
                    let new_y = (orig_win.y + dy).clamp(vrect.top, (vrect.bottom - ph).max(vrect.top));

                    let snap_opt = UI_CTX.with(|slot| {
                        let mut borrow = slot.borrow_mut();
                        let ctx = borrow.as_mut()?;
                        ctx.pet_dragging = true;
                        ctx.pet_pos = Some((new_x, new_y));
                        ctx.hud_pos = None;
                        ctx.state.lock().ok().map(|g| g.snapshot())
                    });

                    SetWindowPos(hwnd, HWND_TOPMOST, new_x, new_y, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE);

                    if let Some(snap) = snap_opt {
                        if !was_dragging {
                            // Immediately switch sprite to dangling drag pose
                            render_pet_window(&snap, dpi, new_x, new_y);
                        }
                        if snap.dialog_open {
                            let (hx, hy) = compute_dialog_pos(
                                &snap,
                                None,
                                Some((new_x, new_y, pw, ph)),
                                hw,
                                hh,
                                dpi,
                            );
                            SetWindowPos(
                                hud_hwnd,
                                HWND_TOPMOST,
                                hx,
                                hy,
                                0,
                                0,
                                SWP_NOSIZE | SWP_NOACTIVATE,
                            );
                            if snap.click_through {
                                SetWindowPos(
                                    dock_hwnd,
                                    HWND_TOPMOST,
                                    hx + dock_ox,
                                    hy + dock_oy,
                                    0,
                                    0,
                                    SWP_NOSIZE | SWP_NOACTIVATE,
                                );
                            }
                        } else if snap.speech_enabled && !snap.bubble_text.is_empty() {
                            let (bx, by, _, _) =
                                compute_bubble_pos(new_x, new_y, pw, ph, bw, bh, dpi);
                            SetWindowPos(
                                bubble_hwnd,
                                HWND_TOPMOST,
                                bx,
                                by,
                                0,
                                0,
                                SWP_NOSIZE | SWP_NOACTIVATE,
                            );
                        }
                    }
                }
                return 0;
            }

            let (need_track, hover_changed) = UI_CTX.with(|slot| {
                let mut borrow = slot.borrow_mut();
                let Some(ctx) = borrow.as_mut() else {
                    return (false, false);
                };
                let need_track = !ctx.pet_tracking_mouse;
                ctx.pet_tracking_mouse = true;
                let changed = !ctx.pet_hovered;
                ctx.pet_hovered = true;
                (need_track, changed)
            });

            if need_track {
                track_mouse_leave(hwnd);
            }
            if hover_changed {
                let info = UI_CTX.with(|slot| {
                    let borrow = slot.borrow();
                    let ctx = borrow.as_ref()?;
                    let snap = ctx.state.lock().ok()?.snapshot();
                    Some((snap, ctx.dpi, ctx.pet_pos, ctx.pet_size))
                });
                if let Some((snap, dpi, pet_pos, (pw, ph))) = info {
                    let (px, py) = pet_pos.unwrap_or_else(|| default_pet_pos(snap.corner, pw, ph, dpi));
                    render_pet_window(&snap, dpi, px, py);
                }
            }
            0
        }
        WM_MOUSELEAVE => {
            let changed = UI_CTX.with(|slot| {
                let mut borrow = slot.borrow_mut();
                let Some(ctx) = borrow.as_mut() else {
                    return false;
                };
                ctx.pet_tracking_mouse = false;
                let was = ctx.pet_hovered;
                ctx.pet_hovered = false;
                ctx.pet_hover_ticks = 0;
                was
            });
            if changed {
                let info = UI_CTX.with(|slot| {
                    let borrow = slot.borrow();
                    let ctx = borrow.as_ref()?;
                    let snap = ctx.state.lock().ok()?.snapshot();
                    Some((snap, ctx.dpi, ctx.pet_pos, ctx.pet_size))
                });
                if let Some((snap, dpi, pet_pos, (pw, ph))) = info {
                    let (px, py) = pet_pos.unwrap_or_else(|| default_pet_pos(snap.corner, pw, ph, dpi));
                    render_pet_window(&snap, dpi, px, py);
                }
            }
            0
        }
        WM_LBUTTONUP => {
            let (was_pressed, was_dragging) = UI_CTX.with(|slot| {
                let mut borrow = slot.borrow_mut();
                let Some(ctx) = borrow.as_mut() else {
                    return (false, false);
                };
                let p = ctx.pet_pressed;
                let d = ctx.pet_dragging;
                ctx.pet_pressed = false;
                ctx.pet_dragging = false;
                (p, d)
            });
            if was_pressed {
                ReleaseCapture();
            }
            if was_pressed && !was_dragging {
                // Clean click on mascot toggles the popup AegisHUD dialogue panel!
                UI_CTX.with(|slot| {
                    if let Some(ctx) = slot.borrow_mut().as_mut() {
                        if let Ok(mut guard) = ctx.state.lock() {
                            guard.dialog_open = !guard.dialog_open;
                            guard.greet_until_ms = now_epoch_ms().saturating_add(1100);
                            if guard.dialog_open {
                                guard.view = HudView::Monitor;
                                guard.collapsed = false;
                            }
                        }
                        ctx.hud_pos = None;
                        ctx.hovered_zone = HitZone::None;
                    }
                });
                sync_hud_window();
            } else if was_dragging {
                // Land gently and re-sync bubble / dialog anchor
                sync_hud_window();
            }
            0
        }
        WM_LBUTTONDBLCLK => {
            // Double-click mascot: playful reaction & speech bubble!
            UI_CTX.with(|slot| {
                if let Some(ctx) = slot.borrow_mut().as_mut() {
                    if let Ok(mut guard) = ctx.state.lock() {
                        guard.dialog_open = false;
                        guard.trigger_poke_reaction(None);
                    }
                }
            });
            sync_hud_window();
            0
        }
        WM_RBUTTONUP => {
            show_tray_menu();
            0
        }
        WM_CAPTURECHANGED => {
            let was_dragging = UI_CTX.with(|slot| {
                let mut borrow = slot.borrow_mut();
                let Some(ctx) = borrow.as_mut() else {
                    return false;
                };
                let d = ctx.pet_dragging;
                ctx.pet_pressed = false;
                ctx.pet_dragging = false;
                d
            });
            if was_dragging {
                sync_hud_window();
            }
            0
        }
        WM_CLOSE => {
            UI_CTX.with(|slot| {
                if let Some(ctx) = slot.borrow().as_ref() {
                    if let Ok(mut guard) = ctx.state.lock() {
                        guard.visible = false;
                    }
                }
            });
            sync_hud_window();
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
        WM_PAINT => {
            paint_glass_canvas(hwnd);
            0
        }
        WM_ERASEBKGND => 1,
        WM_MOUSEACTIVATE => MA_NOACTIVATE,
        WM_SETCURSOR => {
            if (l_param & 0xFFFF) == HTCLIENT {
                let zone = UI_CTX.with(|slot| {
                    slot.borrow()
                        .as_ref()
                        .map(|c| c.hovered_zone)
                        .unwrap_or(HitZone::None)
                });
                let cursor_id = if zone.is_interactive() {
                    IDC_HAND
                } else if matches!(zone, HitZone::HeaderDrag | HitZone::DragArea) {
                    IDC_SIZEALL
                } else {
                    IDC_ARROW
                };
                SetCursor(LoadCursorW(null_mut(), cursor_id));
                return 1;
            }
            DefWindowProcW(hwnd, msg, w_param, l_param)
        }
        WM_LBUTTONDOWN => {
            let (lx, ly) = lparam_xy(l_param);
            let mut rc = RECT::default();
            let cur = cursor_position();
            GetWindowRect(hwnd, &mut rc);

            let (capture_needed, hit_slider) = UI_CTX.with(|slot| {
                let mut borrow = slot.borrow_mut();
                let Some(ctx) = borrow.as_mut() else {
                    return (false, false);
                };
                let zone = ctx.hit_map.hit_test(lx, ly);
                match zone {
                    HitZone::OpacitySlider => {
                        ctx.sliding_opacity = true;
                        ctx.dragging = false;
                        ctx.pressed_zone = None;
                        (true, true)
                    }
                    z if z.is_interactive() => {
                        ctx.pressed_zone = Some(z);
                        ctx.dragging = false;
                        ctx.sliding_opacity = false;
                        (true, false)
                    }
                    HitZone::HeaderDrag | HitZone::DragArea => {
                        ctx.pressed_zone = None;
                        ctx.sliding_opacity = false;
                        ctx.dragging = true;
                        ctx.drag_cursor_origin = cur;
                        ctx.drag_window_origin = POINT {
                            x: rc.left,
                            y: rc.top,
                        };
                        (true, false)
                    }
                    _ => (false, false),
                }
            });

            if capture_needed {
                SetCapture(hwnd);
            }
            if hit_slider && update_opacity_from_client_x(lx) {
                sync_hud_window();
            }
            0
        }
        WM_MOUSEMOVE => {
            let (lx, ly) = lparam_xy(l_param);
            let mode = UI_CTX.with(|slot| {
                let borrow = slot.borrow();
                let ctx = borrow.as_ref()?;
                if ctx.sliding_opacity {
                    Some((true, None))
                } else if ctx.dragging {
                    Some((false, Some((ctx.drag_cursor_origin, ctx.drag_window_origin))))
                } else {
                    None
                }
            });

            if let Some((true, _)) = mode {
                if update_opacity_from_client_x(lx) {
                    sync_hud_window();
                }
                return 0;
            }
            if let Some((false, Some((orig_cur, orig_win)))) = mode {
                let cur = cursor_position();
                let new_x = orig_win.x + (cur.x - orig_cur.x);
                let new_y = orig_win.y + (cur.y - orig_cur.y);
                UI_CTX.with(|slot| {
                    if let Some(ctx) = slot.borrow_mut().as_mut() {
                        ctx.hud_pos = Some((new_x, new_y));
                    }
                });
                SetWindowPos(
                    hwnd,
                    HWND_TOPMOST,
                    new_x,
                    new_y,
                    0,
                    0,
                    SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOREDRAW,
                );
                return 0;
            }

            let (need_track, hover_changed) = UI_CTX.with(|slot| {
                let mut borrow = slot.borrow_mut();
                let Some(ctx) = borrow.as_mut() else {
                    return (false, false);
                };
                let need_track = !ctx.tracking_mouse;
                ctx.tracking_mouse = true;
                let new_zone = ctx.hit_map.hit_test(lx, ly);
                let old_zone = ctx.hovered_zone;
                let changed =
                    new_zone != old_zone && (old_zone.is_interactive() || new_zone.is_interactive());
                ctx.hovered_zone = new_zone;
                (need_track, changed)
            });

            if need_track {
                track_mouse_leave(hwnd);
            }
            if hover_changed {
                sync_hud_window();
            }
            0
        }
        WM_MOUSELEAVE => {
            let changed = UI_CTX.with(|slot| {
                let mut borrow = slot.borrow_mut();
                let Some(ctx) = borrow.as_mut() else {
                    return false;
                };
                ctx.tracking_mouse = false;
                let was_active = ctx.hovered_zone.is_interactive();
                ctx.hovered_zone = HitZone::None;
                was_active
            });
            if changed {
                sync_hud_window();
            }
            0
        }
        WM_LBUTTONUP => {
            let (lx, ly) = lparam_xy(l_param);
            let (had_capture, action) = UI_CTX.with(|slot| {
                let mut borrow = slot.borrow_mut();
                let Some(ctx) = borrow.as_mut() else {
                    return (false, None);
                };
                let was_dragging = ctx.dragging;
                let was_sliding = ctx.sliding_opacity;
                ctx.dragging = false;
                ctx.sliding_opacity = false;
                let pressed = ctx.pressed_zone.take();
                let captured = was_dragging || was_sliding || pressed.is_some();
                if was_dragging || was_sliding {
                    return (captured, None);
                }
                if let Some(z) = pressed {
                    if ctx.hit_map.hit_test(lx, ly) == z {
                        return (captured, Some(z));
                    }
                }
                (captured, None)
            });

            if had_capture {
                ReleaseCapture();
            }
            if let Some(zone) = action {
                handle_zone_click(zone);
            }
            0
        }
        WM_LBUTTONDBLCLK => {
            let (lx, ly) = lparam_xy(l_param);
            let on_header = UI_CTX.with(|slot| {
                slot.borrow()
                    .as_ref()
                    .map(|c| c.hit_map.hit_test(lx, ly) == HitZone::HeaderDrag)
                    .unwrap_or(false)
            });
            if on_header {
                handle_command(ID_MENU_TOGGLE_COLLAPSED);
            }
            0
        }
        WM_RBUTTONUP => {
            show_tray_menu();
            0
        }
        WM_MOUSEWHEEL => {
            let delta = ((w_param >> 16) as u16) as i16;
            let step: i32 = if delta >= 0 { 12 } else { -12 };
            let changed = UI_CTX.with(|slot| {
                let borrow = slot.borrow();
                let Some(ctx) = borrow.as_ref() else {
                    return false;
                };
                if let Ok(mut guard) = ctx.state.lock() {
                    let next =
                        (i32::from(guard.opacity) + step).clamp(i32::from(MIN_OPACITY), 255) as u8;
                    if next != guard.opacity {
                        guard.opacity = next;
                        return true;
                    }
                }
                false
            });
            if changed {
                sync_hud_window();
            }
            0
        }
        WM_CAPTURECHANGED => {
            UI_CTX.with(|slot| {
                if let Some(ctx) = slot.borrow_mut().as_mut() {
                    ctx.dragging = false;
                    ctx.sliding_opacity = false;
                    ctx.pressed_zone = None;
                }
            });
            0
        }
        WM_CLOSE => {
            UI_CTX.with(|slot| {
                if let Some(ctx) = slot.borrow().as_ref() {
                    if let Ok(mut guard) = ctx.state.lock() {
                        if guard.pet == "none" {
                            guard.visible = false;
                        } else {
                            guard.dialog_open = false;
                        }
                    }
                }
            });
            sync_hud_window();
            0
        }
        _ => DefWindowProcW(hwnd, msg, w_param, l_param),
    }
}

fn handle_zone_click(zone: HitZone) {
    match zone {
        HitZone::BtnSettings => handle_command(ID_MENU_OPEN_SETTINGS),
        HitZone::Page(view) => {
            UI_CTX.with(|slot| {
                if let Some(ctx) = slot.borrow_mut().as_mut() {
                    if let Ok(mut guard) = ctx.state.lock() {
                        guard.view = view;
                    }
                    ctx.hovered_zone = HitZone::None;
                }
            });
            sync_hud_window();
        }
        HitZone::Channel(game) => menu::choose_channel(game),
        HitZone::RefreshChannels => crate::desktop::request(crate::desktop::Action::Refresh),
        HitZone::CopyConfig => crate::desktop::request(crate::desktop::Action::Copy),
        HitZone::CopyGuide => crate::desktop::request(crate::desktop::Action::Guide),
        HitZone::OpenFolder => crate::desktop::request(crate::desktop::Action::Folder),
        HitZone::BtnBack => {
            UI_CTX.with(|slot| {
                if let Some(ctx) = slot.borrow_mut().as_mut() {
                    if let Ok(mut guard) = ctx.state.lock() {
                        guard.view = HudView::Monitor;
                    }
                    ctx.hovered_zone = HitZone::None;
                }
            });
            sync_hud_window();
        }
        HitZone::SwitchSpeech => {
            handle_command(ID_MENU_TOGGLE_SPEECH);
        }
        HitZone::BtnClickThrough | HitZone::SwitchClickThrough => {
            handle_command(ID_MENU_TOGGLE_CLICK_THROUGH);
        }
        HitZone::BtnHide => {
            UI_CTX.with(|slot| {
                if let Some(ctx) = slot.borrow_mut().as_mut() {
                    if let Ok(mut guard) = ctx.state.lock() {
                        if guard.pet == "none" {
                            guard.visible = false;
                        } else {
                            guard.dialog_open = false;
                        }
                    }
                    ctx.hovered_zone = HitZone::None;
                    ctx.dock_hovered_zone = HitZone::None;
                }
            });
            sync_hud_window();
        }
        HitZone::BtnDailyLaunch => {
            let unconfigured = UI_CTX.with(|slot| {
                let borrow = slot.borrow();
                let ctx = borrow.as_ref()?;
                let state = ctx.state.lock().ok()?;
                Some(state.presets.is_empty())
            });
            if unconfigured == Some(true) && crate::desktop::status().is_some() {
                handle_command(ID_MENU_SETUP_DAILY);
            } else {
                handle_command(ID_MENU_DAILY_LAUNCH);
            }
        }
        HitZone::BtnClearCards => handle_command(ID_MENU_CLEAR_CARDS),
        HitZone::BtnStopRun(id) => {
            // WM_LBUTTONUP must match the exact run captured on WM_LBUTTONDOWN.
            // Never send this through a generic agent command or stop a whole queue.
            let Some(dir) = crate::run_feed::directory() else { return };
            if let Err(err) = crate::run_feed::request_stop(&dir, id, now_epoch_ms()) {
                show_error_dialog(&format!("不能提交停止请求，请检查活动状态。\n{err}"));
            }
        }
        HitZone::AgentTab(idx) => {
            UI_CTX.with(|slot| {
                if let Some(ctx) = slot.borrow().as_ref() {
                    if let Some(name) = ctx.agent_tab_names.get(idx).cloned() {
                        if let Ok(mut guard) = ctx.state.lock() {
                            guard.selected_agent = Some(name);
                        }
                    }
                }
            });
            sync_hud_window();
        }
        HitZone::BtnAutoTheme => {
            UI_CTX.with(|slot| {
                if let Some(ctx) = slot.borrow().as_ref() {
                    if let Ok(mut guard) = ctx.state.lock() {
                        guard.auto_theme = !guard.auto_theme;
                        if guard.auto_theme {
                            guard.sync_theme_to_active_pet();
                        }
                    }
                }
            });
            sync_hud_window();
        }
        HitZone::ThemeCard(tid) => {
            UI_CTX.with(|slot| {
                if let Some(ctx) = slot.borrow().as_ref() {
                    if let Ok(mut guard) = ctx.state.lock() {
                        guard.theme = tid;
                        guard.auto_theme = false;
                    }
                }
            });
            sync_hud_window();
        }
        HitZone::PetOption(idx) => {
            UI_CTX.with(|slot| {
                if let Some(ctx) = slot.borrow_mut().as_mut() {
                    if let Some(pet_id) = ctx.pet_option_ids.get(idx).cloned() {
                        if let Ok(mut guard) = ctx.state.lock() {
                            guard.pet = pet_id;
                            if guard.pet == "none" {
                                guard.dialog_open = true;
                            } else {
                                if guard.auto_theme {
                                    guard.sync_theme_to_active_pet();
                                }
                                let name = guard.active_pet_display_name().to_string();
                                guard.trigger_poke_reaction(Some(&format!(
                                    "{name} 报到！点我可以展开或收起面板～"
                                )));
                            }
                        }
                        ctx.hud_pos = None;
                    }
                }
            });
            sync_hud_window();
        }
        HitZone::BtnResetPrefs => {
            UI_CTX.with(|slot| {
                if let Some(ctx) = slot.borrow_mut().as_mut() {
                    if let Ok(mut guard) = ctx.state.lock() {
                        guard.reset_defaults();
                    }
                    ctx.pet_pos = None;
                    ctx.hud_pos = None;
                }
            });
            sync_hud_window();
        }
        HitZone::BtnSavePrefs => {
            UI_CTX.with(|slot| {
                if let Some(ctx) = slot.borrow().as_ref() {
                    if let Ok(mut guard) = ctx.state.lock() {
                        if let Err(err) = guard.save_prefs() {
                            guard.push_log("异常", &err, LogTone::Error);
                        }
                    }
                }
            });
            sync_hud_window();
        }
        _ => {}
    }
}

unsafe extern "system" fn dock_wnd_proc(
    hwnd: HWND,
    msg: u32,
    w_param: usize,
    l_param: isize,
) -> isize {
    match msg {
        WM_ERASEBKGND => 1,
        WM_MOUSEACTIVATE => MA_NOACTIVATE,
        WM_SETCURSOR => {
            if (l_param & 0xFFFF) == HTCLIENT {
                let zone = UI_CTX.with(|slot| {
                    slot.borrow()
                        .as_ref()
                        .map(|c| c.dock_hovered_zone)
                        .unwrap_or(HitZone::None)
                });
                let cursor_id = if zone.is_interactive() {
                    IDC_HAND
                } else if matches!(zone, HitZone::HeaderDrag | HitZone::DragArea) {
                    IDC_SIZEALL
                } else {
                    IDC_ARROW
                };
                SetCursor(LoadCursorW(null_mut(), cursor_id));
                return 1;
            }
            DefWindowProcW(hwnd, msg, w_param, l_param)
        }
        WM_LBUTTONDOWN => {
            let (lx, ly) = lparam_xy(l_param);
            let cur = cursor_position();
            let hud_hwnd = UI_CTX.with(|slot| slot.borrow().as_ref().map(|c| c.hud_hwnd));
            let mut hud_rc = RECT::default();
            if let Some(hh) = hud_hwnd {
                GetWindowRect(hh, &mut hud_rc);
            }

            let capture_needed = UI_CTX.with(|slot| {
                let mut borrow = slot.borrow_mut();
                let Some(ctx) = borrow.as_mut() else {
                    return false;
                };
                let zone = ctx.dock_hit_map.hit_test(lx, ly);
                if zone.is_interactive() {
                    ctx.dock_pressed_zone = Some(zone);
                    ctx.dock_dragging = false;
                    true
                } else if matches!(zone, HitZone::HeaderDrag | HitZone::DragArea) {
                    ctx.dock_pressed_zone = None;
                    ctx.dock_dragging = true;
                    ctx.drag_cursor_origin = cur;
                    ctx.drag_window_origin = POINT {
                        x: hud_rc.left,
                        y: hud_rc.top,
                    };
                    true
                } else {
                    false
                }
            });

            if capture_needed {
                SetCapture(hwnd);
            }
            0
        }
        WM_MOUSEMOVE => {
            let (lx, ly) = lparam_xy(l_param);
            let drag_info = UI_CTX.with(|slot| {
                let borrow = slot.borrow();
                let ctx = borrow.as_ref()?;
                if ctx.dock_dragging {
                    Some((
                        ctx.hud_hwnd,
                        ctx.dock_offset,
                        ctx.drag_cursor_origin,
                        ctx.drag_window_origin,
                    ))
                } else {
                    None
                }
            });

            if let Some((hud_hwnd, (off_x, off_y), orig_cur, orig_hud)) = drag_info {
                let cur = cursor_position();
                let new_hud_x = orig_hud.x + (cur.x - orig_cur.x);
                let new_hud_y = orig_hud.y + (cur.y - orig_cur.y);
                UI_CTX.with(|slot| {
                    if let Some(ctx) = slot.borrow_mut().as_mut() {
                        ctx.hud_pos = Some((new_hud_x, new_hud_y));
                    }
                });
                SetWindowPos(
                    hud_hwnd,
                    HWND_TOPMOST,
                    new_hud_x,
                    new_hud_y,
                    0,
                    0,
                    SWP_NOSIZE | SWP_NOACTIVATE,
                );
                SetWindowPos(
                    hwnd,
                    HWND_TOPMOST,
                    new_hud_x + off_x,
                    new_hud_y + off_y,
                    0,
                    0,
                    SWP_NOSIZE | SWP_NOACTIVATE,
                );
                return 0;
            }

            let (need_track, hover_changed) = UI_CTX.with(|slot| {
                let mut borrow = slot.borrow_mut();
                let Some(ctx) = borrow.as_mut() else {
                    return (false, false);
                };
                let need_track = !ctx.dock_tracking_mouse;
                ctx.dock_tracking_mouse = true;
                let new_zone = ctx.dock_hit_map.hit_test(lx, ly);
                let old_zone = ctx.dock_hovered_zone;
                let changed =
                    new_zone != old_zone && (old_zone.is_interactive() || new_zone.is_interactive());
                ctx.dock_hovered_zone = new_zone;
                (need_track, changed)
            });

            if need_track {
                track_mouse_leave(hwnd);
            }
            if hover_changed {
                render_dock_only();
            }
            0
        }
        WM_MOUSELEAVE => {
            let changed = UI_CTX.with(|slot| {
                let mut borrow = slot.borrow_mut();
                let Some(ctx) = borrow.as_mut() else {
                    return false;
                };
                ctx.dock_tracking_mouse = false;
                let was_active = ctx.dock_hovered_zone.is_interactive();
                ctx.dock_hovered_zone = HitZone::None;
                was_active
            });
            if changed {
                render_dock_only();
            }
            0
        }
        WM_LBUTTONUP => {
            let (lx, ly) = lparam_xy(l_param);
            let (had_capture, action) = UI_CTX.with(|slot| {
                let mut borrow = slot.borrow_mut();
                let Some(ctx) = borrow.as_mut() else {
                    return (false, None);
                };
                let was_dragging = ctx.dock_dragging;
                ctx.dock_dragging = false;
                let pressed = ctx.dock_pressed_zone.take();
                let captured = was_dragging || pressed.is_some();
                if was_dragging {
                    return (captured, None);
                }
                if let Some(z) = pressed {
                    if ctx.dock_hit_map.hit_test(lx, ly) == z {
                        return (captured, Some(z));
                    }
                }
                (captured, None)
            });
            if had_capture {
                ReleaseCapture();
            }
            if let Some(zone) = action {
                handle_zone_click(zone);
            }
            0
        }
        WM_LBUTTONDBLCLK => {
            let (lx, ly) = lparam_xy(l_param);
            let on_grip = UI_CTX.with(|slot| {
                slot.borrow()
                    .as_ref()
                    .map(|c| c.dock_hit_map.hit_test(lx, ly) == HitZone::HeaderDrag)
                    .unwrap_or(false)
            });
            if on_grip {
                handle_command(ID_MENU_TOGGLE_COLLAPSED);
            }
            0
        }
        WM_RBUTTONUP => {
            show_tray_menu();
            0
        }
        WM_MOUSEWHEEL => {
            let delta = ((w_param >> 16) as u16) as i16;
            let step: i32 = if delta >= 0 { 12 } else { -12 };
            let changed = UI_CTX.with(|slot| {
                let borrow = slot.borrow();
                let Some(ctx) = borrow.as_ref() else {
                    return false;
                };
                if let Ok(mut guard) = ctx.state.lock() {
                    let next =
                        (i32::from(guard.opacity) + step).clamp(i32::from(MIN_OPACITY), 255) as u8;
                    if next != guard.opacity {
                        guard.opacity = next;
                        return true;
                    }
                }
                false
            });
            if changed {
                sync_hud_window();
            }
            0
        }
        WM_CAPTURECHANGED => {
            UI_CTX.with(|slot| {
                if let Some(ctx) = slot.borrow_mut().as_mut() {
                    ctx.dock_dragging = false;
                    ctx.dock_pressed_zone = None;
                }
            });
            0
        }
        WM_CLOSE => {
            UI_CTX.with(|slot| {
                if let Some(ctx) = slot.borrow().as_ref() {
                    if let Ok(mut guard) = ctx.state.lock() {
                        if guard.pet == "none" {
                            guard.visible = false;
                        } else {
                            guard.dialog_open = false;
                        }
                    }
                }
            });
            sync_hud_window();
            0
        }
        _ => DefWindowProcW(hwnd, msg, w_param, l_param),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_app_ico_decodes_and_creates_hicon() {
        let frame_32 = select_ico_frame(APP_ICO_BYTES, 32).expect("32px icon frame");
        let frame_48 = select_ico_frame(APP_ICO_BYTES, 48).expect("48px icon frame");
        let frame_256 = select_ico_frame(APP_ICO_BYTES, 256).expect("256px icon frame");
        assert!(frame_32.starts_with(b"\x89PNG"));
        assert!(frame_48.starts_with(b"\x89PNG"));
        assert!(frame_256.starts_with(b"\x89PNG"));
        assert_ne!(frame_32.len(), frame_256.len());

        let (hicon, owned) = load_app_icon(null_mut(), 32).expect("create runtime HICON");
        assert!(!hicon.is_null());
        assert!(owned);
        unsafe {
            DestroyIcon(hicon);
        }
    }

    #[test]
    #[ignore = "requires the private trial model directory"]
    fn trial_models_render_layers() {
        let _session = GdiplusSession::start().unwrap();
        let root = std::env::var_os("SML_TEST_PETS").unwrap();
        for name in ["HuGanJiang", "DaFeiYu"] {
            let dir = Path::new(&root).join(name);
            let mut model = crate::pet::load_pet_pack(&dir, name).unwrap().puppet.unwrap();
            let cache = CachedPuppet::load(&dir, &model);
            let render = |model: &PuppetModel, tick| {
                let mut frame = Canvas::new(176, 176);
                assert!(GpSurface::attach(&mut frame).unwrap().draw_coopanion_puppet(
                    model, &cache, 176.0, 176.0, PetActivity::Running, tick, tick,
                    false, (0.0, 0.0), 1.0, &mut PuppetPose::default(),
                ));
                frame.pixels
            };
            let full = render(&model, 5);
            assert!(full.iter().filter(|&&pixel| pixel != 0).count() > 1000);
            assert!(full != render(&model, 18), "{name}: motion");
            model.feat.sprites.clear();
            model.feat.eyes.clear();
            let base = render(&model, 5);
            assert!(full != base, "{name}: facial features");
            model.parts.retain(|part| part.id != "tail");
            assert!(base != render(&model, 5), "{name}: tail");
        }
    }
}
