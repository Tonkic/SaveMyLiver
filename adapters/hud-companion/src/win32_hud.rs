#![cfg(windows)]

use crate::canvas::{Canvas, RectF, Rgba};
use crate::state::{
    execute_prepared_launch, AgentCard, AgentStatus, Corner, HudSnapshot, PreparedLaunch,
    SharedState, UiNotifier, MIN_OPACITY,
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
const SWP_NOACTIVATE: u32 = 0x0010;
const SWP_FRAMECHANGED: u32 = 0x0020;

const ULW_ALPHA: u32 = 0x0000_0002;
const AC_SRC_OVER: u8 = 0x00;
const AC_SRC_ALPHA: u8 = 0x01;
const WDA_EXCLUDEFROMCAPTURE: u32 = 0x0000_0011;

const SPI_GETWORKAREA: u32 = 0x0030;
const SM_XVIRTUALSCREEN: i32 = 76;
const SM_YVIRTUALSCREEN: i32 = 77;
const SM_CXVIRTUALSCREEN: i32 = 78;
const SM_CYVIRTUALSCREEN: i32 = 79;

const WM_NULL: u32 = 0x0000;
const WM_DESTROY: u32 = 0x0002;
const WM_CLOSE: u32 = 0x0010;
const WM_ERASEBKGND: u32 = 0x0014;
const WM_SETCURSOR: u32 = 0x0020;
const WM_MOUSEACTIVATE: u32 = 0x0021;
const WM_CONTEXTMENU: u32 = 0x007B;
const WM_COMMAND: u32 = 0x0111;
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

const HTCLIENT: isize = 1;
const MA_NOACTIVATE: isize = 3;
const TME_LEAVE: u32 = 0x0000_0002;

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
const ID_MENU_CYCLE_CORNER: usize = 1004;
const ID_MENU_CLEAR_CARDS: usize = 1005;
const ID_MENU_RELOAD_CONFIG: usize = 1006;
const ID_MENU_EXIT: usize = 1009;
const ID_MENU_PRESET_BASE: usize = 2000;

fn status_accent(status: AgentStatus) -> (Rgba, Rgba) {
    match status {
        AgentStatus::Running => (Rgba::new(56, 189, 248, 255), Rgba::new(125, 211, 252, 255)),
        AgentStatus::Thinking => (Rgba::new(167, 139, 250, 255), Rgba::new(196, 181, 253, 255)),
        AgentStatus::Waiting => (Rgba::new(251, 191, 36, 255), Rgba::new(253, 224, 71, 255)),
        AgentStatus::Done => (Rgba::new(52, 211, 153, 255), Rgba::new(110, 231, 183, 255)),
        AgentStatus::Error => (Rgba::new(251, 113, 133, 255), Rgba::new(253, 164, 175, 255)),
        AgentStatus::Idle => (Rgba::new(148, 163, 184, 255), Rgba::new(203, 213, 225, 255)),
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
    fn GetDeviceCaps(hdc: HDC, index: i32) -> i32;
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
    fn GdipDisposeImage(image: *mut c_void) -> i32;
    fn GdipGetImageGraphicsContext(image: *mut c_void, graphics: *mut *mut c_void) -> i32;
    fn GdipDeleteGraphics(graphics: *mut c_void) -> i32;
    fn GdipSetTextRenderingHint(graphics: *mut c_void, mode: i32) -> i32;
    fn GdipSetSmoothingMode(graphics: *mut c_void, mode: i32) -> i32;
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
    BtnClickThrough,
    BtnCollapse,
    BtnHide,
}

impl HitZone {
    fn is_button(self) -> bool {
        matches!(
            self,
            HitZone::BtnClickThrough | HitZone::BtnCollapse | HitZone::BtnHide
        )
    }
}

#[derive(Clone, Copy)]
struct LayoutZones {
    panel: RectF,
    header: RectF,
    btn_click_through: RectF,
    btn_collapse: RectF,
    btn_hide: RectF,
}

impl Default for LayoutZones {
    fn default() -> Self {
        let z = RectF::new(0.0, 0.0, 0.0, 0.0);
        Self {
            panel: z,
            header: z,
            btn_click_through: z,
            btn_collapse: z,
            btn_hide: z,
        }
    }
}

impl LayoutZones {
    fn hit_test(self, x: f32, y: f32) -> HitZone {
        if self.btn_hide.contains(x, y) {
            HitZone::BtnHide
        } else if self.btn_collapse.contains(x, y) {
            HitZone::BtnCollapse
        } else if self.btn_click_through.contains(x, y) {
            HitZone::BtnClickThrough
        } else if self.header.contains(x, y) {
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
    family: *mut c_void,
    header: *mut c_void,
    title: *mut c_void,
    body: *mut c_void,
    badge: *mut c_void,
    small: *mut c_void,
    fmt_wrap: *mut c_void,
    fmt_single_left: *mut c_void,
    fmt_single_center: *mut c_void,
    fmt_single_right: *mut c_void,
}

impl GpFontSet {
    fn new(dpi: i32) -> Option<Self> {
        let scale_f = (dpi as f32) / 96.0;
        unsafe {
            let mut family: *mut c_void = null_mut();
            let face = to_wide("Microsoft YaHei UI");
            if GdipCreateFontFamilyFromName(face.as_ptr(), null_mut(), &mut family) != 0
                || family.is_null()
            {
                let fallback = to_wide("Segoe UI");
                if GdipCreateFontFamilyFromName(fallback.as_ptr(), null_mut(), &mut family) != 0
                    || family.is_null()
                {
                    GdipGetGenericFontFamilySansSerif(&mut family);
                }
            }
            if family.is_null() {
                return None;
            }

            let make_font = |px: f32, style: i32| -> *mut c_void {
                let mut f: *mut c_void = null_mut();
                GdipCreateFont(family, px * scale_f, style, UNIT_PIXEL, &mut f);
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
                family,
                header: make_font(13.5, FONT_STYLE_BOLD),
                title: make_font(13.0, FONT_STYLE_BOLD),
                body: make_font(12.0, FONT_STYLE_REGULAR),
                badge: make_font(10.5, FONT_STYLE_BOLD),
                small: make_font(11.0, FONT_STYLE_REGULAR),
                fmt_wrap: make_fmt(0, STRING_ALIGNMENT_NEAR, STRING_ALIGNMENT_NEAR, STRING_TRIMMING_WORD),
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
            for ptr in [self.header, self.title, self.body, self.badge, self.small] {
                if !ptr.is_null() {
                    GdipDeleteFont(ptr);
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
            if !self.family.is_null() {
                GdipDeleteFontFamily(self.family);
            }
        }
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
            let status = GdipCreateBitmapFromScan0(
                canvas.width,
                canvas.height,
                stride,
                PIXEL_FORMAT_32BPP_PARGB,
                canvas.pixels.as_mut_ptr().cast::<u8>(),
                &mut bitmap,
            );
            if status != 0 || bitmap.is_null() {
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
            height: 2000.0,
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
            width: 1000.0,
            height: 60.0,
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
        bounds.width.ceil()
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
    hud_hwnd: HWND,
    tray_icon: HICON,
    owns_tray_icon: bool,
    taskbar_created_msg: u32,
    last_corner: Corner,
    dragged_pos: Option<(i32, i32)>,
    preset_menu_names: Vec<String>,
    dpi: i32,
    zones: LayoutZones,
    hovered_zone: HitZone,
    pressed_zone: Option<HitZone>,
    tracking_mouse: bool,
    dragging: bool,
    drag_cursor_origin: POINT,
    drag_window_origin: POINT,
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
    let hud_class = to_wide("SaveMyLiverHudOverlayClass");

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

        let start_click_through = state.lock().map(|s| s.click_through).unwrap_or(false);
        let mut hud_ex_style = WS_EX_TOPMOST | WS_EX_LAYERED | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW;
        if start_click_through {
            hud_ex_style |= WS_EX_TRANSPARENT;
        }
        let hud_title = to_wide("SaveMyLiver HUD");
        let hud_hwnd = CreateWindowExW(
            hud_ex_style,
            hud_class.as_ptr(),
            hud_title.as_ptr(),
            WS_POPUP,
            0,
            0,
            408,
            128,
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

        let taskbar_created_msg = RegisterWindowMessageW(to_wide("TaskbarCreated").as_ptr());
        let dpi = query_system_dpi(hud_hwnd);
        let tray_icon_px = si(32, dpi).clamp(32, 64);
        let (tray_icon, owns_tray_icon) = load_app_icon(h_instance, tray_icon_px)
            .unwrap_or_else(|| (LoadIconW(null_mut(), IDI_APPLICATION), false));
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
                zones: LayoutZones::default(),
                hovered_zone: HitZone::None,
                pressed_zone: None,
                tracking_mouse: false,
                dragging: false,
                drag_cursor_origin: POINT::default(),
                drag_window_origin: POINT::default(),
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
            to_wide("鼠标穿透（勾选后不拦截游戏点击）").as_ptr(),
        );

        let col_flags = MF_STRING | if snap.collapsed { MF_CHECKED } else { 0 };
        AppendMenuW(
            menu,
            col_flags,
            ID_MENU_TOGGLE_COLLAPSED,
            to_wide("折叠为精简状态胶囊").as_ptr(),
        );

        let corner_text = format!("重置停靠角落（当前：{}）", snap.corner.label_zh());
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

        let pct = ((f32::from(snap.opacity) / 255.0) * 100.0).round() as u32;
        let mcp_info = format!("MCP {} · 透明度 {pct}%", snap.listen_url);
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
    let mut pending_launch: Option<(String, SharedState, isize, Result<PreparedLaunch, String>)> =
        None;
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
                ctx.hovered_zone = HitZone::None;
                ctx.pressed_zone = None;
            }
            ID_MENU_TOGGLE_COLLAPSED => {
                if let Ok(mut guard) = ctx.state.lock() {
                    guard.collapsed = !guard.collapsed;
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
                    pending_launch = Some((
                        name,
                        Arc::clone(&ctx.state),
                        ctx.tray_hwnd as isize,
                        prepared,
                    ));
                }
            }
            _ => {}
        }
    });

    if let Some((name, state, tray_hwnd_raw, prepared)) = pending_launch {
        std::thread::spawn(move || {
            let res = prepared.and_then(|prep| execute_prepared_launch(prep, false));
            if let Ok(mut guard) = state.lock() {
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
            if tray_hwnd_raw != 0 {
                unsafe {
                    PostMessageW(tray_hwnd_raw as HWND, WM_APP_REFRESH, 0, 0);
                }
            }
        });
    }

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

fn handle_tray_left_click() {
    UI_CTX.with(|slot| {
        let mut borrow = slot.borrow_mut();
        let Some(ctx) = borrow.as_mut() else {
            return;
        };
        if let Ok(mut guard) = ctx.state.lock() {
            if !guard.visible {
                guard.visible = true;
            } else if guard.click_through {
                // One click on the tray icon unlocks click-through so the user can drag immediately.
                guard.click_through = false;
            } else {
                guard.visible = false;
            }
        }
        ctx.hovered_zone = HitZone::None;
    });
    sync_hud_window();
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
        Some((hud_hwnd, snap, dpi, ctx.dragged_pos, ctx.hovered_zone))
    });

    let Some((hud_hwnd, snap, dpi, dragged_pos, hovered_zone)) = prepared else {
        return;
    };

    unsafe {
        let mut ex_style = GetWindowLongPtrW(hud_hwnd, GWL_EXSTYLE) as u32;
        ex_style |= WS_EX_TOPMOST | WS_EX_LAYERED | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW;
        if snap.click_through {
            ex_style |= WS_EX_TRANSPARENT;
        } else {
            ex_style &= !WS_EX_TRANSPARENT;
        }
        SetWindowLongPtrW(hud_hwnd, GWL_EXSTYLE, ex_style as isize);

        if !snap.visible {
            ShowWindow(hud_hwnd, SW_HIDE);
            return;
        }
    }

    let Some((canvas, zones)) = render_hud_canvas(&snap, dpi, hovered_zone) else {
        return;
    };

    UI_CTX.with(|slot| {
        if let Some(ctx) = slot.borrow_mut().as_mut() {
            ctx.zones = zones;
        }
    });

    let win_w = canvas.width;
    let win_h = canvas.height;
    let shadow_pad = si(12, dpi);
    let work_area = get_work_area();
    let margin = si(16, dpi);

    let (x, y) = if let Some((dx, dy)) = dragged_pos {
        let vrect = get_virtual_screen_rect();
        let max_x = (vrect.right - win_w).max(vrect.left);
        let max_y = (vrect.bottom - win_h).max(vrect.top);
        (dx.clamp(vrect.left, max_x), dy.clamp(vrect.top, max_y))
    } else {
        match snap.corner {
            Corner::TopRight => (
                (work_area.right - win_w - margin + shadow_pad).max(work_area.left),
                (work_area.top + margin - shadow_pad).max(work_area.top),
            ),
            Corner::BottomRight => (
                (work_area.right - win_w - margin + shadow_pad).max(work_area.left),
                (work_area.bottom - win_h - margin + shadow_pad).max(work_area.top),
            ),
            Corner::TopLeft => (
                (work_area.left + margin - shadow_pad).max(work_area.left),
                (work_area.top + margin - shadow_pad).max(work_area.top),
            ),
            Corner::BottomLeft => (
                (work_area.left + margin - shadow_pad).max(work_area.left),
                (work_area.bottom - win_h - margin + shadow_pad).max(work_area.top),
            ),
        }
    };

    present_layered_canvas(hud_hwnd, &canvas, x, y);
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

struct MeasuredCard {
    height: f32,
    title_h: f32,
    thought_h: f32,
    next_h: f32,
    badge_w: f32,
    badge_text: String,
}

fn measure_card(
    surf: &GpSurface,
    fonts: &GpFontSet,
    card: &AgentCard,
    card_w: f32,
    dpi: i32,
) -> MeasuredCard {
    let pad_x = sf(14.0, dpi);
    let pad_y = sf(11.0, dpi);
    let accent_offset = sf(10.0, dpi);
    let text_w = (card_w - accent_offset - pad_x * 2.0).max(80.0);
    let gap = sf(5.0, dpi);
    let top_row_h = sf(22.0, dpi);

    let badge_text = match card.progress {
        Some(p) => format!("{} · {p}%", card.status.label_zh()),
        None => card.status.label_zh().to_string(),
    };
    let badge_w =
        (surf.measure_single_width(fonts.badge, fonts.fmt_single_center, &badge_text) + sf(22.0, dpi))
            .clamp(sf(56.0, dpi), sf(130.0, dpi));

    let mut h = pad_y * 2.0 + top_row_h;
    let title_h = if !card.title.is_empty() {
        let th = surf.measure_wrapped(fonts.title, fonts.fmt_wrap, &card.title, text_w);
        h += gap + th;
        th
    } else {
        0.0
    };
    let thought_h = if !card.thought.is_empty() {
        let line = format!("思考 · {}", card.thought);
        let th = surf.measure_wrapped(fonts.body, fonts.fmt_wrap, &line, text_w);
        h += gap + th;
        th
    } else {
        0.0
    };
    let next_h = if !card.next_action.is_empty() {
        let line = format!("下一步 · {}", card.next_action);
        let th = surf.measure_wrapped(fonts.body, fonts.fmt_wrap, &line, text_w);
        h += gap + th;
        th
    } else {
        0.0
    };
    if card.progress.is_some() {
        h += sf(13.0, dpi);
    }

    MeasuredCard {
        height: h.ceil(),
        title_h,
        thought_h,
        next_h,
        badge_w,
        badge_text,
    }
}

fn render_hud_canvas(
    snap: &HudSnapshot,
    dpi: i32,
    hovered_zone: HitZone,
) -> Option<(Canvas, LayoutZones)> {
    let fonts = GpFontSet::new(dpi)?;

    let shadow_pad = sf(12.0, dpi);
    let panel_w = sf(if snap.collapsed { 336.0 } else { 392.0 }, dpi);
    let header_h = sf(44.0, dpi);
    let outer_pad = sf(12.0, dpi);
    let card_gap = sf(9.0, dpi);
    let card_w = panel_w - outer_pad * 2.0;

    // Step 1: measure exact content height using a 1x1 scratch GDI+ surface
    let mut scratch = Canvas::new(1, 1);
    let work_area = get_work_area();
    let max_panel_h = (((work_area.bottom - work_area.top).max(300) as f32) * 0.72).max(160.0);

    let (panel_h, measured_cards, visible_count) = {
        let surf = GpSurface::attach(&mut scratch)?;
        if snap.collapsed {
            (header_h, Vec::new(), 0usize)
        } else if snap.cards.is_empty() {
            (header_h + sf(88.0, dpi), Vec::new(), 0usize)
        } else {
            let mut h = header_h + outer_pad;
            let mut measured = Vec::new();
            let mut shown = 0usize;
            for card in snap.cards.iter().take(6) {
                let m = measure_card(&surf, &fonts, card, card_w, dpi);
                let next_h = h + m.height + if shown > 0 { card_gap } else { 0.0 };
                if shown > 0 && next_h + outer_pad > max_panel_h {
                    break;
                }
                h = next_h;
                measured.push(m);
                shown += 1;
            }
            if snap.cards.len() > shown {
                h += sf(24.0, dpi);
            }
            h += outer_pad;
            (h.min(max_panel_h), measured, shown)
        }
    };

    let win_w = (panel_w + shadow_pad * 2.0).ceil() as i32;
    let win_h = (panel_h + shadow_pad * 2.0).ceil() as i32;
    let mut canvas = Canvas::new(win_w, win_h);

    let alpha_scale = (f32::from(snap.opacity) / 255.0).clamp(0.32, 1.0);
    let text_alpha = ((f32::from(snap.opacity) * 0.25) + 195.0).clamp(195.0, 255.0) as u8;

    let panel = RectF::new(shadow_pad, shadow_pad, panel_w, panel_h);
    let panel_radius = sf(if snap.collapsed { 22.0 } else { 15.0 }, dpi);

    // Soft floating drop shadow
    canvas.draw_drop_shadow(
        panel,
        panel_radius,
        sf(11.0, dpi),
        sf(3.0, dpi),
        (135.0 * alpha_scale) as u8,
    );

    // Deep obsidian translucent glass base gradient
    canvas.fill_round_rect_gradient(
        panel,
        panel_radius,
        Rgba::new(13, 19, 32, 232).with_alpha_scale(alpha_scale),
        Rgba::new(20, 28, 46, 242).with_alpha_scale(alpha_scale),
    );

    // Subtle ambient cyan & violet aurora glass sheen
    let primary_glow = if snap.cards.iter().any(|c| c.status == AgentStatus::Error) {
        Rgba::new(251, 113, 133, 38)
    } else if !snap.cards.is_empty() {
        Rgba::new(56, 189, 248, 42)
    } else {
        Rgba::new(99, 102, 241, 34)
    };
    canvas.fill_radial_glow_clipped(
        panel,
        panel_radius,
        panel.x + sf(68.0, dpi),
        panel.y + sf(14.0, dpi),
        sf(160.0, dpi),
        primary_glow.with_alpha_scale(alpha_scale),
    );
    canvas.fill_radial_glow_clipped(
        panel,
        panel_radius,
        panel.x + panel.w - sf(56.0, dpi),
        panel.y + sf(16.0, dpi),
        sf(120.0, dpi),
        Rgba::new(139, 92, 246, 24).with_alpha_scale(alpha_scale),
    );

    // Crisp 1px frosted glass border + subtle top specular highlight
    canvas.stroke_round_rect(
        panel,
        panel_radius,
        sf(1.0, dpi),
        Rgba::new(203, 219, 245, 44).with_alpha_scale(alpha_scale.max(0.55)),
    );
    canvas.draw_line_aa(
        panel.x + panel_radius,
        panel.y + sf(1.0, dpi),
        panel.x + panel.w - panel_radius,
        panel.y + sf(1.0, dpi),
        sf(1.0, dpi),
        Rgba::new(255, 255, 255, 36).with_alpha_scale(alpha_scale.max(0.55)),
    );

    // Header interactive zones
    let btn_size = sf(24.0, dpi);
    let btn_gap = sf(6.0, dpi);
    let btn_y = panel.y + (header_h - btn_size) * 0.5;
    let right_edge = panel.x + panel.w - outer_pad;

    let btn_hide = RectF::new(right_edge - btn_size, btn_y, btn_size, btn_size);
    let btn_collapse = RectF::new(btn_hide.x - btn_gap - btn_size, btn_y, btn_size, btn_size);
    let btn_click_through = RectF::new(
        btn_collapse.x - btn_gap - btn_size,
        btn_y,
        btn_size,
        btn_size,
    );
    let header_rect = RectF::new(panel.x, panel.y, panel.w, header_h);

    let zones = LayoutZones {
        panel,
        header: header_rect,
        btn_click_through,
        btn_collapse,
        btn_hide,
    };

    // Drag grip dots (6 subtle dots when draggable)
    let mut cursor_x = panel.x + outer_pad;
    if !snap.click_through {
        let grip_col = Rgba::new(148, 163, 184, 120);
        let dot_r = sf(1.2, dpi);
        let base_y = panel.y + header_h * 0.5 - sf(5.0, dpi);
        for row in 0..3 {
            for col in 0..2 {
                canvas.fill_circle(
                    cursor_x + (col as f32) * sf(4.2, dpi) + sf(1.5, dpi),
                    base_y + (row as f32) * sf(5.0, dpi),
                    dot_r,
                    grip_col,
                );
            }
        }
        cursor_x += sf(14.0, dpi);
    }

    // Glowing live status circle
    let (dot_color, _) = if snap.cards.is_empty() {
        (Rgba::new(56, 189, 248, 255), Rgba::new(125, 211, 252, 255))
    } else if snap.cards.iter().any(|c| c.status == AgentStatus::Error) {
        status_accent(AgentStatus::Error)
    } else if snap.cards.iter().all(|c| c.status == AgentStatus::Done) {
        status_accent(AgentStatus::Done)
    } else {
        status_accent(AgentStatus::Running)
    };
    let dot_cx = cursor_x + sf(5.0, dpi);
    let dot_cy = panel.y + header_h * 0.5;
    canvas.fill_circle(dot_cx, dot_cy, sf(7.5, dpi), Rgba::new(dot_color.r, dot_color.g, dot_color.b, 55));
    canvas.fill_circle(dot_cx, dot_cy, sf(4.0, dpi), dot_color);
    cursor_x += sf(18.0, dpi);

    // Draw header icon buttons with hover pills
    draw_header_button(
        &mut canvas,
        btn_click_through,
        dpi,
        hovered_zone == HitZone::BtnClickThrough,
        false,
        snap.click_through,
        HeaderIcon::ClickThrough,
    );
    draw_header_button(
        &mut canvas,
        btn_collapse,
        dpi,
        hovered_zone == HitZone::BtnCollapse,
        false,
        snap.collapsed,
        if snap.collapsed {
            HeaderIcon::Expand
        } else {
            HeaderIcon::Collapse
        },
    );
    draw_header_button(
        &mut canvas,
        btn_hide,
        dpi,
        hovered_zone == HitZone::BtnHide,
        true,
        false,
        HeaderIcon::Close,
    );

    // Divider line when expanded
    if !snap.collapsed {
        canvas.draw_line_aa(
            panel.x + outer_pad,
            panel.y + header_h,
            panel.x + panel.w - outer_pad,
            panel.y + header_h,
            sf(1.0, dpi),
            Rgba::new(255, 255, 255, 22),
        );
    }

    // Pre-draw all card glass containers & vector chrome BEFORE GDI+ text overlay
    let mut card_layouts: Vec<(RectF, RectF)> = Vec::new();
    let mut standby_card_rc = RectF::new(0.0, 0.0, 0.0, 0.0);
    let mut standby_pill_rc = RectF::new(0.0, 0.0, 0.0, 0.0);

    if !snap.collapsed {
        if snap.cards.is_empty() {
            let cy = panel.y + header_h + outer_pad;
            let ch = panel.y + panel.h - outer_pad - cy;
            standby_card_rc = RectF::new(panel.x + outer_pad, cy, card_w, ch.max(sf(44.0, dpi)));
            let cr = sf(10.0, dpi);
            canvas.fill_round_rect(
                standby_card_rc,
                cr,
                Rgba::new(255, 255, 255, 11).with_alpha_scale(alpha_scale.max(0.5)),
            );
            canvas.stroke_round_rect(
                standby_card_rc,
                cr,
                sf(1.0, dpi),
                Rgba::new(255, 255, 255, 22),
            );
            standby_pill_rc = RectF::new(
                standby_card_rc.x + sf(12.0, dpi),
                standby_card_rc.y + sf(11.0, dpi),
                sf(42.0, dpi),
                sf(19.0, dpi),
            );
            canvas.fill_round_rect(standby_pill_rc, sf(6.0, dpi), Rgba::new(56, 189, 248, 42));
            canvas.stroke_round_rect(
                standby_pill_rc,
                sf(6.0, dpi),
                sf(1.0, dpi),
                Rgba::new(56, 189, 248, 120),
            );
        } else {
            let mut y = panel.y + header_h + outer_pad;
            let card_r = sf(11.0, dpi);
            for (idx, card) in snap.cards.iter().take(visible_count).enumerate() {
                let m = &measured_cards[idx];
                let card_rc = RectF::new(panel.x + outer_pad, y, card_w, m.height);
                let (accent, accent_hi) = status_accent(card.status);

                canvas.fill_round_rect(
                    card_rc,
                    card_r,
                    Rgba::new(255, 255, 255, 13).with_alpha_scale(alpha_scale.max(0.55)),
                );
                canvas.stroke_round_rect(
                    card_rc,
                    card_r,
                    sf(1.0, dpi),
                    Rgba::new(255, 255, 255, 24),
                );

                // Left vertical glowing rounded accent stripe
                let stripe = RectF::new(
                    card_rc.x + sf(6.0, dpi),
                    card_rc.y + sf(9.0, dpi),
                    sf(3.5, dpi),
                    (card_rc.h - sf(18.0, dpi)).max(sf(12.0, dpi)),
                );
                canvas.fill_round_rect_gradient(stripe, sf(2.0, dpi), accent_hi, accent);

                // Status capsule badge at top-right of card
                let badge_h = sf(20.0, dpi);
                let badge_rc = RectF::new(
                    card_rc.x + card_rc.w - sf(12.0, dpi) - m.badge_w,
                    card_rc.y + sf(11.0, dpi),
                    m.badge_w,
                    badge_h,
                );
                canvas.fill_round_rect(
                    badge_rc,
                    badge_h * 0.5,
                    Rgba::new(accent.r, accent.g, accent.b, 38),
                );
                canvas.stroke_round_rect(
                    badge_rc,
                    badge_h * 0.5,
                    sf(1.0, dpi),
                    Rgba::new(accent.r, accent.g, accent.b, 125),
                );
                canvas.fill_circle(
                    badge_rc.x + sf(9.0, dpi),
                    badge_rc.y + badge_rc.h * 0.5,
                    sf(2.7, dpi),
                    accent_hi,
                );

                // Progress bar track + glowing horizontal gradient fill
                if let Some(pct) = card.progress {
                    let bar_x = card_rc.x + sf(10.0, dpi) + sf(14.0, dpi);
                    let bar_w = (card_rc.x + card_rc.w - sf(14.0, dpi) - bar_x).max(20.0);
                    let bar_h = sf(5.0, dpi).max(4.0);
                    let bar_y = card_rc.y + card_rc.h - sf(11.0, dpi) - bar_h;
                    let track_rc = RectF::new(bar_x, bar_y, bar_w, bar_h);
                    canvas.fill_round_rect(track_rc, bar_h * 0.5, Rgba::new(255, 255, 255, 22));
                    let fill_w = bar_w * (f32::from(pct.min(100)) / 100.0);
                    if fill_w >= 2.0 {
                        let fill_rc = RectF::new(bar_x, bar_y, fill_w, bar_h);
                        canvas.fill_round_rect_hgradient(fill_rc, bar_h * 0.5, accent, accent_hi);
                    }
                }

                card_layouts.push((card_rc, badge_rc));
                y += m.height + card_gap;
            }
        }
    }

    // Step 2: Draw crisp anti-aliased GDI+ text directly onto the premultiplied BGRA canvas
    {
        let surf = GpSurface::attach(&mut canvas)?;
        let txt_primary = Rgba::new(248, 250, 252, text_alpha);
        let txt_body = Rgba::new(203, 213, 225, text_alpha);
        let txt_muted = Rgba::new(148, 163, 184, text_alpha);
        let txt_next = Rgba::new(125, 211, 252, text_alpha);

        let header_text_right = btn_click_through.x - sf(8.0, dpi);
        let header_title = if snap.collapsed {
            if snap.cards.is_empty() {
                "护肝酱 HUD · 待机就绪".to_string()
            } else {
                let first = &snap.cards[0];
                match first.progress {
                    Some(p) => format!("护肝酱 · {} ({} {p}%)", first.agent, first.status.label_zh()),
                    None => format!(
                        "护肝酱 · {} 个活跃 ({})",
                        snap.cards.len(),
                        first.status.label_zh()
                    ),
                }
            }
        } else if snap.click_through {
            "护肝酱 HUD · 穿透中".to_string()
        } else if snap.cards.is_empty() {
            "护肝酱 HUD".to_string()
        } else {
            format!("护肝酱 HUD · {} 活跃", snap.cards.len())
        };

        surf.draw_text(
            fonts.header,
            fonts.fmt_single_left,
            txt_primary,
            &header_title,
            RectF::new(
                cursor_x,
                panel.y,
                (header_text_right - cursor_x).max(40.0),
                header_h,
            ),
        );

        if !snap.collapsed {
            if snap.cards.is_empty() {
                let addr_short = snap
                    .listen_url
                    .trim_start_matches("http://")
                    .trim_end_matches('/');
                surf.draw_text(
                    fonts.badge,
                    fonts.fmt_single_center,
                    Rgba::new(125, 211, 252, text_alpha),
                    "MCP",
                    standby_pill_rc,
                );
                surf.draw_text(
                    fonts.small,
                    fonts.fmt_single_left,
                    txt_primary,
                    addr_short,
                    RectF::new(
                        standby_pill_rc.x + standby_pill_rc.w + sf(8.0, dpi),
                        standby_pill_rc.y,
                        (standby_card_rc.x + standby_card_rc.w
                            - standby_pill_rc.x
                            - standby_pill_rc.w
                            - sf(18.0, dpi))
                        .max(40.0),
                        standby_pill_rc.h,
                    ),
                );
                let hint_line = if snap.capture_excluded {
                    "左键拖动 · 双击折叠 · 滚轮调透明 · 防截屏已启"
                } else {
                    "左键拖动 · 双击折叠 · 滚轮调透明 · 右键菜单"
                };
                surf.draw_text(
                    fonts.small,
                    fonts.fmt_single_left,
                    txt_muted,
                    hint_line,
                    RectF::new(
                        standby_card_rc.x + sf(12.0, dpi),
                        standby_pill_rc.y + standby_pill_rc.h + sf(8.0, dpi),
                        (standby_card_rc.w - sf(24.0, dpi)).max(40.0),
                        sf(20.0, dpi),
                    ),
                );
            } else {
                let pad_x = sf(14.0, dpi);
                let pad_y = sf(11.0, dpi);
                let accent_offset = sf(10.0, dpi);
                let gap = sf(5.0, dpi);
                let top_row_h = sf(22.0, dpi);

                for (idx, card) in snap.cards.iter().take(visible_count).enumerate() {
                    let m = &measured_cards[idx];
                    let (card_rc, badge_rc) = card_layouts[idx];
                    let (_, accent_hi) = status_accent(card.status);

                    let text_left = card_rc.x + accent_offset + pad_x;
                    let text_w = (card_rc.x + card_rc.w - pad_x - text_left).max(60.0);
                    let mut cy = card_rc.y + pad_y;

                    // Agent name on left
                    surf.draw_text(
                        fonts.badge,
                        fonts.fmt_single_left,
                        Rgba::new(226, 232, 240, text_alpha),
                        &card.agent,
                        RectF::new(
                            text_left,
                            cy,
                            (badge_rc.x - text_left - sf(6.0, dpi)).max(32.0),
                            top_row_h,
                        ),
                    );

                    // Status capsule label
                    surf.draw_text(
                        fonts.badge,
                        fonts.fmt_single_center,
                        Rgba::new(accent_hi.r, accent_hi.g, accent_hi.b, text_alpha),
                        &m.badge_text,
                        RectF::new(
                            badge_rc.x + sf(12.0, dpi),
                            badge_rc.y,
                            (badge_rc.w - sf(15.0, dpi)).max(24.0),
                            badge_rc.h,
                        ),
                    );
                    cy += top_row_h;

                    if m.title_h > 0.0 {
                        cy += gap;
                        surf.draw_text(
                            fonts.title,
                            fonts.fmt_wrap,
                            txt_primary,
                            &card.title,
                            RectF::new(text_left, cy, text_w, m.title_h),
                        );
                        cy += m.title_h;
                    }

                    if m.thought_h > 0.0 {
                        cy += gap;
                        let line = format!("思考 · {}", card.thought);
                        surf.draw_text(
                            fonts.body,
                            fonts.fmt_wrap,
                            txt_body,
                            &line,
                            RectF::new(text_left, cy, text_w, m.thought_h),
                        );
                        cy += m.thought_h;
                    }

                    if m.next_h > 0.0 {
                        cy += gap;
                        let line = format!("下一步 · {}", card.next_action);
                        surf.draw_text(
                            fonts.body,
                            fonts.fmt_wrap,
                            txt_next,
                            &line,
                            RectF::new(text_left, cy, text_w, m.next_h),
                        );
                    }
                }

                if snap.cards.len() > visible_count {
                    let more = format!("+ 另有 {} 个 Agent 任务", snap.cards.len() - visible_count);
                    surf.draw_text(
                        fonts.small,
                        fonts.fmt_single_right,
                        txt_muted,
                        &more,
                        RectF::new(
                            panel.x + outer_pad,
                            panel.y + panel.h - outer_pad - sf(18.0, dpi),
                            panel.w - outer_pad * 2.0,
                            sf(18.0, dpi),
                        ),
                    );
                }
            }
        }
    }

    Some((canvas, zones))
}

enum HeaderIcon {
    ClickThrough,
    Collapse,
    Expand,
    Close,
}

fn draw_header_button(
    canvas: &mut Canvas,
    rect: RectF,
    dpi: i32,
    hovered: bool,
    danger: bool,
    active: bool,
    icon: HeaderIcon,
) {
    let r = sf(7.0, dpi);
    if hovered {
        let fill = if danger {
            Rgba::new(251, 113, 133, 72)
        } else {
            Rgba::new(255, 255, 255, 36)
        };
        canvas.fill_round_rect(rect, r, fill);
    } else if active {
        canvas.fill_round_rect(rect, r, Rgba::new(56, 189, 248, 44));
        canvas.stroke_round_rect(rect, r, sf(1.0, dpi), Rgba::new(56, 189, 248, 120));
    } else {
        canvas.fill_round_rect(rect, r, Rgba::new(255, 255, 255, 12));
    }

    let cx = rect.x + rect.w * 0.5;
    let cy = rect.y + rect.h * 0.5;
    let stroke = sf(1.5, dpi);
    let fg = if hovered && danger {
        Rgba::new(254, 205, 211, 255)
    } else if active {
        Rgba::new(125, 211, 252, 255)
    } else if hovered {
        Rgba::new(248, 250, 252, 255)
    } else {
        Rgba::new(186, 198, 218, 235)
    };

    match icon {
        HeaderIcon::ClickThrough => {
            // Clean dashed-ring / target pass-through icon
            let rad = sf(5.0, dpi);
            canvas.stroke_circle(cx, cy, rad, stroke, fg);
            canvas.fill_circle(cx, cy, sf(1.7, dpi), fg);
        }
        HeaderIcon::Collapse => {
            let half = sf(4.5, dpi);
            canvas.draw_line_aa(cx - half, cy, cx + half, cy, stroke, fg);
        }
        HeaderIcon::Expand => {
            let half = sf(4.5, dpi);
            canvas.draw_line_aa(cx - half, cy, cx + half, cy, stroke, fg);
            canvas.draw_line_aa(cx, cy - half, cx, cy + half, stroke, fg);
        }
        HeaderIcon::Close => {
            let half = sf(4.0, dpi);
            canvas.draw_line_aa(cx - half, cy - half, cx + half, cy + half, stroke, fg);
            canvas.draw_line_aa(cx + half, cy - half, cx - half, cy + half, stroke, fg);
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
        WM_TRAYICON => {
            let ev = (l_param as u32) & 0xFFFF;
            match ev {
                WM_LBUTTONUP | WM_LBUTTONDBLCLK => {
                    handle_tray_left_click();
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
        WM_MOUSEACTIVATE => MA_NOACTIVATE,
        WM_SETCURSOR => {
            if (l_param & 0xFFFF) == HTCLIENT {
                let zone = UI_CTX.with(|slot| {
                    slot.borrow()
                        .as_ref()
                        .map(|c| c.hovered_zone)
                        .unwrap_or(HitZone::None)
                });
                let cursor_id = match zone {
                    HitZone::BtnClickThrough | HitZone::BtnCollapse | HitZone::BtnHide => IDC_HAND,
                    HitZone::HeaderDrag | HitZone::DragArea => IDC_SIZEALL,
                    HitZone::None => IDC_ARROW,
                };
                SetCursor(LoadCursorW(null_mut(), cursor_id));
                return 1;
            }
            DefWindowProcW(hwnd, msg, w_param, l_param)
        }
        WM_LBUTTONDOWN => {
            let (lx, ly) = lparam_xy(l_param);
            let mut cur = POINT::default();
            let mut rc = RECT::default();
            GetCursorPos(&mut cur);
            GetWindowRect(hwnd, &mut rc);

            let capture_needed = UI_CTX.with(|slot| {
                let mut borrow = slot.borrow_mut();
                let Some(ctx) = borrow.as_mut() else {
                    return false;
                };
                let zone = ctx.zones.hit_test(lx, ly);
                match zone {
                    HitZone::BtnClickThrough | HitZone::BtnCollapse | HitZone::BtnHide => {
                        ctx.pressed_zone = Some(zone);
                        ctx.dragging = false;
                        true
                    }
                    HitZone::HeaderDrag | HitZone::DragArea => {
                        ctx.pressed_zone = None;
                        ctx.dragging = true;
                        ctx.drag_cursor_origin = cur;
                        ctx.drag_window_origin = POINT {
                            x: rc.left,
                            y: rc.top,
                        };
                        true
                    }
                    HitZone::None => false,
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
                if ctx.dragging {
                    Some((ctx.drag_cursor_origin, ctx.drag_window_origin))
                } else {
                    None
                }
            });

            if let Some((orig_cur, orig_win)) = drag_info {
                let mut cur = POINT::default();
                GetCursorPos(&mut cur);
                let new_x = orig_win.x + (cur.x - orig_cur.x);
                let new_y = orig_win.y + (cur.y - orig_cur.y);
                UI_CTX.with(|slot| {
                    if let Some(ctx) = slot.borrow_mut().as_mut() {
                        ctx.dragged_pos = Some((new_x, new_y));
                    }
                });
                SetWindowPos(
                    hwnd,
                    HWND_TOPMOST,
                    new_x,
                    new_y,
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
                let need_track = !ctx.tracking_mouse;
                ctx.tracking_mouse = true;
                let new_zone = ctx.zones.hit_test(lx, ly);
                let old_zone = ctx.hovered_zone;
                let changed = new_zone != old_zone && (old_zone.is_button() || new_zone.is_button());
                ctx.hovered_zone = new_zone;
                (need_track, changed)
            });

            if need_track {
                let mut tme = TRACKMOUSEEVENT {
                    cb_size: size_of::<TRACKMOUSEEVENT>() as u32,
                    dw_flags: TME_LEAVE,
                    hwnd_track: hwnd,
                    dw_hover_time: 0,
                };
                TrackMouseEvent(&mut tme);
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
                let was_button = ctx.hovered_zone.is_button();
                ctx.hovered_zone = HitZone::None;
                was_button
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
                ctx.dragging = false;
                let pressed = ctx.pressed_zone.take();
                let captured = was_dragging || pressed.is_some();
                if was_dragging {
                    return (captured, None);
                }
                if let Some(z) = pressed {
                    if ctx.zones.hit_test(lx, ly) == z {
                        return (captured, Some(z));
                    }
                }
                (captured, None)
            });

            if had_capture {
                ReleaseCapture();
            }

            if let Some(zone) = action {
                match zone {
                    HitZone::BtnClickThrough => handle_tray_command(ID_MENU_TOGGLE_CLICK_THROUGH),
                    HitZone::BtnCollapse => handle_tray_command(ID_MENU_TOGGLE_COLLAPSED),
                    HitZone::BtnHide => handle_tray_command(ID_MENU_TOGGLE_VISIBLE),
                    _ => {}
                }
            }
            0
        }
        WM_LBUTTONDBLCLK => {
            let (lx, ly) = lparam_xy(l_param);
            let on_header = UI_CTX.with(|slot| {
                slot.borrow()
                    .as_ref()
                    .map(|c| c.zones.hit_test(lx, ly) == HitZone::HeaderDrag)
                    .unwrap_or(false)
            });
            if on_header {
                handle_tray_command(ID_MENU_TOGGLE_COLLAPSED);
            }
            0
        }
        WM_RBUTTONUP => {
            show_tray_menu();
            0
        }
        WM_MOUSEWHEEL => {
            let delta = ((w_param >> 16) as u16) as i16;
            let step: i32 = if delta >= 0 { 14 } else { -14 };
            let changed = UI_CTX.with(|slot| {
                let borrow = slot.borrow();
                let Some(ctx) = borrow.as_ref() else {
                    return false;
                };
                if let Ok(mut guard) = ctx.state.lock() {
                    let next = (i32::from(guard.opacity) + step).clamp(i32::from(MIN_OPACITY), 255) as u8;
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
                    ctx.pressed_zone = None;
                }
            });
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
            ShowWindow(hwnd, SW_HIDE);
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
}
