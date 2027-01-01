//! Read-only WTS inventory. Opening a client is a separate, confirmed action.
use super::*;
use crate::multi_session::{self, State};

struct Snapshot {
    rows: Vec<(String, State)>,
    client: Result<()>,
}

fn inspect() -> Result<Snapshot> {
    let rows = multi_session::list()?
        .into_iter()
        .map(|session| (session.label(), session.state))
        .collect();
    Ok(Snapshot {
        rows,
        client: multi_session::client_ready(),
    })
}

#[derive(Default)]
pub(super) struct Panel {
    waiting: Option<Receiver<Result<Snapshot>>>,
    sampled: Option<Instant>,
    snapshot: Option<Result<Snapshot>>,
    confirm: bool,
    client: Option<std::process::Child>,
    error: Option<String>,
}

impl Panel {
    pub(super) fn leave(&mut self) {
        self.waiting = None;
        self.sampled = None;
        self.snapshot = None;
        self.confirm = false;
        self.error = None;
    }

    pub(super) fn tick(&mut self, ctx: &egui::Context, visible: bool) {
        if !visible {
            self.leave();
            return;
        }
        if let Some(child) = &mut self.client {
            match child.try_wait() {
                Ok(Some(_)) => {
                    self.client = None;
                    self.leave();
                }
                Ok(None) => (),
                Err(e) => self.error = Some(e.to_string()),
            }
        }
        if let Some(rx) = &self.waiting {
            let result = match rx.try_recv() {
                Ok(v) => v,
                Err(mpsc::TryRecvError::Empty) => return,
                Err(_) => Err(anyhow::anyhow!("会话检查中断")),
            };
            if !matches!(&result, Ok(s) if s.client.is_ok()) {
                self.confirm = false;
            }
            self.snapshot = Some(result);
            self.sampled = Some(Instant::now());
            self.waiting = None;
        }
        if self
            .sampled
            .is_none_or(|at| at.elapsed() >= Duration::from_secs(5))
        {
            let (tx, rx) = mpsc::channel();
            self.waiting = Some(rx);
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                let _ = tx.send(inspect());
                ctx.request_repaint();
            });
        }
    }

    pub(super) fn monitor(&mut self, ui: &mut Ui) {
        self.confirm = false;
        self.inventory(ui);
    }

    fn inventory(&mut self, ui: &mut Ui) {
        controls::card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.heading("本机会话");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if controls::icon_btn(
                        ui,
                        icon::ARROW_CLOCKWISE,
                        "刷新会话",
                        self.waiting.is_none(),
                    ) {
                        self.leave();
                        ui.ctx().request_repaint();
                    }
                });
            });
            ui.add_space(16.);
            match &self.snapshot {
                Some(Ok(snapshot)) => {
                    if snapshot.rows.is_empty() {
                        ui.label("暂无其他会话");
                    }
                    for (label, state) in &snapshot.rows {
                        ui.horizontal(|ui| {
                            ui.strong(label);
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.label(match state {
                                        State::Active => "使用中",
                                        State::Disconnected => "已断开",
                                    });
                                },
                            );
                        });
                    }
                }
                Some(Err(e)) => {
                    ui.colored_label(controls::palette(ui).danger, "无法读取本机会话")
                        .on_hover_text(format!("{e:#}"));
                }
                None => {
                    ui.label("正在检查会话…");
                }
            }
        });
    }

    pub(super) fn show(&mut self, ui: &mut Ui) {
        self.inventory(ui);
        ui.add_space(20.);
        if let Some(error) = &self.error {
            ui.colored_label(controls::palette(ui).danger, "无法确认客户端状态")
                .on_hover_text(error);
            return;
        }
        if self.client.is_some() {
            ui.strong("已打开 Windows 客户端");
            return;
        }
        let Some(Ok(snapshot)) = &self.snapshot else {
            return;
        };
        if let Err(reason) = &snapshot.client {
            ui.strong("此电脑暂不能新开会话")
                .on_hover_text(format!("{reason:#}"));
            return;
        }
        if !self.confirm {
            if ui
                .add(primary(ui, "打开本机登录窗口").sized(ui.available_width()))
                .clicked()
            {
                self.confirm = true;
            }
            return;
        }
        controls::card(ui, |ui| {
            ui.heading("打开 Windows 远程桌面？");
            ui.label(
                "仅连接这台电脑。请用另一个获准的账户自行登录。如果提示断开现有用户，请取消。",
            );
            ui.add_space(16.);
            ui.horizontal_wrapped(|ui| {
                if ui.add(primary(ui, "确认打开")).clicked() {
                    self.confirm = false;
                    match multi_session::open_client() {
                        Ok(child) => {
                            self.client = Some(child);
                            self.sampled = None;
                        }
                        Err(e) => self.error = Some(format!("{e:#}")),
                    }
                }
                if ui.add(surface::Button::secondary(ui, "取消")).clicked() {
                    self.confirm = false;
                }
            });
        });
    }

    #[cfg(test)]
    pub(super) fn example(&mut self, ready: bool) {
        self.snapshot = Some(Ok(Snapshot {
            rows: vec![
                ("会话 2".into(), State::Active),
                ("会话 3".into(), State::Disconnected),
            ],
            client: if ready {
                Ok(())
            } else {
                Err(anyhow::anyhow!("不支持并发"))
            },
        }));
    }
}

#[test]
fn unavailable_host_only_shows_inventory_and_leaving_cancels_confirmation() {
    let ctx = egui::Context::default();
    theme(&ctx);
    let mut panel = Panel::default();
    for ready in [false, true] {
        panel.example(ready);
        let output = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| panel.show(ui));
        });
        let has = |label: &str| {
            output
                .shapes
                .iter()
                .any(|s| matches!(&s.shape,egui::Shape::Text(t) if t.galley.text()==label))
        };
        assert!(has("使用中") && has("已断开") && !has("已连接"));
        assert_eq!(has("打开本机登录窗口"), ready);
        assert_eq!(has("此电脑暂不能新开会话"), !ready);
        assert!(panel.client.is_none() && panel.waiting.is_none());
    }
    panel.confirm = true;
    panel.leave();
    assert!(!panel.confirm && panel.snapshot.is_none());
}
