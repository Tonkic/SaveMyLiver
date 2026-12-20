//! Native portrait manager. The desktop pet and the standalone manager share one UI.
use crate::{community, connect, monitor, packs, plugins, service};
use anyhow::Result;
use eframe::egui::{self, Color32, RichText, Ui, vec2};
use egui_phosphor::regular as icon;
use serde_json::{Value, json};
use std::{
    fs,
    sync::{
        Arc, OnceLock,
        mpsc::{self, Receiver},
    },
    time::{Duration, Instant},
};
mod assistance;
mod controls;
mod download;
use controls::{BLUE, activities, empty, game, section};
mod pet;
const INK: Color32 = Color32::from_gray(19);
const MUTED: Color32 = Color32::from_gray(101);
const SURFACE: Color32 = Color32::from_rgb(244, 245, 247);
const ICONS: [&str; 3] = [icon::PULSE, icon::COMPASS, icon::FADERS_HORIZONTAL];
const SHORT: [&str; 3] = ["监控", "社区", "设置"];
const TITLES: [&str; 3] = ["运行监控", "社区", "设置"];
fn app_icon() -> Arc<egui::IconData> {
    static ICON: OnceLock<Arc<egui::IconData>> = OnceLock::new();
    ICON.get_or_init(|| {
        eframe::icon_data::from_png_bytes(include_bytes!("../docs/assets/savemyliver-icon.png"))
            .expect("embedded SaveMyLiver PNG")
            .into()
    })
    .clone()
}
fn manager_window() -> egui::ViewportBuilder {
    egui::ViewportBuilder::default()
        .with_title("护肝酱 · SaveMyLiver")
        .with_icon(app_icon())
        .with_taskbar(true)
        .with_minimize_button(true)
        .with_inner_size([420., 680.])
        .with_min_inner_size([340., 460.])
}
fn theme(ctx: &egui::Context) {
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
    ctx.set_fonts(fonts);
    let mut style = (*ctx.style()).clone();
    let v = &mut style.visuals;
    *v = egui::Visuals::light();
    v.panel_fill = Color32::WHITE;
    v.window_fill = Color32::WHITE;
    v.extreme_bg_color = SURFACE;
    v.selection.bg_fill = Color32::from_gray(210);
    v.selection.stroke = egui::Stroke::new(1., INK);
    v.window_corner_radius = 16.into();
    v.hyperlink_color = INK;
    let w = &mut v.widgets;
    for (state, shade) in [
        (&mut w.noninteractive, 255),
        (&mut w.inactive, 242),
        (&mut w.hovered, 228),
        (&mut w.active, 210),
        (&mut w.open, 225),
    ] {
        state.weak_bg_fill = Color32::from_gray(shade);
        state.bg_fill = state.weak_bg_fill;
        state.bg_stroke = egui::Stroke::NONE;
        state.fg_stroke = egui::Stroke::new(1.4, INK);
        state.corner_radius = 16.into();
        state.expansion = 0.;
    }
    w.noninteractive.bg_stroke = egui::Stroke::new(1., Color32::from_gray(233));
    style.spacing.item_spacing = vec2(8., 10.);
    style.spacing.button_padding = vec2(12., 8.);
    style.spacing.interact_size.y = 32.;
    for f in style.text_styles.values_mut() {
        f.size += 3.;
    }
    ctx.set_theme(egui::Theme::Light);
    ctx.set_style_of(egui::Theme::Light, style);
}
pub fn open(companion: bool) -> Result<()> {
    // Detach only the GUI process's own console, not a calling shell.
    unsafe {
        use windows::Win32::System::Console::{FreeConsole, GetConsoleProcessList};
        if GetConsoleProcessList(&mut [0; 2]) == 1 {
            let _ = FreeConsole();
        }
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
            theme(&cc.egui_ctx);
            let desktop = Desktop::new();
            if companion {
                Ok(Box::new(pet::Companion::new(&cc.egui_ctx, desktop)?))
            } else {
                Ok(Box::new(desktop))
            }
        }),
    )
    .map_err(|e| anyhow::anyhow!("GUI: {e}"))
}
fn primary(text: impl Into<String>) -> egui::Button<'static> {
    egui::Button::new(RichText::new(text.into()).color(Color32::WHITE))
        .fill(INK)
        .min_size(vec2(88., 40.))
        .corner_radius(22)
}
fn caption(ui: &mut Ui, text: impl Into<String>) {
    ui.label(RichText::new(text.into()).size(13.).color(MUTED));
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
struct Desktop {
    page: usize,
    mine: bool,
    connection: String,
    connection_detail: Option<String>,
    connection_state: Option<Value>,
    checking: bool,
    connecting: bool,
    guides: Vec<Value>,
    rows: Vec<Value>,
    filter: String,
    expanded: Option<String>,
    compatibility: bool,
    full_access: bool,
    edit_version: String,
    target: String,
    targets: Vec<String>,
    feed: String,
    online: Vec<Value>,
    message: String,
    job: Option<Receiver<Result<Value>>>,
    last: Instant,
    run: Value,
    confirm: Option<Value>,
    detail: Option<String>,
    result: Option<String>,
}
impl Desktop {
    fn new() -> Self {
        let feed = std::env::current_exe()
            .unwrap_or_default()
            .with_file_name("community")
            .join("index.json");
        let mut s = Self {
            page: 0,
            mine: false,
            connection: String::new(),
            connection_detail: None,
            connection_state: None,
            checking: false,
            connecting: false,
            guides: Vec::new(),
            rows: vec![],
            filter: String::new(),
            expanded: None,
            full_access: crate::repair::access_mode().unwrap_or("standard") == "full",
            compatibility: crate::repair::enabled().unwrap_or(false),
            edit_version: "1.0.0".into(),
            target: String::new(),
            targets: vec![],
            feed: if feed.is_file() {
                feed.display().to_string()
            } else {
                String::new()
            },
            online: vec![],
            message: String::new(),
            job: None,
            last: Instant::now(),
            run: Value::Null,
            confirm: None,
            detail: None,
            result: None,
        };
        s.reload();
        if !s.feed.is_empty() {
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
        self.targets = targets().unwrap_or_else(|e| {
            self.message = e.to_string();
            vec![]
        });
        if !self.targets.contains(&self.target) {
            self.target = if self.targets.len() == 1 {
                self.targets[0].clone()
            } else {
                String::new()
            };
            self.run = Value::Null;
        }
    }
    fn start(&mut self, work: impl FnOnce() -> Result<Value> + Send + 'static) {
        if self.job.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.job = Some(rx);
        self.result = None;
        self.message = "处理中".into();
        std::thread::spawn(move || {
            let _ = tx.send(work());
        });
    }
    fn poll(&mut self) {
        let Some(rx) = &self.job else { return };
        let result = match rx.try_recv() {
            Ok(r) => r,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(_) => Err(anyhow::anyhow!("工作线程退出，请核对未决状态")),
        };
        self.job = None;
        if std::mem::take(&mut self.checking) {
            self.message.clear();
            if self.connecting {
                self.connecting = false;
                match result {
                    Ok(v) => {
                        self.connection_detail = serde_json::to_string_pretty(&v).ok();
                        self.connection = "已连接，正在复核…".into();
                        self.checking = true;
                        self.start(|| service::dispatch("game_targets", json!({})));
                    }
                    Err(e) => {
                        self.connection_detail = Some(format!("{e:#}"));
                        self.connection = "连接失败，请检查主控状态".into();
                    }
                }
                return;
            }
            match result {
                Ok(v) => {
                    self.connection_state = Some(v.clone());
                    self.connection_detail = serde_json::to_string_pretty(&v).ok();
                    self.reload();
                    self.connection = assistance::connection_summary(&v);
                    let ready = v["channels"].as_array().map_or(0, |rows| {
                        rows.iter()
                            .filter(|c| {
                                c["state"] == "Connected"
                                    && c["ready"] == true
                                    && c["online"] == true
                            })
                            .count()
                    });
                    if ready == 0 && !self.target.is_empty() && v["capabilities"]["connect"] == true
                    {
                        let target = self.target.clone();
                        self.connecting = true;
                        self.checking = true;
                        self.connection = "正在连接…".into();
                        self.start(move || {
                            service::dispatch("game_connect", json!({"target":target}))
                        });
                    }
                }
                Err(e) => {
                    self.connection_detail = Some(format!("{e:#}"));
                    self.connection = "检查失败，请确认主控已启动并开启 MCP。".into();
                }
            }
            return;
        }
        match result {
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
                    "请重启 PI".into()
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
            caption(ui, "尚未登记窗口");
            return;
        }
        let old = self.target.clone();
        egui::ComboBox::from_id_salt("target")
            .width(ui.available_width())
            .selected_text(if self.target.is_empty() {
                "选择窗口"
            } else {
                &self.target
            })
            .show_ui(ui, |ui| {
                for name in &self.targets {
                    ui.selectable_value(&mut self.target, name.clone(), name);
                }
            });
        if self.target != old {
            self.run = Value::Null;
        }
    }
    fn scripts(&mut self, ui: &mut Ui) {
        self.game_guides(ui);
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_sized([72., 36.], primary(format!("{} 导入", icon::PLUS)))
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
                crate::event::replay(serde_json::from_str(include_str!(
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
                ui.add_space(6.);
                ui.strong(group);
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
            if list_row(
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
                ui.push_id(id, |ui| {
                    if !scripts {
                        caption(ui, id);
                    }
                    self.actions(ui, id, row);
                });
            }
            ui.separator();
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
                    if ui.button("只读演练").clicked() {
                        self.page = 0;
                        let a = args.clone();
                        self.start(move || service::dispatch("event_watch", a));
                    }
                    if ui
                        .add(primary(if self.full_access {
                            "运行"
                        } else {
                            "运行…"
                        }))
                        .clicked()
                    {
                        if self.full_access {
                            self.page = 0;
                            let mut run_args = args;
                            run_args["confirm_input"] = json!(true);
                            self.start(move || service::dispatch("event_execute", run_args));
                        } else {
                            self.confirm = Some(args);
                        }
                    }
                });
            });
        }
        ui.horizontal_wrapped(|ui| {
            if ui.button("查看流程").clicked() {
                self.detail = Some(
                    plugins::get(id)
                        .and_then(|b| Ok(serde_json::to_string_pretty(&b.graphs)?))
                        .unwrap_or_else(|e| e.to_string()),
                );
            }
            ui.menu_button("更多", |ui| {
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
                if row["installed"] == true && ui.button("卸载").clicked() {
                    ui.close_menu();
                    self.confirm = Some(json!({"uninstall":id}));
                }
            });
        });
    }
    fn community(&mut self, ui: &mut Ui) {
        controls::search(ui, &mut self.filter);
        ui.horizontal(|ui| {
            for (mine, label) in [(false, "发现"), (true, "我的活动")] {
                let active = self.mine == mine;
                let resp = ui.add(
                    egui::Button::new(RichText::new(label).size(16.).color(if active {
                        INK
                    } else {
                        MUTED
                    }))
                    .frame(false),
                );
                if active {
                    ui.painter().rect_filled(
                        egui::Rect::from_center_size(resp.rect.center_bottom(), vec2(22., 3.)),
                        2.,
                        INK,
                    );
                }
                if resp.clicked() {
                    self.mine = mine;
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add(
                        egui::Button::new(RichText::new(icon::ARROW_CLOCKWISE).size(19.))
                            .frame(false),
                    )
                    .on_hover_text("刷新本机活动")
                    .clicked()
                {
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
        }
        let mut group = "";
        for item in &items {
            if group != game(item) {
                group = game(item);
                ui.add_space(6.);
                ui.strong(group);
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
                ui.horizontal(|ui| {
                    let w = (ui.available_width() - 64.).max(100.);
                    ui.allocate_ui(vec2(w, 62.), |ui| {
                        if list_row(ui, icon::CALENDAR, name, &date, expanded) {
                            self.expanded = (!expanded).then(|| id.to_owned());
                        }
                    });
                    if action == "已安装" {
                        caption(ui, action);
                    } else if download::button(ui, action) {
                        self.plugin("fetch", vec![self.feed.clone(), id.into(), hash.into()]);
                    }
                });
                if self.expanded.as_deref() == Some(id) {
                    caption(
                        ui,
                        format!("{id} · v{}", item["version"].as_str().unwrap_or_default()),
                    );
                    ui.add(egui::Label::new(RichText::new(hash).monospace()).wrap());
                }
            });
            ui.separator();
        }
        ui.add_space(12.);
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
            ui.horizontal(|ui| {
                if ui.button("本地目录").clicked()
                    && let Some(p) = rfd::FileDialog::new()
                        .add_filter("索引", &["json"])
                        .pick_file()
                {
                    self.feed = p.display().to_string();
                    self.online.clear();
                }
                if ui.add(primary("获取目录")).clicked() {
                    let src = self.feed.clone();
                    self.online.clear();
                    self.start(move || community::list(&src));
                }
            });
        });
    }
    fn monitor(&mut self, ui: &mut Ui) {
        if !self.targets.is_empty() {
            self.target_picker(ui);
        }
        if !self.target.is_empty() && self.last.elapsed() > Duration::from_millis(300) {
            self.last = Instant::now();
            self.run =
                monitor::latest(&self.target).unwrap_or_else(|e| json!({"reason":e.to_string()}));
        }
        if self.compatibility && (self.run["route"] == "slow" || self.run["candidate"].is_string())
        {
            ui.add_enabled_ui(self.job.is_none(), |ui| self.repair_actions(ui));
        }
        let r = &self.run;
        if r.is_null() {
            empty(
                ui,
                icon::PULSE,
                "还没有运行任务",
                if self.targets.is_empty() {
                    "请先让 AI 登记游戏窗口"
                } else if self.target.is_empty() {
                    "选择游戏窗口查看进度"
                } else {
                    "活动开始后，进度会显示在这里"
                },
            );
            ui.add_space(12.);
            ui.vertical_centered(|ui| {
                if ui.add_sized([154., 44.], primary("浏览社区")).clicked() {
                    self.page = 1;
                    self.mine = false;
                    self.reload();
                }
            });
            return;
        }
        if let Some(pack) = r["pack"].as_str() {
            let title = self
                .rows
                .iter()
                .find(|row| row["pack"] == pack && row["digest"] == r["digest"])
                .and_then(|row| row["activity_name"].as_str())
                .unwrap_or(pack);
            ui.strong(title);
        }
        let state = match r["state"].as_str() {
            Some("running") if r["stopping"] == true => "正在停止，等待本次操作结束…",
            Some("running") => "运行中",
            Some("stale") => "记录未更新，请核对运行状态",
            Some("stopped") => "已停止",
            Some("confirmed") => "流程已结束",
            Some("handoff") if r["route"] == "slow" => "活动已中断",
            Some("handoff") => "已到交接点",
            _ => "状态未知",
        };
        ui.label(RichText::new(state).size(17.));
        if r["state"] == "running"
            && r["can_cancel"] == true
            && r["stopping"] != true
            && ui
                .add_sized(
                    [ui.available_width(), 44.],
                    primary(format!("{}  停止本次", icon::STOP)),
                )
                .clicked()
        {
            match monitor::request_stop(&self.target, r) {
                Ok(()) => {
                    self.run["stopping"] = json!(true);
                    ui.ctx().request_repaint();
                }
                Err(e) => self.message = e.to_string(),
            }
            return;
        }
        for (title, key) in [
            ("节点", "node"),
            ("帧数", "frames"),
            ("耗时 ms", "elapsed_ms"),
        ] {
            if !r[key].is_null() {
                ui.horizontal_wrapped(|ui| {
                    caption(ui, title);
                    ui.strong(r[key].to_string().trim_matches('"'));
                });
            }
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
        ui.separator();
        if let Some(actions) = r["actions"].as_array() {
            for step in actions {
                ui.horizontal_wrapped(|ui| {
                    caption(ui, format!("{} ms", step["elapsed_ms"]));
                    ui.label(step["node"].as_str().unwrap_or("—"));
                    ui.label(step["skill"].as_str().unwrap_or("—"));
                });
            }
        }
    }
    fn settings(&mut self, ui: &mut Ui) {
        if let Some(result) = controls::toggle(
            ui,
            "中断时交给 AI",
            "AI 修改活动副本，复验后再启用",
            &mut self.compatibility,
            crate::repair::configure,
        ) {
            self.message = result.err().map(|e| e.to_string()).unwrap_or_default();
        }
        if let Some(result) = controls::toggle(
            ui,
            "完全访问模式",
            "放权给 Agent：直控主控与窗口、管理插件并跳过本地审批",
            &mut self.full_access,
            |on| crate::repair::configure_access_mode(if on { "full" } else { "standard" }),
        ) {
            self.message = result.err().map(|e| e.to_string()).unwrap_or_default();
        }
        ui.separator();
        if list_row(
            ui,
            icon::PLUG,
            "Yomori",
            if self.connecting {
                "正在连接…"
            } else if self.checking {
                "正在检查…"
            } else if self.connection.is_empty() {
                "检查连接"
            } else {
                "重新检查"
            },
            false,
        ) {
            self.connection.clear();
            self.checking = true;
            self.start(|| service::dispatch("game_targets", json!({})));
            self.message.clear();
        }
        if !self.connection.is_empty() {
            caption(ui, &self.connection);
            if ui.small_button("连接详情").clicked() {
                self.detail = self.connection_detail.clone();
            }
            if !self.checking && !self.connecting {
                let channels = self
                    .connection_state
                    .as_ref()
                    .and_then(|state| state["channels"].as_array())
                    .cloned()
                    .unwrap_or_default();
                let can_connect = self
                    .connection_state
                    .as_ref()
                    .is_some_and(|state| state["capabilities"]["connect"] == true);
                let ready = channels
                    .iter()
                    .filter(|c| {
                        c["state"] == "Connected" && c["ready"] == true && c["online"] == true
                    })
                    .count();
                if ready == 0 && channels.len() > 1 && can_connect {
                    ui.horizontal_wrapped(|ui| {
                        for (index, channel) in channels.iter().enumerate() {
                            if ui.small_button(format!("连接通道 {}", index + 1)).clicked()
                                && let Some(id) = channel["id"].as_str()
                            {
                                let id = id.to_owned();
                                self.connecting = true;
                                self.checking = true;
                                self.connection = "正在连接…".into();
                                self.start(move || {
                                    service::dispatch("game_connect", json!({"channel_id":id}))
                                });
                                break;
                            }
                        }
                    });
                }
            }
        }
        ui.separator();
        section(ui, "辅助脚本", icon::STACK, |ui| self.scripts(ui));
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
        section(ui, "高级", icon::FADERS_HORIZONTAL, |ui| {
            if ui.button("为其他 PI 项目配置 MCP…").clicked()
                && let Some(p) = rfd::FileDialog::new().pick_folder()
            {
                self.start(move || connect::setup(&p));
            }
            if let Ok(dir) = packs::home() {
                caption(ui, dir.join("local/targets.json").display().to_string());
            }
        });
    }
    fn panel(&mut self, ctx: &egui::Context) {
        let busy = self.job.is_some();
        egui::TopBottomPanel::bottom("nav")
            .frame(
                egui::Frame::new()
                    .fill(Color32::WHITE)
                    .inner_margin(egui::Margin::symmetric(14, 8)),
            )
            .show(ctx, |ui| {
                ui.painter().hline(
                    ui.max_rect().x_range(),
                    ui.cursor().top() - 7.,
                    egui::Stroke::new(1., Color32::from_gray(236)),
                );
                ui.horizontal(|ui| {
                    let width = (ui.available_width() - 2. * ui.spacing().item_spacing.x) / 3.;
                    for (i, name) in SHORT.iter().enumerate() {
                        let (r, response) =
                            ui.allocate_exact_size(vec2(width, 54.), egui::Sense::click());
                        if response
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .clicked()
                        {
                            self.page = i;
                            if !busy {
                                self.reload();
                            }
                        }
                        let active = self.page == i;
                        let ink = if active { BLUE } else { MUTED };
                        for (text, dy, size) in [(ICONS[i], -9., 24.), (*name, 14., 12.)] {
                            ui.painter().text(
                                r.center() + vec2(0., dy),
                                egui::Align2::CENTER_CENTER,
                                text,
                                egui::FontId::proportional(size),
                                ink,
                            );
                        }
                    }
                });
            });
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(Color32::WHITE).inner_margin(22))
            .show(ctx, |ui| {
                ui.vertical_centered(|ui| {
                    ui.label(RichText::new(TITLES[self.page]).size(19.).strong());
                });
                if !self.message.is_empty() {
                    ui.horizontal_wrapped(|ui| {
                        if busy {
                            ui.spinner();
                        }
                        caption(ui, &self.message);
                        if self.result.is_some() && ui.small_button("详情").clicked() {
                            self.detail = self.result.clone();
                        }
                    });
                }
                ui.add_space(10.);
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
        let width = (ctx.screen_rect().width() - 52.).min(420.);
        if let Some(text) = &self.detail {
            let mut open = true;
            egui::Window::new("详情")
                .open(&mut open)
                .default_width(width)
                .max_width(width)
                .vscroll(true)
                .show(ctx, |ui| {
                    ui.add(egui::Label::new(RichText::new(text).monospace()).wrap());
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
                    ui.label(if args["uninstall"].is_string() {
                        "卸载插件及回滚记录？"
                    } else if args["promote"].is_string() {
                        "启用复验过的修复版？不执行活动，新摘要需要重新批准。"
                    } else {
                        "将发送真实输入。请核对目标和摘要。"
                    });
                    ui.add(
                        egui::Label::new(
                            RichText::new(serde_json::to_string_pretty(&args).unwrap()).monospace(),
                        )
                        .wrap(),
                    );
                    ui.horizontal(|ui| {
                        if ui.button("取消").clicked() {
                            self.confirm = None;
                        }
                        if ui.add_enabled(!busy, primary("确认本次操作")).clicked() {
                            self.confirm = None;
                            if let Some(id) = args["uninstall"].as_str() {
                                self.plugin("uninstall", vec![id.into()]);
                            } else if args["promote"].is_string() {
                                self.start(move || assistance::promote(&args));
                            } else {
                                self.target = args["target"].as_str().unwrap().into();
                                self.page = 0;
                                args["confirm_input"] = json!(true);
                                self.start(move || service::dispatch("event_execute", args));
                            }
                        }
                    });
                });
        }
    }
}
fn list_row(ui: &mut Ui, glyph: &str, title: &str, sub: &str, expanded: bool) -> bool {
    let (rect, resp) =
        ui.allocate_exact_size(vec2(ui.available_width(), 62.), egui::Sense::click());
    let p = ui.painter();
    if resp.hovered() {
        p.rect_filled(rect, 12., SURFACE);
    }
    let mid = rect.left_center();
    p.text(
        mid + vec2(22., 0.),
        egui::Align2::CENTER_CENTER,
        glyph,
        egui::FontId::proportional(26.),
        INK,
    );
    let text = p.with_clip_rect(rect.shrink2(vec2(34., 0.)));
    text.text(
        mid + vec2(50., -10.),
        egui::Align2::LEFT_CENTER,
        title,
        egui::FontId::proportional(17.),
        INK,
    );
    text.text(
        mid + vec2(50., 12.),
        egui::Align2::LEFT_CENTER,
        sub,
        egui::FontId::proportional(13.),
        MUTED,
    );
    p.text(
        rect.right_center() - vec2(16., 0.),
        egui::Align2::CENTER_CENTER,
        if expanded {
            icon::CARET_DOWN
        } else {
            icon::CARET_RIGHT
        },
        egui::FontId::proportional(16.),
        MUTED,
    );
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(title)
        .clicked()
}
impl eframe::App for Desktop {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.poll();
        if self.job.is_some() || self.page == 0 {
            ctx.request_repaint_after(Duration::from_millis(180));
        }
        if self.job.is_some() && ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.message = "请先停止活动，等释放完成再退出".into();
        }
        self.panel(ctx);
    }
}
