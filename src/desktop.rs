//! Native desktop shell. It never owns a game window or captures a desktop.
use crate::{community, connect, monitor, packs, plugins, service};
use anyhow::Result;
use eframe::egui::{self, Color32, RichText, Ui};
use serde_json::{Value, json};
use std::{
    fs,
    sync::mpsc::{self, Receiver},
    time::{Duration, Instant},
};
const ACCENT: Color32 = Color32::from_rgb(96, 226, 193);
const MUTED: Color32 = Color32::from_rgb(161, 177, 198);
const NAV: [&str; 4] = ["插件库", "社区目录", "运行监控", "接入与设置"];
use egui_phosphor::regular as icon;
const ICONS: [&str; 4] = [
    icon::PUZZLE_PIECE,
    icon::COMPASS,
    icon::PULSE,
    icon::GEAR_SIX,
];
const SHORT: [&str; 4] = ["插件", "社区", "监控", "设置"];
fn app_icon() -> std::sync::Arc<egui::IconData> {
    static ICON: std::sync::OnceLock<std::sync::Arc<egui::IconData>> = std::sync::OnceLock::new();
    ICON.get_or_init(|| {
        eframe::icon_data::from_png_bytes(include_bytes!("../docs/assets/savemyliver-icon.png"))
            .expect("embedded SaveMyLiver PNG")
            .into()
    })
    .clone()
}
mod pet;
fn manager_window() -> egui::ViewportBuilder {
    egui::ViewportBuilder::default()
        .with_title("护肝酱 · SaveMyLiver")
        .with_icon(app_icon())
        .with_taskbar(true)
        .with_minimize_button(true)
        .with_inner_size([1020., 690.])
        .with_min_inner_size([790., 540.])
}
pub fn open(companion: bool) -> Result<()> {
    // Detach only a console created for this GUI process, never the calling shell.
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
            let ctx = &cc.egui_ctx;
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
            style.visuals = egui::Visuals::dark();
            style.visuals.panel_fill = Color32::from_rgb(15, 21, 31);
            style.visuals.window_fill = Color32::from_rgb(26, 34, 48);
            style.visuals.selection.bg_fill = Color32::from_rgb(25, 78, 76);
            style.visuals.window_corner_radius = 14.into();
            style.visuals.widgets.inactive.weak_bg_fill = Color32::from_rgb(40, 53, 72);
            style.visuals.widgets.hovered.weak_bg_fill = Color32::from_rgb(54, 73, 96);
            style.visuals.widgets.inactive.corner_radius = 9.into();
            style.visuals.widgets.hovered.corner_radius = 9.into();
            style.visuals.widgets.active.corner_radius = 9.into();
            style.spacing.item_spacing = egui::vec2(9., 12.);
            style.spacing.button_padding = egui::vec2(12., 8.);
            for f in style.text_styles.values_mut() {
                f.size += 2.;
            }
            ctx.set_style(style);
            let desktop = Desktop::new();
            if companion {
                Ok(Box::new(pet::Companion::new(ctx, desktop)?))
            } else {
                Ok(Box::new(desktop))
            }
        }),
    )
    .map_err(|e| anyhow::anyhow!("GUI: {e}"))
}
struct Desktop {
    page: usize,
    rows: Vec<Value>,
    filter: String,
    compatibility: bool,
    edit_version: String,
    target: String,
    feed: String,
    online: Vec<Value>,
    message: String,
    job: Option<Receiver<Result<Value>>>,
    last: Instant,
    run: Value,
    confirm: Option<Value>,
    detail: Option<String>,
}
impl Desktop {
    fn new() -> Self {
        let feed = std::env::current_exe()
            .unwrap_or_default()
            .with_file_name("community")
            .join("index.json");
        let mut s = Self {
            page: 0,
            rows: vec![],
            filter: String::new(),
            compatibility: crate::repair::enabled().unwrap_or(false),
            edit_version: "1.0.0".into(),
            target: String::new(),
            feed: if feed.exists() {
                feed.display().to_string()
            } else {
                String::new()
            },
            online: vec![],
            message: "就绪".into(),
            job: None,
            last: Instant::now(),
            run: Value::Null,
            confirm: None,
            detail: None,
        };
        s.reload();
        s
    }
    fn reload(&mut self) {
        match plugins::list() {
            Ok(v) => self.rows = v["packs"].as_array().cloned().unwrap_or_default(),
            Err(e) => {
                self.rows.clear();
                self.message = e.to_string();
            }
        }
    }
    fn start(&mut self, work: impl FnOnce() -> Result<Value> + Send + 'static) {
        if self.job.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.job = Some(rx);
        self.message = "处理中…".into();
        std::thread::spawn(move || {
            let _ = tx.send(work());
        });
    }
    fn poll(&mut self) {
        if let Some(rx) = &self.job {
            match rx.try_recv() {
                Ok(v) => {
                    self.job = None;
                    match v {
                        Ok(v) if v.is_array() => {
                            self.online = v.as_array().unwrap().clone();
                            self.message = format!("目录中有 {} 个插件", self.online.len());
                        }
                        Ok(v) => {
                            self.message = if let Some(r) = v["reason"].as_str() {
                                format!("运行返回 · {r}")
                            } else {
                                "操作完成 · 查看结果了解详情".into()
                            };
                            self.detail =
                                Some(serde_json::to_string_pretty(&v).unwrap_or_default());
                            self.reload();
                        }
                        Err(e) => self.message = format!("操作停止 · {e:#}"),
                    }
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.job = None;
                    self.message = "工作线程退出，请核对未决状态".into()
                }
                _ => {}
            }
        }
    }
    fn plugin(&mut self, cmd: &str, params: Vec<String>) {
        let mut args = vec![cmd.to_owned()];
        args.extend(params);
        self.start(move || plugins::command(&args));
    }
    fn library(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.filter)
                    .hint_text("查找插件")
                    .desired_width(155.),
            );
            if ui
                .button(RichText::new(icon::ARROW_CLOCKWISE).size(18.))
                .on_hover_text("刷新")
                .clicked()
            {
                self.reload();
            }
            for (text, op) in [("导入", "install"), ("更新", "update")] {
                if ui.button(text).clicked()
                    && let Some(p) = rfd::FileDialog::new()
                        .add_filter("插件或旧图", &["smlpack", "json"])
                        .pick_file()
                {
                    self.plugin(op, vec![p.display().to_string()]);
                }
            }
            if ui.button(format!("{}  离线示例", icon::FLASK)).clicked() {
                self.start(|| {
                    crate::event::replay(serde_json::from_str(include_str!(
                        "../examples/replay.json"
                    ))?)
                });
            }
        });
        ui.horizontal(|ui| {
            ui.label("目标");
            ui.add(
                egui::TextEdit::singleline(&mut self.target)
                    .desired_width(160.)
                    .hint_text("本机别名"),
            );
        });
        if self.rows.is_empty() {
            ui.label("尚无插件。导入 .smlpack 或打开社区目录。");
        }
        for row in self.rows.clone() {
            let id = row["pack"].as_str().unwrap_or("").to_owned();
            if !id.contains(&self.filter) {
                continue;
            }
            egui::Frame::new().fill(Color32::from_rgb(26, 35, 49)).corner_radius(14).inner_margin(16)
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new(if row["visual"]==true {icon::PULSE} else {icon::PACKAGE}).size(22.).color(ACCENT)).on_hover_text(if row["visual"]==true {"窗口活动"} else {"离线回放"});
                        ui.label(RichText::new(&id).size(17.).strong());
                        ui.colored_label(
                            MUTED,
                            if row["installed"] == true {
                                format!("v{}", row["version"].as_str().unwrap_or(""))
                            } else {
                                "本地".into()
                            },
                        );
                        let deps=row["dependencies"].as_object().map_or(0,|m|m.len());
                        if deps>0 {ui.colored_label(MUTED,format!("{deps} 依赖"));}
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center),|ui| {
                        ui.menu_button(RichText::new(icon::DOTS_THREE).size(20.),|ui| {
                        if ui.button("查看流程").clicked() {
                            ui.close_menu();
                            self.detail = Some(
                                plugins::get(&id)
                                    .and_then(|b| Ok(serde_json::to_string_pretty(&b.graphs)?))
                                    .unwrap_or_else(|e| e.to_string()),
                            );
                        }
                        if ui.button("导出").clicked()
                            && let Some(p) = rfd::FileDialog::new()
                                .set_file_name(format!("{id}.smlpack"))
                                .save_file()
                        {
                            self.plugin("export", vec![id.clone(), p.display().to_string()]);
                        }
                        if ui.button("编辑副本").clicked()
                            && let Some(p) = rfd::FileDialog::new().pick_folder()
                        {
                            let dir = p.join(format!("{id}-edit"));
                            self.plugin("unpack", vec![id.clone(), dir.display().to_string()]);
                        }
                        if row["rollback"] == true && ui.button("回滚").clicked() {
                            self.plugin("rollback", vec![id.clone()]);
                        }
                        if row["installed"] == true && ui.button("卸载").clicked() {
                            self.confirm = Some(json!({"uninstall":id}));
                        }
                        }).response.on_hover_text("更多");
                        if row["visual"] == true {
                            ui.add_enabled_ui(!self.target.is_empty(), |ui| {
                                let args =
                                    json!({"target":self.target,"pack":id,"digest":row["digest"]});
                                if ui.button(format!("{} 演练",icon::EYE)).on_hover_text("只读，不发送输入").clicked() {
                                    self.page = 2;
                                    let a = args.clone();
                                    self.start(move || service::dispatch("event_watch", a));
                                }
                                if ui.button(RichText::new(format!("{} 运行",icon::PLAY)).color(ACCENT)).clicked() {
                                    self.confirm = Some(args);
                                }
                            });
                        }
                        });
                    });
                });
        }
    }
    fn community(&mut self, ui: &mut Ui) {
        ui.colored_label(MUTED, "仅安装可信来源的插件");
        ui.add(
            egui::TextEdit::singleline(&mut self.feed)
                .desired_width(f32::INFINITY)
                .hint_text("https://…/index.json"),
        );
        ui.horizontal(|ui| {
            if ui.button("本地目录").clicked()
                && let Some(p) = rfd::FileDialog::new()
                    .add_filter("索引", &["json"])
                    .pick_file()
            {
                self.feed = p.display().to_string();
                self.online.clear();
            }
            if ui.button("获取目录").clicked() {
                self.online.clear();
                let src = self.feed.clone();
                self.start(move || community::list(&src));
            }
        });
        for e in self.online.clone() {
            ui.group(|ui| {
                ui.horizontal(|ui| {
                    let id = e["id"].as_str().unwrap_or_default();
                    ui.strong(id);
                    ui.label(e["version"].as_str().unwrap_or_default());
                    if ui
                        .add_enabled(
                            e["available"] == true,
                            egui::Button::new(if e["local"].is_null() {
                                "安装"
                            } else if e["available"] == true {
                                "更新"
                            } else {
                                "已是当前或更高版本"
                            }),
                        )
                        .clicked()
                    {
                        self.plugin(
                            "fetch",
                            vec![
                                self.feed.clone(),
                                id.to_string(),
                                e["sha256"].as_str().unwrap_or_default().to_string(),
                            ],
                        );
                        self.online.clear();
                    }
                });
                ui.monospace(e["sha256"].as_str().unwrap_or_default());
            });
        }
    }
    fn monitor(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.label("目标别名");
            if ui.text_edit_singleline(&mut self.target).changed() {
                self.run = Value::Null;
            }
        });
        if !self.target.is_empty() && self.last.elapsed() > Duration::from_millis(300) {
            self.last = Instant::now();
            self.run =
                monitor::latest(&self.target).unwrap_or_else(|e| json!({"reason":e.to_string()}));
        }
        let r = &self.run;
        if r.is_null() {
            ui.colored_label(MUTED, "暂无运行记录");
            return;
        }
        ui.horizontal_wrapped(|ui| {
            for (label, k) in [
                ("状态", "state"),
                ("插件", "pack"),
                ("当前节点", "node"),
                ("帧数", "frames"),
                ("耗时 ms", "elapsed_ms"),
            ] {
                ui.group(|ui| {
                    ui.colored_label(MUTED, label);
                    ui.label(
                        RichText::new(r[k].to_string().trim_matches('"'))
                            .size(19.)
                            .color(ACCENT),
                    );
                });
            }
        });
        ui.label(r["reason"].as_str().unwrap_or("正在监控"));
        ui.separator();
        ui.heading("最近动作");
        if let Some(actions) = r["actions"].as_array() {
            for step in actions {
                ui.horizontal(|ui| {
                    ui.colored_label(MUTED, format!("{} ms", step["elapsed_ms"]));
                    ui.label(step["node"].as_str().unwrap_or("—"));
                    ui.colored_label(ACCENT, step["skill"].as_str().unwrap_or("—"));
                })
                .response
                .on_hover_text(step.to_string());
            }
        }
    }
    fn settings(&mut self, ui: &mut Ui) {
        ui.heading("快慢系统");
        if ui
            .checkbox(&mut self.compatibility, "兼容模式")
            .on_hover_text("识别中断后交给 Agent 修复，不重发动作或自动授权。")
            .changed()
        {
            if let Err(e) = crate::repair::configure(self.compatibility) {
                self.compatibility = !self.compatibility;
                self.message = e.to_string();
            } else {
                self.message = "设置已保存，下次运行生效".into();
            }
        }
        ui.separator();
        ui.heading("插件打包");
        ui.horizontal(|ui| {
            ui.label("新版本");
            ui.add(egui::TextEdit::singleline(&mut self.edit_version).desired_width(120.));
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
        ui.separator();
        ui.heading("连接 Agent");
        if ui
            .button("一键配置 MCP…")
            .on_hover_text("选择 PI 项目。备份并合并 .pi/mcp.json 后重启宿主。")
            .clicked()
            && let Some(p) = rfd::FileDialog::new().pick_folder()
        {
            self.start(move || connect::setup(&p));
        }
        if ui.button("检查 Yomori").clicked() {
            self.start(|| service::dispatch("game_targets", json!({})));
        }
        if let Ok(dir) = packs::home() {
            ui.small("本机配置")
                .on_hover_text(dir.join("local/targets.json").display().to_string());
        }
    }
}
impl eframe::App for Desktop {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        self.poll();
        ctx.request_repaint_after(Duration::from_millis(180));
        let busy = self.job.is_some();
        if busy && ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.message = "请先停止活动，等释放完成再退出".into();
        }
        egui::SidePanel::left("nav")
            .exact_width(112.)
            .frame(
                egui::Frame::new()
                    .fill(Color32::from_rgb(21, 29, 42))
                    .inner_margin(12),
            )
            .resizable(false)
            .show(ctx, |ui| {
                ui.add_space(14.);
                ui.vertical_centered(|ui| {
                    ui.heading(RichText::new("护肝酱").size(21.).color(ACCENT));
                });
                ui.add_space(18.);
                for (i, label) in SHORT.iter().enumerate() {
                    let active = self.page == i;
                    let title = RichText::new(format!("{}   {label}", ICONS[i]))
                        .size(17.)
                        .color(if active { ACCENT } else { MUTED });
                    if ui
                        .add_sized(
                            [ui.available_width(), 44.],
                            egui::Button::new(title).fill(if active {
                                Color32::from_rgb(28, 62, 66)
                            } else {
                                Color32::TRANSPARENT
                            }),
                        )
                        .on_hover_text(NAV[i])
                        .clicked()
                    {
                        self.page = i;
                    }
                }
                ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
                    ui.add_space(15.);
                    if ui
                        .button(
                            RichText::new(format!("{} 停止", icon::STOP)).color(Color32::LIGHT_RED),
                        )
                        .on_hover_text("停止活动")
                        .clicked()
                    {
                        self.message = match packs::home().and_then(|h| {
                            fs::create_dir_all(&h)?;
                            fs::File::create_new(h.join("STOP"))?;
                            Ok(())
                        }) {
                            Ok(_) => "已请求停止。核对释放后手动移除 STOP。".into(),
                            Err(e) => e.to_string(),
                        };
                    }
                });
            });
        egui::TopBottomPanel::bottom("status").show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                if busy {
                    ui.spinner();
                }
                ui.label(&self.message);
            });
        });
        egui::CentralPanel::default()
            .frame(egui::Frame::central_panel(&ctx.style()).inner_margin(24))
            .show(ctx, |ui| {
                ui.heading(RichText::new(NAV[self.page]).size(24.));
                ui.add_space(10.);
                egui::ScrollArea::vertical().show(ui, |ui| {
                    ui.add_enabled_ui(!busy || self.page == 2, |ui| match self.page {
                        0 => self.library(ui),
                        1 => self.community(ui),
                        2 => self.monitor(ui),
                        _ => self.settings(ui),
                    });
                });
            });
        if let Some(text) = &self.detail {
            let mut open = true;
            egui::Window::new("详情")
                .open(&mut open)
                .default_width(530.)
                .vscroll(true)
                .show(ctx, |ui| {
                    ui.monospace(text);
                });
            if !open {
                self.detail = None;
            }
        }
        if let Some(mut args) = self.confirm.clone() {
            egui::Window::new("确认操作")
                .collapsible(false)
                .show(ctx, |ui| {
                    let uninstall = args["uninstall"].is_string();
                    ui.label(if uninstall {
                        "卸载本机版本及其回滚记录？"
                    } else {
                        "将发送真实输入。请核对目标和已审阅的活动摘要。"
                    });
                    ui.monospace(serde_json::to_string_pretty(&args).unwrap());
                    ui.horizontal(|ui| {
                        if ui.button("取消").clicked() {
                            self.confirm = None;
                        }
                        if ui
                            .add_enabled(!busy, egui::Button::new("确认本次操作"))
                            .clicked()
                        {
                            self.confirm = None;
                            if let Some(id) = args["uninstall"].as_str() {
                                self.plugin("uninstall", vec![id.into()]);
                            } else {
                                self.target = args["target"].as_str().unwrap().into();
                                self.page = 2;
                                args["confirm_input"] = json!(true);
                                self.start(move || service::dispatch("event_execute", args));
                            }
                        }
                    });
                });
        }
    }
}
