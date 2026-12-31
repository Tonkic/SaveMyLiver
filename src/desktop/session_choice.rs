//! Home preference only: switching never connects, disconnects, or routes input.
use super::*;
use anyhow::ensure;
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Mode {
    #[default]
    Yomori,
    Native,
}

const FILE: &str = "desktop_session.json";

impl Mode {
    fn read(root: &Path) -> Result<Self> {
        let dir = root.join("local");
        if !dir.try_exists()? {
            return Ok(Self::default());
        }
        ensure!(packs::plain(&dir)?.is_dir(), "分身设置目录无效");
        let path = dir.join(FILE);
        if !path.try_exists()? {
            return Ok(Self::default());
        }
        let meta = packs::plain(&path)?;
        ensure!(meta.is_file() && meta.len() < 64, "分身设置文件无效");
        Ok(serde_json::from_slice(&fs::read(path)?)?)
    }

    fn save(self, root: &Path) -> Result<()> {
        let dir = root.join("local");
        fs::create_dir_all(&dir)?;
        ensure!(packs::plain(&dir)?.is_dir(), "分身设置目录无效");
        let path = dir.join(FILE);
        if path.try_exists()? {
            ensure!(packs::plain(&path)?.is_file(), "分身设置文件无效");
        }
        plugins::atomic(&path, &serde_json::to_vec(&self)?)
    }
}

#[derive(Default)]
pub(super) struct Choice {
    mode: Mode,
    viewer: Option<std::process::Child>,
    reading: Option<Receiver<Result<Value>>>,
    sampled: Option<Instant>,
    state: Option<Result<Value>>,
}

impl Choice {
    pub(super) fn restore(&mut self) -> Result<()> {
        self.mode = Mode::read(&packs::home()?)?;
        Ok(())
    }

    pub(super) fn native(&self) -> bool {
        self.mode == Mode::Native
    }

    fn invalidate(&mut self) {
        self.sampled = None;
        self.state = None;
        self.reading = None;
    }

    fn select(&mut self, root: &Path, next: Mode) -> Result<()> {
        next.save(root)?;
        self.mode = next;
        self.invalidate();
        Ok(())
    }

    pub(super) fn selector(&mut self, ui: &mut Ui) -> Result<bool> {
        let mut next = self.mode;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = surface::GAP;
            let width = (ui.available_width() - surface::GAP) * 0.5;
            for (mode, label) in [
                (Mode::Yomori, "Yomori · 可多开"),
                (Mode::Native, "桌面分身 · 单开"),
            ] {
                let selected = self.mode == mode;
                let pal = controls::palette(ui);
                let button = if selected {
                    surface::Button::new(
                        label,
                        pal.active_tint,
                        pal.active_tint,
                        pal.link_blue,
                        pal.link_blue,
                    )
                } else {
                    surface::Button::secondary(ui, label)
                };
                if ui.add(button.sized(width)).clicked() {
                    next = mode;
                }
            }
        });
        if next == self.mode {
            return Ok(false);
        }
        self.select(&packs::home()?, next)?;
        Ok(true)
    }

    // Called only by the live UI, never during synthetic rendering.
    pub(super) fn tick(&mut self, ctx: &egui::Context) {
        if let Some(viewer) = &mut self.viewer {
            match viewer.try_wait() {
                Ok(Some(_)) => {
                    self.viewer = None;
                    self.invalidate();
                }
                Err(e) => {
                    self.state = Some(Err(e.into()));
                    return;
                }
                Ok(None) => (),
            }
        }
        if let Some(rx) = &self.reading {
            let result = match rx.try_recv() {
                Ok(result) => result,
                Err(mpsc::TryRecvError::Empty) => return,
                Err(_) => Err(anyhow::anyhow!("桌面分身状态检查中断")),
            };
            self.reading = None;
            self.state = Some(result);
            self.sampled = Some(Instant::now());
        }
        if self
            .sampled
            .is_none_or(|t| t.elapsed() >= Duration::from_secs(5))
        {
            let (tx, rx) = mpsc::channel();
            self.reading = Some(rx);
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                let _ = tx.send(crate::native_session::status());
                ctx.request_repaint();
            });
        }
    }

    fn action(&self) -> (&'static str, Option<&'static str>) {
        match self.state.as_ref() {
            Some(Ok(v)) if v["state"] == "active" => ("已有活动分身，请使用原窗口", None),
            Some(Err(_)) => ("无法确认分身状态", None),
            _ if self.viewer.is_some() => ("请在分身窗口确认或等待连接", None),
            Some(Ok(v)) if v["state"] == "absent" => ("尚未打开", Some("打开桌面分身")),
            Some(Ok(v)) if v["state"] == "disconnected" && v["enabled"] == true => {
                ("分身已断开", Some("重新连接"))
            }
            Some(_) => ("分身暂不可用，请稍后刷新", None),
            None => ("正在检查分身…", None),
        }
    }

    pub(super) fn native_card(&mut self, ui: &mut Ui) -> Result<()> {
        let (status, action) = self.action();
        let mut launch = false;
        controls::card(ui, |ui| {
            ui.horizontal(|ui| {
                let width = ui.available_width() - surface::ICON - surface::GAP;
                let hint =
                    controls::left_label(ui, width, surface::ICON, RichText::new(status).size(14.));
                if let Some(Err(e)) = &self.state {
                    hint.on_hover_text(format!("{e:#}"));
                }
                if controls::icon_btn(
                    ui,
                    icon::ARROW_CLOCKWISE,
                    "刷新分身状态",
                    self.reading.is_none(),
                ) {
                    self.invalidate();
                }
            });
            if let Some(label) = action {
                launch = ui
                    .add(primary(ui, label).sized(ui.available_width()))
                    .clicked();
            }
            caption(
                ui,
                "实验功能，仅手动操作。与主桌面共享账户和文件。日常和活动请用 Yomori。",
            );
        });
        if launch && self.action().1.is_some() {
            self.viewer = Some(crate::native_session::launch()?);
            self.invalidate();
        }
        Ok(())
    }

    #[cfg(test)]
    pub(super) fn example(&mut self, state: &str) {
        self.mode = Mode::Native;
        self.state = Some(Ok(json!({"state":state, "enabled":true})));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn home_shows_both_modes_and_only_the_selected_actions() {
        for (size, dark) in [(vec2(340., 460.), true), (vec2(420., 680.), false)] {
            let ctx = egui::Context::default();
            theme_mode(&ctx, dark);
            let mut app = Desktop::initial();
            app.page = HOME;
            app.yomori_offline = true;
            for native in [false, true] {
                if native {
                    app.session.example("absent");
                }
                let mut render = || {
                    ctx.run(
                        egui::RawInput {
                            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                            ..Default::default()
                        },
                        |ctx| app.panel(ctx),
                    )
                };
                let _ = render();
                let frame = render();
                let label = |name: &str| {
                    frame.shapes.iter().find_map(|shape| match &shape.shape {
                        egui::Shape::Text(t) if t.galley.text() == name => {
                            let rect = egui::Rect::from_min_size(t.pos, t.galley.size());
                            assert!(
                                shape.clip_rect.expand(1.).contains_rect(rect),
                                "{name}: {rect:?}"
                            );
                            Some(rect)
                        }
                        _ => None,
                    })
                };
                let left = label("Yomori · 可多开").unwrap();
                let right = label("桌面分身 · 单开").unwrap();
                assert!(
                    left.right() < right.left() && (left.center().y - right.center().y).abs() < 2.
                );
                assert_eq!(label("打开桌面分身").is_some(), native);
                assert_eq!(label("一键每日").is_some(), !native);
                assert_eq!(label("启动 Yomori").is_some(), !native);
                assert!(app.job.is_none() && app.session.viewer.is_none());
            }
        }
    }

    #[test]
    fn selection_is_persistent_and_does_not_start_or_reuse_a_session() -> Result<()> {
        let root = tempfile::tempdir()?;
        let mut choice = Choice::default();
        assert_eq!(Mode::read(root.path())?, Mode::Yomori);
        choice.select(root.path(), Mode::Native)?;
        assert_eq!(Mode::read(root.path())?, Mode::Native);
        assert!(choice.viewer.is_none());
        choice.example("absent");
        assert_eq!(choice.action().1, Some("打开桌面分身"));
        choice.example("disconnected");
        assert_eq!(choice.action().1, Some("重新连接"));
        for state in ["active", "busy", "unknown"] {
            choice.example(state);
            assert!(choice.action().1.is_none());
        }
        choice.select(root.path(), Mode::Yomori)?;
        assert!(choice.state.is_none());
        assert_eq!(Mode::read(root.path())?, Mode::Yomori);
        let file = root.path().join("local").join(FILE);
        fs::write(&file, b"bad")?;
        assert!(Mode::read(root.path()).is_err());
        assert!(choice.select(&file, Mode::Native).is_err());
        assert!(!choice.native());
        Ok(())
    }
}
