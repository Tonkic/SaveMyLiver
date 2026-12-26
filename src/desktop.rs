//! Native portrait manager. The desktop pet and the standalone manager share one UI.
use crate::{
    community, connect, monitor, packs, plugins, service,
    yomori::{Backend, Local},
};
use anyhow::Result;
use eframe::egui::{self, Color32, RichText, Ui, vec2};
use egui_phosphor::regular as icon;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    sync::{
        Arc, OnceLock,
        mpsc::{self, Receiver},
    },
    time::{Duration, Instant},
};
mod activity;
mod assistance;
mod controls;
mod download;
mod overview;
use controls::{Palette, activities, empty, game, section};
mod pet;
mod tray;
pub(crate) mod update;
const ICONS: [&str; 3] = [icon::PULSE, icon::COMPASS, icon::FADERS_HORIZONTAL];
const SHORT: [&str; 3] = ["监控", "社区", "设置"];
const TITLES: [&str; 3] = ["运行监控", "社区", "设置"];
fn icon_rgba_64(png: &[u8]) -> egui::IconData {
    let decoded = image::load_from_memory(png)
        .expect("embedded SaveMyLiver PNG")
        .to_rgba8();
    let resized = image::imageops::resize(&decoded, 64, 64, image::imageops::FilterType::Lanczos3);
    egui::IconData {
        rgba: resized.into_raw(),
        width: 64,
        height: 64,
    }
}
fn app_icon() -> Arc<egui::IconData> {
    static ICON: OnceLock<Arc<egui::IconData>> = OnceLock::new();
    ICON.get_or_init(|| icon_rgba_64(include_bytes!("../docs/assets/savemyliver-icon.png")).into())
        .clone()
}
fn sync_native_window_icons(exclude_hwnd: isize) {
    use std::sync::Mutex;
    use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GCLP_HICON, GCLP_HICONSM, GWLP_HINSTANCE, GetClassLongPtrW, GetSystemMetrics,
        GetWindowLongPtrW, GetWindowThreadProcessId, ICON_BIG, ICON_SMALL, IMAGE_ICON, LR_SHARED,
        LoadImageW, SM_CXICON, SM_CXSMICON, SM_CYICON, SM_CYSMICON, SendMessageW, SetClassLongPtrW,
        WM_GETICON, WM_SETICON,
    };
    use windows::core::{BOOL, PCWSTR};

    static SYNC_STATE: OnceLock<Mutex<(u8, Option<Instant>)>> = OnceLock::new();
    let gate = SYNC_STATE.get_or_init(|| Mutex::new((0, None)));
    if let Ok(mut guard) = gate.lock() {
        let now = Instant::now();
        if guard.0 >= 5
            && guard
                .1
                .is_some_and(|prev| now.duration_since(prev) < Duration::from_millis(500))
        {
            return;
        }
        guard.0 = guard.0.saturating_add(1);
        guard.1 = Some(now);
    }

    struct State {
        pid: u32,
        exclude: isize,
        big: isize,
        small: isize,
    }

    unsafe extern "system" fn apply(hwnd: HWND, lparam: LPARAM) -> BOOL {
        unsafe {
            let state = &mut *(lparam.0 as *mut State);
            if hwnd.0 as isize == state.exclude {
                return BOOL(1);
            }
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            if pid != state.pid {
                return BOOL(1);
            }
            if state.big == 0 {
                let hinst = HINSTANCE(GetWindowLongPtrW(hwnd, GWLP_HINSTANCE) as *mut _);
                if !hinst.0.is_null() {
                    let res_id = PCWSTR(std::ptr::without_provenance(1));
                    if let Ok(h) = LoadImageW(
                        Some(hinst),
                        res_id,
                        IMAGE_ICON,
                        GetSystemMetrics(SM_CXICON),
                        GetSystemMetrics(SM_CYICON),
                        LR_SHARED,
                    ) {
                        state.big = h.0 as isize;
                    }
                    if let Ok(h) = LoadImageW(
                        Some(hinst),
                        res_id,
                        IMAGE_ICON,
                        GetSystemMetrics(SM_CXSMICON),
                        GetSystemMetrics(SM_CYSMICON),
                        LR_SHARED,
                    ) {
                        state.small = h.0 as isize;
                    }
                }
            }
            if state.big != 0 {
                if GetClassLongPtrW(hwnd, GCLP_HICON) as isize != state.big {
                    SetClassLongPtrW(hwnd, GCLP_HICON, state.big);
                }
                if SendMessageW(hwnd, WM_GETICON, Some(WPARAM(ICON_BIG as usize)), None).0
                    != state.big
                {
                    let _ = SendMessageW(
                        hwnd,
                        WM_SETICON,
                        Some(WPARAM(ICON_BIG as usize)),
                        Some(LPARAM(state.big)),
                    );
                }
            }
            if state.small != 0 {
                if GetClassLongPtrW(hwnd, GCLP_HICONSM) as isize != state.small {
                    SetClassLongPtrW(hwnd, GCLP_HICONSM, state.small);
                }
                if SendMessageW(hwnd, WM_GETICON, Some(WPARAM(ICON_SMALL as usize)), None).0
                    != state.small
                {
                    let _ = SendMessageW(
                        hwnd,
                        WM_SETICON,
                        Some(WPARAM(ICON_SMALL as usize)),
                        Some(LPARAM(state.small)),
                    );
                }
            }
            BOOL(1)
        }
    }

    let mut state = State {
        pid: std::process::id(),
        exclude: exclude_hwnd,
        big: 0,
        small: 0,
    };
    unsafe {
        let _ = EnumWindows(Some(apply), LPARAM(&mut state as *mut State as isize));
    }
}
fn restore_process_windows(exclude_hwnd: isize) {
    use windows::Win32::Foundation::{HWND, LPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowThreadProcessId, IsIconic, IsWindowVisible, SW_RESTORE,
        SetForegroundWindow, ShowWindow,
    };
    use windows::core::BOOL;

    struct Target {
        pid: u32,
        exclude: isize,
    }

    unsafe extern "system" fn show(hwnd: HWND, lparam: LPARAM) -> BOOL {
        unsafe {
            let target = &*(lparam.0 as *const Target);
            if hwnd.0 as isize == target.exclude {
                return BOOL(1);
            }
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            if pid == target.pid && IsWindowVisible(hwnd).as_bool() {
                if IsIconic(hwnd).as_bool() {
                    let _ = ShowWindow(hwnd, SW_RESTORE);
                }
                let _ = SetForegroundWindow(hwnd);
            }
            BOOL(1)
        }
    }

    let target = Target {
        pid: std::process::id(),
        exclude: exclude_hwnd,
    };
    unsafe {
        let _ = EnumWindows(Some(show), LPARAM(&target as *const Target as isize));
    }
}
fn manager_window() -> egui::ViewportBuilder {
    egui::ViewportBuilder::default()
        .with_title("护肝酱 · SaveMyLiver")
        .with_icon(app_icon())
        .with_taskbar(true)
        .with_minimize_button(true)
        .with_inner_size([440., 680.])
        .with_min_inner_size([340., 460.])
}
fn build_style(base: &egui::Style, dark: bool) -> egui::Style {
    let pal = Palette::for_mode(dark);
    let mut style = base.clone();
    let v = &mut style.visuals;
    *v = if dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    v.panel_fill = pal.canvas;
    v.window_fill = pal.card_bg;
    v.extreme_bg_color = pal.surface;
    v.selection.bg_fill = Color32::from_rgba_unmultiplied(0, 113, 227, if dark { 72 } else { 32 });
    v.selection.stroke = egui::Stroke::new(1_f32, pal.apple_blue);
    v.window_corner_radius = 16.into();
    v.window_stroke = egui::Stroke::new(1_f32, pal.border);
    v.window_shadow = egui::epaint::Shadow::NONE;
    v.popup_shadow = egui::epaint::Shadow::NONE;
    v.hyperlink_color = pal.link_blue;
    let w = &mut v.widgets;
    let (inactive, hovered, active, open) = if dark {
        (
            pal.surface,
            pal.control_gray,
            Color32::from_rgb(72, 72, 74),
            pal.control_gray,
        )
    } else {
        (pal.card_bg, pal.surface, pal.control_gray, pal.surface)
    };
    for (state, bg, stroke) in [
        (&mut w.noninteractive, pal.card_bg, pal.border),
        (&mut w.inactive, inactive, pal.border),
        (&mut w.hovered, hovered, pal.steel),
        (&mut w.active, active, pal.steel),
        (&mut w.open, open, pal.apple_blue),
    ] {
        state.weak_bg_fill = bg;
        state.bg_fill = bg;
        state.bg_stroke = egui::Stroke::new(1_f32, stroke);
        state.fg_stroke = egui::Stroke::new(1.3_f32, pal.ink);
        state.corner_radius = 10.into();
        state.expansion = 0.;
    }
    style.spacing.item_spacing = vec2(8., 6.);
    style.spacing.button_padding = vec2(12., 6.);
    style.spacing.interact_size.y = 20.;
    for f in style.text_styles.values_mut() {
        f.size += 2.;
    }
    style
}
fn theme(ctx: &egui::Context) {
    theme_mode(ctx, false);
}
fn app_fonts() -> egui::FontDefinitions {
    static FONTS: OnceLock<egui::FontDefinitions> = OnceLock::new();
    FONTS
        .get_or_init(|| {
            let mut fonts = egui::FontDefinitions::default();
            if let Some(data) = ["msyh.ttc", "simhei.ttf", "simsun.ttc"]
                .iter()
                .find_map(|n| {
                    fs::read(
                        std::path::PathBuf::from(std::env::var_os("WINDIR")?)
                            .join("Fonts")
                            .join(n),
                    )
                    .ok()
                })
            {
                fonts
                    .font_data
                    .insert("zh".into(), egui::FontData::from_owned(data).into());
                for family in fonts.families.values_mut() {
                    family.push("zh".into());
                }
            }
            egui_phosphor::add_to_fonts(&mut fonts, egui_phosphor::Variant::Regular);
            fonts
        })
        .clone()
}
fn theme_mode(ctx: &egui::Context, dark: bool) {
    ctx.set_fonts(app_fonts());
    let base = egui::Style::default();
    ctx.set_style_of(egui::Theme::Light, build_style(&base, false));
    ctx.set_style_of(egui::Theme::Dark, build_style(&base, true));
    ctx.set_theme(if dark {
        egui::Theme::Dark
    } else {
        egui::Theme::Light
    });
}
pub fn open_pet_overlay() -> Result<()> {
    unsafe {
        use windows::Win32::System::Console::{FreeConsole, GetConsoleProcessList};
        if GetConsoleProcessList(&mut [0; 2]) == 1 {
            let _ = FreeConsole();
        }
    }
    pet::open_overlay()
}
pub fn open(companion: bool, relaunched: bool) -> Result<()> {
    use windows::Win32::UI::Shell::{IsUserAnAdmin, ShellExecuteW};
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use windows::core::{HSTRING, w};

    // Only desktop entry points request UAC. Keep CLI and stdio MCP in their caller's process.
    let trial = !companion && update::is_trial();
    if !unsafe { IsUserAnAdmin() }.as_bool() {
        anyhow::ensure!(!trial, "试启动不能重新请求管理员权限");
        anyhow::ensure!(!relaunched, "未获得管理员权限，已停止启动护肝酱。");
        let exe = HSTRING::from(std::env::current_exe()?.as_os_str());
        let mode = if companion {
            w!("pet --uac-relaunch")
        } else {
            w!("gui --uac-relaunch")
        };
        // SAFETY: the executable path and fixed UTF-16 arguments live through the call.
        let result = unsafe { ShellExecuteW(None, w!("runas"), &exe, mode, None, SW_SHOWNORMAL) };
        let code = result.0 as isize;
        anyhow::ensure!(
            code > 32,
            "管理员授权已取消或启动失败（ShellExecute: {code}）。"
        );
        return Ok(());
    }

    let _manager = if companion {
        None
    } else {
        crate::update_gate::manager(trial)?
    };
    // Detach only the GUI process's own console, not a calling shell.
    unsafe {
        use windows::Win32::System::Console::{FreeConsole, GetConsoleProcessList};
        if GetConsoleProcessList(&mut [0; 2]) == 1 {
            let _ = FreeConsole();
        }
        let _ = windows::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID(w!(
            "SaveMyLiver.App"
        ));
    }
    let options = eframe::NativeOptions {
        viewport: if companion {
            pet::window()
        } else {
            manager_window()
        },
        persist_window: false,
        ..Default::default()
    };
    eframe::run_native(
        if companion {
            "护肝酱 · 桌宠"
        } else {
            "护肝酱 · SaveMyLiver"
        },
        options,
        Box::new(move |cc| {
            let mut desktop = Desktop::new();
            theme_mode(&cc.egui_ctx, desktop.dark_mode);
            if companion {
                desktop.check_yomori(true);
                desktop.standalone_pet = true;
                desktop.pet_enabled = true;
                Ok(Box::new(pet::Companion::new(&cc.egui_ctx, desktop)?))
            } else {
                Ok(Box::new(desktop))
            }
        }),
    )
    .map_err(|e| anyhow::anyhow!("GUI: {e}"))
}
fn primary(ui: &Ui, text: impl Into<String>) -> egui::Button<'static> {
    let pal = controls::palette(ui);
    egui::Button::new(RichText::new(text.into()).size(14.).color(Color32::WHITE))
        .fill(pal.apple_blue)
        .stroke(egui::Stroke::NONE)
        .min_size(vec2(84., 34.))
        .corner_radius(255)
}
fn caption(ui: &mut Ui, text: impl Into<String>) {
    let pal = controls::palette(ui);
    ui.label(RichText::new(text.into()).size(14.).color(pal.muted));
}
fn targets() -> Result<Vec<String>> {
    let path = packs::home()?.join("local/targets.json");
    if !path.try_exists()? {
        return Ok(vec![]);
    }
    let meta = packs::plain(&path)?;
    anyhow::ensure!(meta.is_file() && meta.len() < 1048576, "目标配置无效");
    let map: serde_json::Map<String, Value> = serde_json::from_slice(&fs::read(path)?)?;
    Ok(map
        .into_iter()
        .map(|(k, _)| k)
        .filter(|k| crate::queue::token(k))
        .collect())
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum JobKind {
    General,
    CheckYomori,
    LaunchYomori,
    ConnectChannel,
    StopQueue,
    CommunityFeed,
    McpRegister,
}

struct Desktop {
    updates: update::Updates,
    page: usize,
    mine: bool,
    connection: String,
    connection_detail: Option<String>,
    connection_state: Option<Value>,
    yomori_offline: bool,
    checking: bool,
    launching: bool,
    connecting: bool,
    guides: Vec<Value>,
    rows: Vec<Value>,
    filter: String,
    expanded: Option<String>,
    compatibility: bool,
    full_access: bool,
    dark_mode: bool,
    pet_enabled: bool,
    standalone_pet: bool,
    pet_overlay: Option<pet::OverlayChild>,
    brand_tex: Option<egui::TextureHandle>,
    edit_version: String,
    target: String,
    targets: Vec<assistance::TargetOption>,
    feed: String,
    online: Vec<Value>,
    message: String,
    job: Option<Receiver<Result<Value>>>,
    job_kind: JobKind,
    last: Instant,
    last_overview: Instant,
    overview: Option<Receiver<Result<Value>>>,
    runs: BTreeMap<String, Value>,
    confirm: Option<Value>,
    detail: Option<String>,
    result: Option<String>,
    tray: Option<tray::TrayIcon>,
}
impl Desktop {
    fn initial() -> Self {
        let feed = std::env::current_exe()
            .unwrap_or_default()
            .with_file_name("community")
            .join("index.json");
        Self {
            updates: update::Updates::new(),
            page: 0,
            mine: false,
            connection: String::new(),
            connection_detail: None,
            connection_state: None,
            yomori_offline: false,
            checking: false,
            launching: false,
            connecting: false,
            guides: Vec::new(),
            rows: vec![],
            filter: String::new(),
            expanded: None,
            full_access: crate::repair::access_mode().unwrap_or("standard") == "full",
            compatibility: crate::repair::enabled().unwrap_or(false),
            dark_mode: false,
            pet_enabled: true,
            standalone_pet: false,
            pet_overlay: None,
            brand_tex: None,
            edit_version: "1.0.0".into(),
            target: String::new(),
            targets: vec![],
            feed: if feed.is_file() {
                feed.display().to_string()
            } else {
                community::OFFICIAL_FEED.into()
            },
            online: vec![],
            message: String::new(),
            job: None,
            job_kind: JobKind::General,
            last: Instant::now(),
            last_overview: Instant::now(),
            overview: None,
            runs: BTreeMap::new(),
            confirm: None,
            detail: None,
            result: None,
            tray: None,
        }
    }
    fn new() -> Self {
        let mut s = Self::initial();
        s.pet_enabled = pet::enabled().unwrap_or(true);
        s.dark_mode = controls::dark_mode_enabled().unwrap_or(false);
        s.reload();
        if !s.feed.is_empty() && !s.feed.starts_with("https://") {
            match community::list(&s.feed) {
                Ok(Value::Array(items)) => s.online = items,
                Err(e) => s.message = e.to_string(),
                _ => unreachable!(),
            }
        }
        s
    }
    fn reload(&mut self) {
        self.guides = crate::guides::list().unwrap_or_else(|e| {
            self.message = e.to_string();
            vec![]
        });
        self.rows = match plugins::list() {
            Ok(v) => v["packs"].as_array().cloned().unwrap_or_default(),
            Err(e) => {
                self.message = e.to_string();
                vec![]
            }
        };
        self.reload_targets();
    }
    fn reload_targets(&mut self) {
        let registered = targets().unwrap_or_else(|e| {
            self.message = e.to_string();
            vec![]
        });
        self.targets = assistance::merge_targets(&registered, self.connection_state.as_ref());
        if !self.targets.iter().any(|item| item.id == self.target) {
            self.target = if self.targets.len() == 1 {
                self.targets[0].id.clone()
            } else {
                String::new()
            };
        }
        self.refresh_runs();
    }
    fn refresh_runs(&mut self) {
        self.runs.clear();
        for item in &self.targets {
            if let Ok(run) = monitor::latest(&item.id)
                && !run.is_null()
            {
                self.runs.insert(item.id.clone(), run);
            }
        }
    }
    fn start(&mut self, work: impl FnOnce() -> Result<Value> + Send + 'static) {
        self.start_kind(JobKind::General, false, work);
    }
    fn start_kind(
        &mut self,
        kind: JobKind,
        quiet: bool,
        work: impl FnOnce() -> Result<Value> + Send + 'static,
    ) {
        if self.job.is_some() {
            return;
        }
        // A reply sampled before this command must not overwrite its result.
        self.overview = None;
        let (tx, rx) = mpsc::channel();
        self.job = Some(rx);
        self.job_kind = kind;
        if !quiet {
            self.result = None;
            self.message = "处理中".into();
        }
        std::thread::spawn(move || {
            let _ = tx.send(work());
        });
    }
    fn check_yomori(&mut self, quiet: bool) {
        if self.job.is_some() {
            return;
        }
        self.checking = true;
        if !quiet {
            self.connection.clear();
            self.message.clear();
        }
        self.start_kind(JobKind::CheckYomori, true, || {
            service::dispatch("game_targets", json!({}))
        });
    }
    fn launch_yomori(&mut self) {
        if self.job.is_some() {
            return;
        }
        self.launching = true;
        self.connection = "正在启动 Yomori 主控…".into();
        self.start_kind(JobKind::LaunchYomori, false, || {
            service::dispatch("yomori_launch", json!({}))
        });
    }
    fn connect_channel(&mut self, id: String) {
        if self.job.is_some() {
            return;
        }
        self.connecting = true;
        self.connection = "正在连接通道…".into();
        self.start_kind(JobKind::ConnectChannel, false, move || {
            service::dispatch("game_connect", json!({"channel_id": id}))
        });
    }
    pub(super) fn blocks_close(&self) -> bool {
        self.job.is_some()
            && !matches!(self.job_kind, JobKind::CheckYomori | JobKind::CommunityFeed)
    }
    fn stop_yomori_queue(&mut self, channel: Option<String>) {
        if self.job.is_some() {
            return;
        }
        if self.full_access {
            self.start_kind(JobKind::StopQueue, false, move || {
                let api = Local::new()?;
                let mut args = json!({"action": "stop"});
                if let Some(ch) = channel {
                    args["channel"] = json!(ch);
                }
                api.call("yomori_tasks", args)
            });
        } else {
            self.confirm = Some(json!({
                "stop_queue": true,
                "channel": channel
            }));
        }
    }
    pub(super) fn poll(&mut self) {
        self.poll_overview();
        let Some(rx) = &self.job else { return };
        let result = match rx.try_recv() {
            Ok(r) => r,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(_) => Err(anyhow::anyhow!("工作线程退出，请核对未决状态")),
        };
        let kind = self.job_kind;
        self.job = None;
        self.job_kind = JobKind::General;
        match kind {
            JobKind::CheckYomori => {
                self.checking = false;
                self.apply_overview(result, false);
            }
            JobKind::LaunchYomori => {
                self.launching = false;
                match result {
                    Ok(v) => {
                        self.yomori_offline = false;
                        self.connection_detail = serde_json::to_string_pretty(&v).ok();
                        self.connection = "Yomori 已就绪，正在读取通道…".into();
                        self.message = "Yomori 主控已就绪".into();
                        self.check_yomori(true);
                    }
                    Err(e) => {
                        self.yomori_offline = true;
                        self.connection_detail = Some(format!("{e:#}"));
                        self.connection = "启动 Yomori 失败，请查看详情或手动启动主控".into();
                        self.message = "启动 Yomori 失败".into();
                        self.result = self.connection_detail.clone();
                        self.detail = self.result.clone();
                    }
                }
            }
            JobKind::ConnectChannel => {
                self.connecting = false;
                match result {
                    Ok(v) => {
                        self.connection_detail = serde_json::to_string_pretty(&v).ok();
                        self.connection = "已连接，正在复核…".into();
                        self.message = "通道连接已提交，正在复核".into();
                        self.check_yomori(true);
                    }
                    Err(e) => {
                        self.connection_detail = Some(format!("{e:#}"));
                        self.connection = "连接失败，请检查主控状态".into();
                        self.message = "连接通道失败".into();
                        self.result = self.connection_detail.clone();
                    }
                }
            }
            JobKind::StopQueue => match result {
                Ok(v) => {
                    self.result = serde_json::to_string_pretty(&v).ok();
                    self.message = "已请求 Yomori 停止队列，正在刷新状态".into();
                    self.check_yomori(true);
                }
                Err(e) => {
                    self.message = "停止队列失败".into();
                    self.result = Some(format!("{e:#}"));
                    self.detail = self.result.clone();
                }
            },
            JobKind::CommunityFeed => match result {
                Ok(Value::Array(items)) => {
                    self.online = items;
                    self.message.clear();
                }
                Ok(v) => {
                    self.result = serde_json::to_string_pretty(&v).ok();
                    self.message = "社区目录已刷新".into();
                }
                Err(e) => {
                    self.message = "获取社区目录失败".into();
                    self.result = Some(format!("{e:#}"));
                    self.detail = self.result.clone();
                }
            },
            JobKind::McpRegister => match result {
                Ok(v) => {
                    self.result = serde_json::to_string_pretty(&v).ok();
                    self.message = if let Some(reg) = v["registered"].as_array() {
                        if reg.is_empty() {
                            "未检测到本机已有 AI 客户端配置，请改用「复制通用 MCP 配置」".into()
                        } else if v["changed"] == true {
                            format!("已更新 {} 处 AI 客户端配置，请重启对应客户端", reg.len())
                        } else {
                            format!("已确认 {} 处 AI 客户端 MCP 配置为最新", reg.len())
                        }
                    } else if v["restart_host"] == true {
                        "MCP 配置已更新，请重启 AI 客户端".into()
                    } else {
                        "MCP 配置已是最新".into()
                    };
                }
                Err(e) => {
                    self.message = "写入 MCP 配置失败".into();
                    self.result = Some(format!("{e:#}"));
                    self.detail = self.result.clone();
                }
            },
            JobKind::General => match result {
                Ok(v) if v.is_array() => {
                    self.online = v.as_array().unwrap().clone();
                    self.message.clear();
                }
                Ok(v) => {
                    self.message = if v["route"] == "slow" {
                        "活动中断，可在监控中修复".into()
                    } else if v["candidate"].is_string() && v["watch"].is_object() {
                        "修复版已生成，请只读复验".into()
                    } else if let Some(reason) = v["reason"].as_str() {
                        format!(
                            "{} · {reason}",
                            if v["mode"] == "simulation" {
                                "离线"
                            } else {
                                "运行"
                            }
                        )
                    } else if v["restart_host"] == true {
                        "MCP 配置已更新，请重启 AI 客户端".into()
                    } else {
                        "操作完成".into()
                    };
                    self.result = serde_json::to_string_pretty(&v).ok();
                    self.reload();
                }
                Err(e) if e.to_string() == "cancelled by user" => self.message.clear(),
                Err(e) => {
                    self.message = "操作停止".into();
                    self.result = Some(format!("{e:#}"));
                    self.detail = self.result.clone();
                }
            },
        }
    }
    fn plugin(&mut self, cmd: &str, params: Vec<String>) {
        let mut args = vec![cmd.to_owned()];
        args.extend(params);
        self.start(move || plugins::command(&args));
    }
    fn import(&mut self, op: &str) {
        if let Some(p) = rfd::FileDialog::new()
            .add_filter("插件或旧图", &["smlpack", "json"])
            .pick_file()
        {
            self.plugin(op, vec![p.display().to_string()]);
        }
    }
    fn target_picker(&mut self, ui: &mut Ui) {
        if self.targets.is_empty() {
            caption(ui, "暂无可用通道或已登记目标（请先启动 Yomori）");
            return;
        }
        let old = self.target.clone();
        let selected_label = self
            .targets
            .iter()
            .find(|item| item.id == self.target)
            .map(|item| item.label.as_str())
            .unwrap_or("选择通道或窗口目标");
        egui::ComboBox::from_id_salt("target")
            .width(ui.available_width())
            .selected_text(selected_label)
            .show_ui(ui, |ui| {
                for item in &self.targets {
                    ui.selectable_value(&mut self.target, item.id.clone(), &item.label);
                }
            });
        if self.target != old {
            self.refresh_runs();
        }
    }
    fn scripts(&mut self, ui: &mut Ui) {
        self.game_guides(ui);
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_sized([72., 36.], primary(ui, format!("{} 导入", icon::PLUS)))
                .clicked()
            {
                self.import("install");
            }
            ui.menu_button(RichText::new(icon::DOTS_THREE).size(19.), |ui| {
                if ui.button("刷新").clicked() {
                    ui.close_menu();
                    self.reload();
                }
                if ui.button("从文件更新").clicked() {
                    ui.close_menu();
                    self.import("update");
                }
            });
        });
        self.library(ui, true);
        if ui.button(format!("{}   离线示例", icon::PLAY)).clicked() {
            self.start(|| {
                crate::modules::replay(serde_json::from_str(include_str!(
                    "../examples/replay.json"
                ))?)
            });
        }
    }
    fn library(&mut self, ui: &mut Ui, scripts: bool) {
        let mut rows = if scripts {
            self.rows
                .iter()
                .filter(|r| r["activity_name"].is_null())
                .cloned()
                .collect()
        } else {
            activities(&self.rows, &self.filter)
        };
        if rows.is_empty() {
            if scripts {
                caption(ui, "暂无辅助脚本");
            } else {
                self.no_activities(ui);
            }
        }
        if scripts {
            rows.sort_by(|a, b| {
                (game(a) == "未分类", game(a)).cmp(&(game(b) == "未分类", game(b)))
            });
        }
        let mut group = "";
        for row in &rows {
            let id = row["pack"].as_str().unwrap_or_default();
            let name = row["activity_name"].as_str();
            if group != game(row) {
                group = game(row);
                controls::game_heading(ui, group);
            }
            let expanded = self.expanded.as_deref() == Some(id);
            let sub = if let Some(date) = row["start_date"].as_str() {
                format!("{date} 开始")
            } else if row["installed"] == true {
                format!("v{}", row["version"].as_str().unwrap_or_default())
            } else if row["visual"] == true {
                "窗口活动".into()
            } else {
                "离线回放".into()
            };
            controls::card(ui, |ui| {
                if card_row_header(
                    ui,
                    if row["visual"] == true {
                        icon::MONITOR
                    } else {
                        icon::PACKAGE
                    },
                    name.unwrap_or(id),
                    &sub,
                    expanded,
                ) {
                    self.expanded = (!expanded).then(|| id.to_owned());
                }
                if self.expanded.as_deref() == Some(id) {
                    controls::hairline(ui);
                    ui.push_id(id, |ui| {
                        if !scripts {
                            caption(ui, id);
                        }
                        self.actions(ui, id, row);
                    });
                }
            });
            ui.add_space(4.);
        }
    }
    fn no_activities(&self, ui: &mut Ui) {
        if !self.filter.trim().is_empty() {
            empty(
                ui,
                icon::MAGNIFYING_GLASS,
                "没有找到活动",
                "试试其他游戏名或活动名",
            );
        } else if self.mine {
            empty(
                ui,
                icon::STACK,
                "还没有活动",
                "从「发现」安装后就能在这里查看",
            );
        } else {
            empty(ui, icon::COMPASS, "暂无活动", "可以在下方选择其他社区来源");
        }
    }
    fn actions(&mut self, ui: &mut Ui, id: &str, row: &Value) {
        if row["visual"] == true {
            self.target_picker(ui);
            ui.add_enabled_ui(!self.target.is_empty(), |ui| {
                ui.horizontal(|ui| {
                    let args = json!({"target":self.target,"pack":id,"digest":row["digest"]});
                    if ui
                        .add(primary(
                            ui,
                            if self.full_access {
                                "运行"
                            } else {
                                "运行…"
                            },
                        ))
                        .clicked()
                    {
                        if self.full_access {
                            self.page = 0;
                            let mut run_args = args.clone();
                            run_args["confirm_input"] = json!(true);
                            self.start(move || service::dispatch("event_execute", run_args));
                        } else {
                            self.confirm = Some(args.clone());
                        }
                    }
                    if controls::outlined_pill(ui, "只读演练", true, !self.target.is_empty())
                        .clicked()
                    {
                        self.page = 0;
                        let a = args;
                        self.start(move || service::dispatch("event_watch", a));
                    }
                });
            });
        }
        ui.horizontal_wrapped(|ui| {
            if controls::outlined_pill(ui, "查看流程", false, true).clicked() {
                self.detail = Some(
                    plugins::get(id)
                        .and_then(|b| Ok(serde_json::to_string_pretty(&b.graphs)?))
                        .unwrap_or_else(|e| e.to_string()),
                );
            }
            ui.scope(|ui| {
                let pal = controls::palette(ui);
                let w = &mut ui.visuals_mut().widgets;
                for s in [&mut w.inactive, &mut w.hovered, &mut w.active, &mut w.open] {
                    s.corner_radius = 255.into();
                    s.bg_stroke = egui::Stroke::new(1_f32, pal.steel);
                }
                ui.spacing_mut().button_padding = vec2(14., 6.);
                ui.menu_button(RichText::new("更多").size(13.5).color(pal.ink), |ui| {
                    if ui.button("导出").clicked() {
                        ui.close_menu();
                        if let Some(p) = rfd::FileDialog::new()
                            .set_file_name(format!("{id}.smlpack"))
                            .save_file()
                        {
                            self.plugin("export", vec![id.into(), p.display().to_string()]);
                        }
                    }
                    if ui.button("编辑副本").clicked() {
                        ui.close_menu();
                        if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                            self.plugin(
                                "unpack",
                                vec![
                                    id.into(),
                                    dir.join(format!("{id}-edit")).display().to_string(),
                                ],
                            );
                        }
                    }
                    if row["rollback"] == true && ui.button("回滚").clicked() {
                        ui.close_menu();
                        self.plugin("rollback", vec![id.into()]);
                    }
                    if row["activity_name"].is_string() && ui.button("收为辅助脚本").clicked()
                    {
                        ui.close_menu();
                        let pack = id.to_owned();
                        let digest = row["digest"].as_str().unwrap_or_default().to_owned();
                        self.start(move || {
                            service::dispatch(
                                "event_organize",
                                json!({"pack": pack, "digest": digest, "activity_name": ""}),
                            )
                        });
                    }
                    if row["installed"] == true && ui.button("卸载").clicked() {
                        ui.close_menu();
                        self.confirm = Some(json!({"uninstall":id}));
                    }
                });
            });
        });
    }
    fn community(&mut self, ui: &mut Ui) {
        let pal = controls::palette(ui);
        if ui
            .ctx()
            .input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::K))
        {
            ui.ctx()
                .memory_mut(|m| m.request_focus(egui::Id::new("community-search")));
        }
        controls::search(ui, &mut self.filter);
        ui.add_space(4.);
        ui.horizontal(|ui| {
            let seg_w = (ui.available_width() - 40.).max(140.);
            ui.allocate_ui(vec2(seg_w, 34.), |ui| {
                if let Some(mine) = controls::segmented(ui, self.mine, "发现", "我的活动") {
                    self.mine = mine;
                }
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if controls::icon_btn(ui, icon::ARROW_CLOCKWISE, "刷新本机活动", true) {
                    self.reload();
                }
            });
        });
        ui.add_space(4.);
        if self.mine {
            self.library(ui, false);
            return;
        }
        let items = activities(&self.online, &self.filter);
        if items.is_empty() {
            self.no_activities(ui);
            if self.filter.trim().is_empty() {
                ui.add_space(6.);
                ui.horizontal(|ui| {
                    if ui.add(primary(ui, "获取官方社区目录")).clicked() {
                        self.feed = community::OFFICIAL_FEED.into();
                        self.online.clear();
                        let src = self.feed.clone();
                        self.start_kind(JobKind::CommunityFeed, false, move || {
                            community::list(&src)
                        });
                    }
                });
            }
        }
        let mut group = "";
        for item in &items {
            if group != game(item) {
                group = game(item);
                controls::game_heading(ui, group);
            }
            let name = item["activity_name"].as_str().unwrap_or_default();
            let id = item["id"].as_str().unwrap_or_default();
            let hash = item["sha256"].as_str().unwrap_or_default();
            let local = self.rows.iter().find(|r| r["pack"] == id);
            let version = |v: &Value| {
                v["version"]
                    .as_str()
                    .and_then(|s| semver::Version::parse(s).ok())
            };
            let action = match local {
                None => "安装",
                Some(r) if version(item) > version(r) => "更新",
                _ => "已安装",
            };
            ui.push_id(id, |ui| {
                let expanded = self.expanded.as_deref() == Some(id);
                let date = item["start_date"]
                    .as_str()
                    .map(|d| format!("{d} 开始"))
                    .unwrap_or_else(|| "日期未公布".into());
                controls::card(ui, |ui| {
                    ui.horizontal(|ui| {
                        let right_w = if action == "已安装" { 68. } else { 54. };
                        let row_w = (ui.available_width() - right_w - 8.).max(100.);
                        ui.allocate_ui(vec2(row_w, 46.), |ui| {
                            if card_row_header(ui, icon::CALENDAR, name, &date, expanded) {
                                self.expanded = (!expanded).then(|| id.to_owned());
                            }
                        });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if action == "已安装" {
                                controls::status_chip(ui, pal.green_bg, pal.green, action);
                            } else if download::button(ui, action) {
                                self.plugin(
                                    "fetch",
                                    vec![self.feed.clone(), id.into(), hash.into()],
                                );
                            }
                        });
                    });
                    if self.expanded.as_deref() == Some(id) {
                        controls::hairline(ui);
                        caption(
                            ui,
                            format!("{id} · v{}", item["version"].as_str().unwrap_or_default()),
                        );
                        ui.add(egui::Label::new(RichText::new(hash).monospace()).wrap());
                    }
                });
            });
            ui.add_space(4.);
        }
        ui.add_space(10.);
        controls::card(ui, |ui| {
            section(ui, "社区来源", icon::GLOBE, |ui| {
                caption(ui, "仅安装可信来源的活动");
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut self.feed)
                            .desired_width(f32::INFINITY)
                            .hint_text("https://…/index.json"),
                    )
                    .changed()
                {
                    self.online.clear();
                }
                ui.horizontal_wrapped(|ui| {
                    if ui.add(primary(ui, "获取目录")).clicked() {
                        let src = self.feed.clone();
                        self.online.clear();
                        self.start_kind(JobKind::CommunityFeed, false, move || {
                            community::list(&src)
                        });
                    }
                    if controls::outlined_pill(ui, "官方社区", true, true).clicked() {
                        self.feed = community::OFFICIAL_FEED.into();
                        self.online.clear();
                        let src = self.feed.clone();
                        self.start_kind(JobKind::CommunityFeed, false, move || {
                            community::list(&src)
                        });
                    }
                    if controls::outlined_pill(ui, "本地目录", false, true).clicked()
                        && let Some(p) = rfd::FileDialog::new()
                            .add_filter("索引", &["json"])
                            .pick_file()
                    {
                        self.feed = p.display().to_string();
                        self.online.clear();
                    }
                });
            });
        });
    }
    fn yomori_card(&mut self, ui: &mut Ui) {
        let pal = controls::palette(ui);
        let busy = self.job.is_some();
        let queue_banner = assistance::queue_banner(self.connection_state.as_ref());
        let ready = assistance::ready_channel_ids(self.connection_state.as_ref());
        let mut launch_clicked = false;
        let mut refresh_clicked = false;
        let mut detail_clicked = false;
        let mut stop_queue_clicked = false;
        controls::card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Yomori").size(16.5).strong().color(pal.ink));
                let (chip_bg, chip_fg, chip_text) = if self.yomori_offline {
                    (pal.danger_bg, pal.danger, "离线")
                } else if queue_banner.is_some() {
                    (pal.orange_bg, pal.launch_orange, "队列中")
                } else if !ready.is_empty() {
                    (pal.green_bg, pal.green, "在线")
                } else {
                    (pal.surface, pal.muted, "等待连接")
                };
                controls::status_chip(ui, chip_bg, chip_fg, chip_text);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if controls::icon_btn(
                        ui,
                        icon::ARROW_CLOCKWISE,
                        "刷新 · 每 5 秒自动更新",
                        !busy,
                    ) {
                        refresh_clicked = true;
                    }
                    if self.connection_detail.is_some()
                        && controls::icon_btn(ui, icon::INFO, "主控详情", true)
                    {
                        detail_clicked = true;
                    }
                });
            });
            ui.add_space(4.);
            egui::Frame::new()
                .fill(pal.surface)
                .corner_radius(12)
                .inner_margin(egui::Margin::symmetric(12, 8))
                .show(ui, |ui| {
                    let full_w = ui.available_width();
                    ui.set_width(full_w);
                    let col_w = ((full_w - 17.) * 0.5).max(80.);
                    ui.horizontal(|ui| {
                        ui.allocate_ui_with_layout(
                            vec2(col_w, 38.),
                            egui::Layout::top_down(egui::Align::Min),
                            |ui| {
                                ui.set_min_width(col_w);
                                ui.spacing_mut().item_spacing.y = 2.;
                                ui.label(RichText::new("连接状态").size(12.).color(pal.muted));
                                if self.launching
                                    || self.connecting
                                    || (self.checking && self.connection.is_empty())
                                {
                                    ui.horizontal(|ui| {
                                        ui.spinner();
                                        ui.label(
                                            RichText::new(if self.launching {
                                                "启动中"
                                            } else if self.connecting {
                                                "连接中"
                                            } else {
                                                "检测中"
                                            })
                                            .size(14.)
                                            .color(pal.ink),
                                        );
                                    });
                                } else {
                                    let text = if self.connection.is_empty() {
                                        "—"
                                    } else {
                                        self.connection.as_str()
                                    };
                                    controls::left_label(
                                        ui,
                                        col_w,
                                        20.,
                                        RichText::new(text).size(14.).strong().color(pal.ink),
                                    )
                                    .on_hover_text(text);
                                }
                            },
                        );
                        let (div_r, _) =
                            ui.allocate_exact_size(vec2(1., 34.), egui::Sense::hover());
                        ui.painter().vline(
                            div_r.center().x,
                            div_r.y_range(),
                            egui::Stroke::new(1_f32, pal.border),
                        );
                        ui.allocate_ui_with_layout(
                            vec2(col_w, 38.),
                            egui::Layout::top_down(egui::Align::Min),
                            |ui| {
                                ui.set_min_width(col_w);
                                ui.spacing_mut().item_spacing.y = 2.;
                                ui.label(RichText::new("访问模式").size(12.).color(pal.muted));
                                let (mode_icon, mode_text, mode_color) = if self.full_access {
                                    (icon::SHIELD_WARNING, "完全访问", pal.launch_orange)
                                } else {
                                    (icon::SHIELD_CHECK, "标准模式", pal.ink)
                                };
                                controls::left_label(
                                    ui,
                                    col_w,
                                    20.,
                                    RichText::new(format!("{mode_icon} {mode_text}"))
                                        .size(14.)
                                        .strong()
                                        .color(mode_color),
                                );
                            },
                        );
                    });
                });
            if let Some(banner) = &queue_banner {
                ui.add_space(6.);
                egui::Frame::new()
                    .fill(pal.danger_bg)
                    .stroke(egui::Stroke::new(1_f32, pal.danger_border))
                    .corner_radius(12)
                    .inner_margin(egui::Margin::symmetric(12, 8))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.add(
                            egui::Label::new(
                                RichText::new(banner).size(13.5).color(pal.danger).strong(),
                            )
                            .wrap(),
                        );
                        ui.add_space(4.);
                        if controls::action_pill(
                            ui,
                            format!("{} 停止队列", icon::STOP),
                            pal.card_bg,
                            pal.danger_hover,
                            pal.danger,
                            Some(pal.danger_border),
                            !busy,
                        )
                        .clicked()
                        {
                            stop_queue_clicked = true;
                        }
                    });
            }
            if self.yomori_offline {
                ui.add_space(6.);
                if ui.add_enabled(!busy, primary(ui, "启动 Yomori")).clicked() {
                    launch_clicked = true;
                }
            }
        });
        if launch_clicked {
            self.launch_yomori();
        } else if refresh_clicked {
            self.check_yomori(false);
        } else if detail_clicked {
            self.detail = self.connection_detail.clone();
        } else if stop_queue_clicked {
            self.stop_yomori_queue(None);
        }
    }
    fn sml_run_inline(&mut self, ui: &mut Ui, target_id: &str, r: &Value) {
        let pack = r["pack"].as_str().unwrap_or("未命名活动");
        let title = self
            .rows
            .iter()
            .find(|row| row["pack"] == pack && row["digest"] == r["digest"])
            .and_then(|row| row["activity_name"].as_str())
            .filter(|name| !name.trim().is_empty())
            .unwrap_or(pack);
        if activity::compact(r) {
            let label = match (r["mode"] == "event_watch", r["state"] == "confirmed") {
                (true, true) => "演练结束",
                (false, true) => "流程结束",
                (true, false) => "演练已停止",
                (false, false) => "实机已停止",
            };
            let meta = activity::compact_meta(r);
            controls::disclosure(
                ui,
                ("history", target_id),
                &format!("{label} · {title}"),
                meta.as_deref(),
                |ui| {
                    activity::timing(ui, r);
                    Self::run_details_body(ui, target_id, pack, r);
                },
            );
            return;
        }
        activity::summary(ui, title, r);
        if self.compatibility && (r["route"] == "slow" || r["candidate"].is_string()) {
            ui.add_space(2.);
            ui.add_enabled_ui(self.job.is_none(), |ui| self.repair_actions(ui, r));
        }
        if r["state"] == "running"
            && r["can_cancel"] == true
            && r["stopping"] != true
            && ui
                .add_sized(
                    [ui.available_width(), 34.],
                    primary(ui, format!("{}  停止本次活动", icon::STOP)),
                )
                .clicked()
        {
            match monitor::request_stop(target_id, r) {
                Ok(()) => {
                    if let Some(entry) = self.runs.get_mut(target_id) {
                        entry["stopping"] = json!(true);
                    }
                    ui.ctx().request_repaint();
                }
                Err(e) => self.message = e.to_string(),
            }
            return;
        }
        controls::disclosure(ui, ("run", target_id), "技术详情", None, |ui| {
            Self::run_details_body(ui, target_id, pack, r);
        });
    }
    fn run_details_body(ui: &mut Ui, target_id: &str, pack: &str, r: &Value) {
        caption(ui, format!("目标 {target_id} · 活动包 {pack}"));
        let mut metrics = Vec::new();
        for (title, key) in [("节点", "node"), ("帧", "frames"), ("ms", "elapsed_ms")] {
            if !r[key].is_null() {
                metrics.push(format!("{title} {}", r[key].to_string().trim_matches('"')));
            }
        }
        if !metrics.is_empty() {
            caption(ui, metrics.join(" · "));
        }
        if let Some(t) = r.get("transition") {
            let status = match t["state"].as_str() {
                Some("waiting") => "等待",
                Some("matched") => "已切换",
                Some("timeout") => "切换超时",
                _ => "切换中止",
            };
            let target = t["to"]
                .as_str()
                .or_else(|| t["target"]["expected"][0].as_str())
                .unwrap_or("—");
            caption(
                ui,
                format!(
                    "{status} {target} · {} ms · 旧页 {} 帧",
                    t["elapsed_ms"], t["old_frames"]
                ),
            );
        }
        if let Some(reason) = r["reason"]
            .as_str()
            .filter(|s| *s != "cancelled by user" && *s != "confirmed")
        {
            caption(ui, reason);
        }
    }
    fn monitor(&mut self, ui: &mut Ui) {
        if self.last.elapsed() > Duration::from_millis(500) {
            self.last = Instant::now();
            self.refresh_runs();
        }
        self.refresh_overview_if_due();

        self.yomori_card(ui);
        ui.add_space(8.);

        let busy = self.job.is_some();
        let channels = self
            .connection_state
            .as_ref()
            .and_then(|s| s["channels"].as_array())
            .cloned()
            .unwrap_or_default();
        let can_connect = self
            .connection_state
            .as_ref()
            .is_some_and(|s| s["capabilities"]["connect"] == true);

        let ready_channels: Vec<(usize, Value)> = channels
            .iter()
            .enumerate()
            .filter(|(_, c)| assistance::is_channel_ready(c))
            .map(|(i, c)| (i, c.clone()))
            .collect();
        let offline_channels: Vec<(usize, Value)> = channels
            .iter()
            .enumerate()
            .filter(|(_, c)| !assistance::is_channel_ready(c))
            .map(|(i, c)| (i, c.clone()))
            .collect();

        let mut stop_channel: Option<String> = None;
        let mut connect_channel: Option<String> = None;
        let mut shown_run_ids = std::collections::BTreeSet::new();

        if !ready_channels.is_empty() || !offline_channels.is_empty() {
            controls::group_heading(ui, "副会话通道");
        }

        if !ready_channels.is_empty() {
            let pal = controls::palette(ui);
            for (index, c) in &ready_channels {
                let id = c["id"].as_str().unwrap_or_default().to_owned();
                let name = assistance::channel_label(c, *index);
                let dims = match (c["width"].as_u64(), c["height"].as_u64()) {
                    (Some(w), Some(h)) if w > 0 && h > 0 => format!("{w}×{h}"),
                    _ => String::new(),
                };
                let running_task = c.get("running_task").filter(|v| v.is_object());
                let windows = assistance::channel_window_lines(c);
                let enabled_tasks = assistance::channel_enabled_task_names(c);
                let sml_run = self.runs.get(&id).cloned();
                if sml_run.is_some() {
                    shown_run_ids.insert(id.clone());
                }

                ui.push_id(&id, |ui| {
                    controls::card(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.;
                            let dot_color = if running_task.is_some() {
                                pal.launch_orange
                            } else {
                                pal.green
                            };
                            let (dot_r, _) =
                                ui.allocate_exact_size(vec2(10., 32.), egui::Sense::hover());
                            ui.painter().circle_filled(dot_r.center(), 4., dot_color);
                            let right_reserve = if running_task.is_some() { 112. } else { 42. };
                            let width = (ui.available_width() - right_reserve).max(60.);
                            controls::left_label(
                                ui,
                                width,
                                32.,
                                RichText::new(&name).size(16.).strong().color(pal.ink),
                            )
                            .on_hover_text(format!("{name} · {id}"));
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if controls::icon_btn(
                                        ui,
                                        icon::DOTS_THREE,
                                        "通道详情 · 窗口与日常",
                                        true,
                                    ) {
                                        self.detail = Some(overview::details(
                                            &name,
                                            &id,
                                            &dims,
                                            running_task,
                                            &windows,
                                            &enabled_tasks,
                                        ));
                                    }
                                    if running_task.is_some()
                                        && controls::action_pill(
                                            ui,
                                            format!("{} 停止", icon::STOP),
                                            pal.danger_bg,
                                            pal.danger_hover,
                                            pal.danger,
                                            Some(pal.danger_border),
                                            !busy,
                                        )
                                        .on_hover_text("停止此通道")
                                        .clicked()
                                    {
                                        stop_channel = Some(id.clone());
                                    }
                                },
                            );
                        });
                        if let Some(rt) = running_task {
                            let task_name = rt["name"].as_str().unwrap_or("运行中");
                            let elapsed = rt["elapsed"]
                                .as_str()
                                .map(str::trim)
                                .filter(|s| !s.is_empty());
                            ui.horizontal(|ui| {
                                let name_w = (ui.available_width() - 84.).max(80.);
                                controls::left_label(
                                    ui,
                                    name_w,
                                    22.,
                                    RichText::new(task_name).size(14.).color(pal.ink),
                                )
                                .on_hover_text(task_name);
                                if let Some(el) = elapsed {
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            ui.label(
                                                RichText::new(format!("{} {el}", icon::CLOCK))
                                                    .size(13.)
                                                    .color(pal.launch_orange),
                                            );
                                        },
                                    );
                                }
                            });
                            if rt["type"] == "wrapper" {
                                caption(ui, "进程退出后释放队列");
                            }
                        } else if let Some(exe) = overview::foreground(c) {
                            ui.horizontal(|ui| {
                                controls::pill(ui, Some(icon::MONITOR), exe, pal.surface, pal.ink);
                            });
                        } else if sml_run.is_none() {
                            if enabled_tasks.is_empty() {
                                caption(ui, "空闲");
                            } else {
                                ui.label(
                                    RichText::new(format!(
                                        "空闲 · 待跑 {} 项",
                                        enabled_tasks.len()
                                    ))
                                    .size(13.5)
                                    .color(pal.muted),
                                )
                                .on_hover_text(enabled_tasks.join("、"));
                            }
                        }
                        if let Some(run) = sml_run {
                            controls::hairline(ui);
                            self.sml_run_inline(ui, &id, &run);
                        }
                    });
                });
                ui.add_space(6.);
            }
        }

        if !offline_channels.is_empty() {
            let pal = controls::palette(ui);
            for (index, c) in &offline_channels {
                let id = c["id"].as_str().unwrap_or_default().to_owned();
                let name = assistance::channel_label(c, *index);
                let dims = match (c["width"].as_u64(), c["height"].as_u64()) {
                    (Some(w), Some(h)) if w > 0 && h > 0 => format!("{w}×{h}"),
                    _ => String::new(),
                };
                let windows = assistance::channel_window_lines(c);
                let enabled_tasks = assistance::channel_enabled_task_names(c);
                let state = if c["state"] == "Connected" {
                    "连接中"
                } else {
                    "未连接"
                };
                ui.push_id(&id, |ui| {
                    controls::card(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.;
                            let (dot_r, _) =
                                ui.allocate_exact_size(vec2(10., 32.), egui::Sense::hover());
                            ui.painter().circle_filled(dot_r.center(), 4., pal.steel);
                            let right_reserve = if can_connect { 112. } else { 42. };
                            let width = (ui.available_width() - right_reserve).max(60.);
                            controls::left_label(
                                ui,
                                width,
                                32.,
                                RichText::new(&name).size(15.5).color(pal.muted),
                            )
                            .on_hover_text(format!("{name} · {id} · {state}"));
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if controls::icon_btn(
                                        ui,
                                        icon::DOTS_THREE,
                                        "通道详情 · 窗口与日常",
                                        true,
                                    ) {
                                        self.detail = Some(overview::details(
                                            &name,
                                            &id,
                                            &dims,
                                            None,
                                            &windows,
                                            &enabled_tasks,
                                        ));
                                    }
                                    if can_connect
                                        && controls::outlined_pill(
                                            ui,
                                            if state == "连接中" {
                                                state
                                            } else {
                                                "连接"
                                            },
                                            true,
                                            !busy,
                                        )
                                        .clicked()
                                    {
                                        connect_channel = Some(id.clone());
                                    }
                                },
                            );
                        });
                    });
                });
                ui.add_space(6.);
            }
        }

        let mut extra_runs: Vec<(String, Value)> = self
            .runs
            .iter()
            .filter(|(k, _)| !shown_run_ids.contains(*k))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        if !extra_runs.is_empty() {
            extra_runs.sort_by_key(|(_, r)| {
                (
                    r["state"] != "running",
                    std::cmp::Reverse(r["updated_ms"].as_u64()),
                )
            });
            ui.add_space(6.);
            ui.strong(format!("{}  活动记录", icon::CLOCK))
                .on_hover_text("每个目标保留最近一次，运行中置顶");
            for (target_id, run) in extra_runs {
                controls::card(ui, |ui| {
                    let label = channels
                        .iter()
                        .enumerate()
                        .find(|(_, c)| c["id"] == target_id)
                        .map(|(i, c)| assistance::channel_label(c, i))
                        .unwrap_or_else(|| target_id.clone());
                    let pal = controls::palette(ui);
                    ui.label(RichText::new(format!("{}  {label}", icon::MONITOR)).color(pal.muted));
                    self.sml_run_inline(ui, &target_id, &run);
                });
                ui.add_space(6.);
            }
        }

        if channels.is_empty() && self.runs.is_empty() && !self.checking && !self.yomori_offline {
            empty(ui, icon::PLUG, "暂无通道", "请在 Yomori 中创建通道");
        }

        if let Some(ch) = stop_channel {
            self.stop_yomori_queue(Some(ch));
        } else if let Some(ch) = connect_channel {
            self.connect_channel(ch);
        }
    }
    fn settings(&mut self, ui: &mut Ui) {
        controls::group_heading(ui, "常规与安全");
        controls::card(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.;
            if let Some(result) = controls::toggle(
                ui,
                "中断时交给 AI",
                "修复副本，复验后启用",
                &mut self.compatibility,
                crate::repair::configure,
            ) {
                self.message = result.err().map(|e| e.to_string()).unwrap_or_default();
            }
            controls::hairline(ui);
            if let Some(result) = controls::toggle(
                ui,
                "完全访问模式",
                "允许直控窗口，跳过本地审批",
                &mut self.full_access,
                |on| crate::repair::configure_access_mode(if on { "full" } else { "standard" }),
            ) {
                self.message = result.err().map(|e| e.to_string()).unwrap_or_default();
            }
            controls::hairline(ui);
            if let Some(result) = controls::toggle(
                ui,
                "桌面小人（2D 桌宠）",
                "在屏幕右下角显示护肝酱，默认开启",
                &mut self.pet_enabled,
                pet::configure_enabled,
            ) {
                self.message = result.err().map(|e| e.to_string()).unwrap_or_default();
            }
            controls::hairline(ui);
            if let Some(result) = controls::toggle(
                ui,
                "深色外观",
                "切换暗色主题（默认浅色）",
                &mut self.dark_mode,
                controls::configure_dark_mode,
            ) {
                if result.is_ok() {
                    ui.ctx().set_theme(if self.dark_mode {
                        egui::Theme::Dark
                    } else {
                        egui::Theme::Light
                    });
                }
                self.message = result.err().map(|e| e.to_string()).unwrap_or_default();
            }
        });
        ui.add_space(6.);
        self.updates.show(ui, self.standalone_pet);
        ui.add_space(6.);
        controls::group_heading(ui, "工具与接入");
        controls::card(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.;
            section(ui, "辅助脚本", icon::STACK, |ui| self.scripts(ui));
            controls::hairline(ui);
            section(ui, "插件打包", icon::PACKAGE, |ui| {
                ui.horizontal(|ui| {
                    ui.label("版本");
                    ui.add(egui::TextEdit::singleline(&mut self.edit_version).desired_width(120.));
                });
                if ui.button("选择根图…").clicked()
                    && let Some(p) = rfd::FileDialog::new()
                        .add_filter("graph.json", &["json"])
                        .pick_file()
                    && let Some(to) = rfd::FileDialog::new()
                        .set_file_name(format!(
                            "{}.smlpack",
                            p.parent()
                                .and_then(|d| d.file_name())
                                .unwrap_or_default()
                                .to_string_lossy()
                        ))
                        .save_file()
                {
                    self.plugin(
                        "pack",
                        vec![
                            p.display().to_string(),
                            self.edit_version.clone(),
                            to.display().to_string(),
                        ],
                    );
                }
            });
            controls::hairline(ui);
            section(ui, "高级", icon::FADERS_HORIZONTAL, |ui| {
                ui.horizontal_wrapped(|ui| {
                    if ui.button("注册 AI 客户端").clicked() {
                        self.start_kind(JobKind::McpRegister, false, || {
                            connect::install_target(None)
                        });
                    }
                    if ui.button("复制通用 MCP 配置").clicked() {
                        match connect::mcp_config(Some("standard"))
                            .and_then(|v| Ok(serde_json::to_string_pretty(&v)?))
                        {
                            Ok(text) => {
                                ui.ctx().copy_text(text);
                                self.message = "已复制通用配置".into();
                            }
                            Err(e) => self.message = e.to_string(),
                        }
                    }
                    if ui.button("复制全套 MCP 片段").clicked() {
                        match connect::mcp_config(Some("all"))
                            .and_then(|v| Ok(serde_json::to_string_pretty(&v)?))
                        {
                            Ok(text) => {
                                ui.ctx().copy_text(text);
                                self.message = "已复制全套配置".into();
                            }
                            Err(e) => self.message = e.to_string(),
                        }
                    }
                    if ui.button("为项目配置 MCP…").clicked()
                        && let Some(p) = rfd::FileDialog::new().pick_folder()
                    {
                        self.start_kind(JobKind::McpRegister, false, move || connect::setup(&p));
                    }
                });
                if let Ok(dir) = packs::home() {
                    caption(ui, dir.join("local/targets.json").display().to_string());
                }
            });
        });
    }
    fn brand_avatar(&mut self, ctx: &egui::Context) -> &egui::TextureHandle {
        self.brand_tex.get_or_insert_with(|| {
            let icon = app_icon();
            ctx.load_texture(
                "brand-avatar",
                egui::ColorImage::from_rgba_unmultiplied(
                    [icon.width as usize, icon.height as usize],
                    &icon.rgba,
                ),
                egui::TextureOptions::LINEAR,
            )
        })
    }
    fn panel(&mut self, ctx: &egui::Context) {
        let pal = Palette::for_mode(ctx.style().visuals.dark_mode);
        let busy = self.job.is_some();
        let narrow = ctx.screen_rect().width() < 380.;
        let avatar_id = self.brand_avatar(ctx).id();
        let mut toggle_theme = false;

        // Unified clean header bar
        egui::TopBottomPanel::top("topbar")
            .frame(
                egui::Frame::new()
                    .fill(pal.nav_bg)
                    .inner_margin(egui::Margin::symmetric(if narrow { 12 } else { 16 }, 9)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let (avatar_rect, _) =
                        ui.allocate_exact_size(vec2(26., 26.), egui::Sense::hover());
                    ui.painter().image(
                        avatar_id,
                        avatar_rect,
                        egui::Rect::from_min_max(egui::pos2(0., 0.), egui::pos2(1., 1.)),
                        Color32::WHITE,
                    );
                    ui.label(
                        RichText::new(TITLES[self.page])
                            .size(17.5)
                            .strong()
                            .color(pal.ink),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let (glyph, tip) = if self.dark_mode {
                            (icon::SUN, "切换浅色外观")
                        } else {
                            (icon::MOON, "切换深色外观")
                        };
                        if controls::icon_btn(ui, glyph, tip, true) {
                            toggle_theme = true;
                        }
                    });
                });
                let bottom_y = ui.max_rect().bottom() + 8.;
                ui.painter().hline(
                    ui.max_rect().x_range(),
                    bottom_y,
                    egui::Stroke::new(1_f32, pal.border),
                );
            });
        if toggle_theme {
            let next = !self.dark_mode;
            match controls::configure_dark_mode(next) {
                Ok(_) => {
                    self.dark_mode = next;
                    ctx.set_theme(if next {
                        egui::Theme::Dark
                    } else {
                        egui::Theme::Light
                    });
                }
                Err(e) => self.message = e.to_string(),
            }
        }

        egui::TopBottomPanel::bottom("nav")
            .frame(
                egui::Frame::new()
                    .fill(pal.nav_bg)
                    .inner_margin(egui::Margin::symmetric(12, 6)),
            )
            .show(ctx, |ui| {
                ui.painter().hline(
                    ui.max_rect().x_range(),
                    ui.cursor().top() - 5.,
                    egui::Stroke::new(1_f32, pal.border),
                );
                ui.horizontal(|ui| {
                    let width = (ui.available_width() - 2. * ui.spacing().item_spacing.x) / 3.;
                    for (i, name) in SHORT.iter().enumerate() {
                        if controls::nav_item(ui, width, ICONS[i], name, self.page == i) {
                            self.page = i;
                            if !busy {
                                self.reload();
                            }
                        }
                    }
                });
            });

        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(pal.canvas)
                    .inner_margin(egui::Margin::symmetric(if narrow { 12 } else { 14 }, 12)),
            )
            .show(ctx, |ui| {
                if !self.message.is_empty() {
                    let mut clear_msg = false;
                    let mut show_result = false;
                    egui::Frame::new()
                        .fill(pal.card_bg)
                        .stroke(egui::Stroke::new(1_f32, pal.border))
                        .corner_radius(14)
                        .inner_margin(egui::Margin::symmetric(12, 6))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                if busy {
                                    ui.spinner();
                                }
                                let reserve = if self.result.is_some() { 94. } else { 42. };
                                controls::left_label(
                                    ui,
                                    (ui.available_width() - reserve).max(60.),
                                    24.,
                                    RichText::new(&self.message).size(13.5).color(pal.ink),
                                )
                                .on_hover_text(&self.message);
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if !busy
                                            && controls::icon_btn(
                                                ui,
                                                icon::X_CIRCLE,
                                                "关闭提示",
                                                true,
                                            )
                                        {
                                            clear_msg = true;
                                        }
                                        if self.result.is_some()
                                            && ui
                                                .add(
                                                    egui::Button::new(
                                                        RichText::new("详情")
                                                            .size(13.5)
                                                            .color(pal.link_blue),
                                                    )
                                                    .frame(false),
                                                )
                                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                                .clicked()
                                        {
                                            show_result = true;
                                        }
                                    },
                                );
                            });
                        });
                    if show_result {
                        self.detail = self.result.clone();
                    }
                    if clear_msg {
                        self.message.clear();
                    }
                    ui.add_space(6.);
                }
                egui::ScrollArea::vertical()
                    .id_salt((self.page, self.mine))
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.add_enabled_ui(!busy || self.page == 0, |ui| match self.page {
                            0 => self.monitor(ui),
                            1 => self.community(ui),
                            _ => self.settings(ui),
                        });
                    });
            });
        let width = (ctx.screen_rect().width() - 40.).min(400.);
        if let Some(text) = &self.detail {
            let mut open = true;
            egui::Window::new("详情")
                .open(&mut open)
                .default_width(width)
                .max_width(width)
                .vscroll(true)
                .show(ctx, |ui| {
                    egui::Frame::new()
                        .fill(pal.surface)
                        .corner_radius(12)
                        .inner_margin(12)
                        .show(ui, |ui| {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(text).monospace().size(13.5).color(pal.ink),
                                )
                                .wrap(),
                            );
                        });
                });
            if !open {
                self.detail = None;
            }
        }
        if let Some(mut args) = self.confirm.clone() {
            egui::Window::new("确认操作")
                .collapsible(false)
                .default_width(width)
                .max_width(width)
                .vscroll(true)
                .show(ctx, |ui| {
                    ui.label(
                        RichText::new(if args["uninstall"].is_string() {
                            "卸载插件及回滚记录？"
                        } else if args["promote"].is_string() {
                            "启用复验过的修复版？不执行活动，新摘要需要重新批准。"
                        } else if args["stop_queue"] == true {
                            "请求 Yomori 停止正在运行的队列任务？"
                        } else {
                            "将发送真实输入。请核对目标和摘要。"
                        })
                        .size(15.5)
                        .strong(),
                    );
                    ui.add_space(4.);
                    egui::Frame::new()
                        .fill(pal.surface)
                        .corner_radius(12)
                        .inner_margin(10)
                        .show(ui, |ui| {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(serde_json::to_string_pretty(&args).unwrap())
                                        .monospace()
                                        .size(13.5)
                                        .color(pal.ink),
                                )
                                .wrap(),
                            );
                        });
                    ui.add_space(8.);
                    ui.horizontal(|ui| {
                        if ui.add_enabled(!busy, primary(ui, "确认本次操作")).clicked() {
                            self.confirm = None;
                            if let Some(id) = args["uninstall"].as_str() {
                                self.plugin("uninstall", vec![id.into()]);
                            } else if args["promote"].is_string() {
                                self.start(move || assistance::promote(&args));
                            } else if args["stop_queue"] == true {
                                let ch = args["channel"].as_str().map(str::to_owned);
                                self.start_kind(JobKind::StopQueue, false, move || {
                                    let api = Local::new()?;
                                    let mut req = json!({"action": "stop"});
                                    if let Some(ch) = ch {
                                        req["channel"] = json!(ch);
                                    }
                                    api.call("yomori_tasks", req)
                                });
                            } else {
                                self.target = args["target"].as_str().unwrap().into();
                                self.page = 0;
                                args["confirm_input"] = json!(true);
                                self.start(move || service::dispatch("event_execute", args));
                            }
                        }
                        if controls::outlined_pill(ui, "取消", false, true).clicked() {
                            self.confirm = None;
                        }
                    });
                });
        }
    }
}
fn card_row_header(ui: &mut Ui, glyph: &str, title: &str, sub: &str, expanded: bool) -> bool {
    let pal = controls::palette(ui);
    let (rect, resp) =
        ui.allocate_exact_size(vec2(ui.available_width(), 44.), egui::Sense::click());
    let p = ui.painter();
    let hover = ui.ctx().animate_bool_with_time(
        resp.id.with("hover"),
        resp.hovered() || resp.has_focus(),
        0.12,
    );
    if hover > 0.01 {
        p.rect_filled(
            rect.expand(4.),
            10.,
            Color32::TRANSPARENT.lerp_to_gamma(pal.surface, hover),
        );
    }
    let mid = rect.left_center();
    p.circle_filled(mid + vec2(17., 0.), 16., pal.surface);
    p.text(
        mid + vec2(17., 0.),
        egui::Align2::CENTER_CENTER,
        glyph,
        egui::FontId::proportional(17.),
        pal.link_blue,
    );
    let text = p.with_clip_rect(egui::Rect::from_min_max(
        rect.min + vec2(40., 0.),
        egui::pos2((rect.right() - 24.).max(rect.left() + 60.), rect.bottom()),
    ));
    text.text(
        mid + vec2(42., -9.),
        egui::Align2::LEFT_CENTER,
        title,
        egui::FontId::proportional(15.),
        pal.ink,
    );
    text.text(
        mid + vec2(42., 10.),
        egui::Align2::LEFT_CENTER,
        sub,
        egui::FontId::proportional(12.5),
        pal.muted,
    );
    p.text(
        rect.right_center() - vec2(8., 0.),
        egui::Align2::CENTER_CENTER,
        if expanded {
            icon::CARET_DOWN
        } else {
            icon::CARET_RIGHT
        },
        egui::FontId::proportional(14.),
        pal.muted,
    );
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(title)
        .clicked()
}
impl eframe::App for Desktop {
    fn on_exit(&mut self, _: Option<&eframe::glow::Context>) {
        if !self.standalone_pet && !self.blocks_close() && !std::thread::panicking() {
            self.pet_overlay = None;
            self.updates.commit_exit();
        }
    }

    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        if !self.standalone_pet && self.updates.startup(ctx) {
            return;
        }
        if !self.standalone_pet && self.tray.is_none() {
            self.tray = Some(tray::TrayIcon::spawn(ctx.clone(), self.pet_enabled));
            self.check_yomori(true);
        }
        let tray_hwnd = self.tray.as_ref().map_or(0, tray::TrayIcon::tray_hwnd);
        sync_native_window_icons(tray_hwnd);
        let actions = self
            .tray
            .as_ref()
            .map_or_else(Vec::new, tray::TrayIcon::poll);
        if !actions.is_empty() {
            self.updates.interrupted();
        }
        for action in actions {
            match action {
                tray::TrayAction::ShowManager => {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                    restore_process_windows(tray_hwnd);
                }
                tray::TrayAction::ShowPage(page) => {
                    self.page = page;
                    self.mine = false;
                    if self.job.is_none() {
                        self.reload();
                    }
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                    restore_process_windows(tray_hwnd);
                }
                tray::TrayAction::TogglePet => {
                    let next = !self.pet_enabled;
                    match pet::configure_enabled(next) {
                        Ok(_) => {
                            self.pet_enabled = next;
                            self.message.clear();
                        }
                        Err(e) => self.message = e.to_string(),
                    }
                }
                tray::TrayAction::Exit => {
                    if self.blocks_close() {
                        self.message = "请先停止活动，等释放完成再退出".into();
                        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                        restore_process_windows(tray_hwnd);
                    } else {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                }
            }
        }
        if !self.standalone_pet {
            if self.pet_enabled {
                let needs_spawn = self
                    .pet_overlay
                    .as_mut()
                    .is_none_or(|child| !child.is_alive());
                if needs_spawn {
                    match pet::OverlayChild::spawn(ctx.clone()) {
                        Ok(child) => self.pet_overlay = Some(child),
                        Err(e) => {
                            self.pet_enabled = false;
                            let _ = pet::configure_enabled(false);
                            self.message = format!("无法启动 2D 桌宠：{e}");
                        }
                    }
                }
            } else if self.pet_overlay.is_some() {
                self.pet_overlay = None;
            }
            let pet_events = self
                .pet_overlay
                .as_ref()
                .map_or_else(Vec::new, pet::OverlayChild::poll);
            if !pet_events.is_empty() {
                self.updates.interrupted();
            }
            for ev in pet_events {
                match ev {
                    pet::OverlayEvent::Show => {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                        restore_process_windows(tray_hwnd);
                    }
                    pet::OverlayEvent::Page(page) => {
                        self.page = page;
                        self.mine = false;
                        if self.job.is_none() {
                            self.reload();
                        }
                        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                        restore_process_windows(tray_hwnd);
                    }
                    pet::OverlayEvent::Mine => {
                        self.page = 1;
                        self.mine = true;
                        if self.job.is_none() {
                            self.reload();
                        }
                        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                        restore_process_windows(tray_hwnd);
                    }
                    pet::OverlayEvent::Hide => {
                        self.pet_enabled = false;
                        self.pet_overlay = None;
                        let _ = pet::configure_enabled(false);
                    }
                    pet::OverlayEvent::Exit => {
                        if self.blocks_close() {
                            self.message = "请先停止活动，等释放完成再退出".into();
                            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                            restore_process_windows(tray_hwnd);
                        } else {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                    }
                }
            }
            let blocked =
                self.blocks_close() || self.confirm.is_some() || self.connecting || self.launching;
            if self.updates.tick(ctx, blocked) {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                return;
            }
        }
        self.poll();
        let busy = self.blocks_close();
        if let Some(child) = &mut self.pet_overlay {
            child.set_busy(busy);
        }
        if let Some(tray) = &mut self.tray {
            tray.set_busy(busy);
            tray.set_pet_enabled(self.pet_enabled);
        }
        if self.job.is_some() || self.overview.is_some() || self.page == 0 {
            ctx.request_repaint_after(Duration::from_millis(180));
        }
        if busy && ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.message = "请先停止活动，等释放完成再退出".into();
        }
        self.panel(ctx);
    }
}

#[cfg(test)]
mod icon_tests {
    use super::*;

    #[test]
    fn embedded_app_icon_scales_to_64px_rgba() {
        let icon = icon_rgba_64(include_bytes!("../docs/assets/savemyliver-icon.png"));
        assert_eq!((icon.width, icon.height), (64, 64));
        assert_eq!(icon.rgba.len(), 64 * 64 * 4);
        assert!(icon.rgba.as_chunks::<4>().0.iter().any(|px| px[3] > 0));
    }
}
