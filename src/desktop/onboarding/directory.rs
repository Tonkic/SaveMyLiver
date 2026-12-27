//! Keep discovery sources independent. Neither a local hit nor a cached name is a task binding.
use super::*;
use crate::scripts::daily_update::{self, GameSupport};
use std::{collections::BTreeSet, path::PathBuf};
use titles::{Titles, key, valid_title};

type Pending<T> = Option<Receiver<Result<T>>>;
fn background<T: Send + 'static>(work: impl FnOnce() -> Result<T> + Send + 'static) -> Pending<T> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(work());
    });
    Some(rx)
}
fn take<T>(rx: &mut Pending<T>) -> Option<Result<T>> {
    let reply = match rx.as_ref()?.try_recv() {
        Err(mpsc::TryRecvError::Empty) => return None,
        Err(_) => Err(anyhow::anyhow!("discovery interrupted")),
        Ok(v) => v,
    };
    *rx = None;
    Some(reply)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Capability {
    Unknown,
    Search,
    Preset,
    Disabled,
    Bound,
}
impl Capability {
    fn label(self) -> &'static str {
        match self {
            Self::Bound => "已绑定",
            Self::Disabled => "未启用",
            Self::Preset => "有方案",
            Self::Search => "AI 查找",
            Self::Unknown => "待检测",
        }
    }
}

struct Game {
    name: String,
    local: bool,
    capability: Capability,
    icon: Option<PathBuf>,
}

#[derive(Default)]
pub(super) struct Directory {
    pub(super) titles: Titles,
    cached: BTreeSet<String>,
    support: Option<Vec<GameSupport>>,
    scanned: scan::Found,
    extra: scan::Found,
    fetching: Pending<Titles>,
    scanning: Pending<scan::Found>,
    reading: Pending<Vec<GameSupport>>,
    picking: Pending<scan::Found>,
    icons: BTreeMap<PathBuf, Option<egui::TextureHandle>>,
    catalog_icons: art::Icons,
    drawing: Pending<(PathBuf, Option<egui::ColorImage>)>,
    started: bool,
    connected: bool,
    feed_status: &'static str,
    note: &'static str,
}

impl Directory {
    pub(super) fn restore(&mut self) {
        self.titles = Titles::bundled();
        self.feed_status = "内置名录";
        if let Ok(data) = titles::cached("game_catalog.json")
            && let Ok(titles) = Titles::extended(&data)
        {
            self.titles = titles;
            self.feed_status = "上次名录";
        }
        if let Ok(data) = titles::cached("desktop_game_names.json")
            && let Ok(names) = serde_json::from_slice::<BTreeSet<String>>(&data)
        {
            self.cached = names;
        }
    }
    fn refresh(&mut self, online: bool) {
        self.started = true;
        self.note = "";
        self.icons.clear();
        self.drawing = None;
        self.catalog_icons.refresh();
        self.scanning = background(|| Ok(scan::automatic()));
        self.fetching = background(titles::download);
        self.connected = false;
        self.check_controller(online);
    }
    fn check_controller(&mut self, online: bool) {
        if !online {
            self.support = None;
            self.reading = None;
        } else if !self.connected {
            self.reading = background(|| {
                let games = daily_update::catalog_games()?;
                let names: BTreeSet<_> = games
                    .iter()
                    .map(|g| g.name.trim())
                    .filter(|s| valid_title(s))
                    .collect();
                if !names.is_empty() {
                    let _ = titles::cache("desktop_game_names.json", &serde_json::to_vec(&names)?);
                }
                Ok(games)
            });
        }
        self.connected = online;
    }
    fn busy(&self) -> bool {
        self.fetching.is_some()
            || self.scanning.is_some()
            || self.reading.is_some()
            || self.picking.is_some()
    }
    fn tick(&mut self, ui: &Ui, online: bool) {
        if !self.started {
            self.refresh(online);
        } else {
            self.check_controller(online);
        }
        // Do not move a card under a pressed pointer as data arrives.
        if ui.input(|i| i.pointer.any_down() || i.pointer.any_released()) {
            return;
        }
        self.catalog_icons.tick(ui.ctx());
        if let Some(result) = take(&mut self.fetching) {
            match result {
                Ok(titles) => {
                    self.titles = titles;
                    self.feed_status = "在线名录";
                }
                Err(_) => self.feed_status = "本地名录",
            }
        }
        if let Some(result) = take(&mut self.reading) {
            self.support = result.ok();
            if let Some(games) = &self.support {
                self.cached = games.iter().map(|g| g.name.clone()).collect();
            }
        }
        if let Some(Ok(found)) = take(&mut self.scanning) {
            self.scanned = found;
        }
        if let Some(result) = take(&mut self.picking) {
            if let Ok(found) = result
                && !found.library.is_empty()
            {
                self.extra.library.extend(found.library);
                self.note = "";
            } else {
                self.note = "此目录未发现游戏，可输入名称添加。";
            }
        }
        if let Some(Ok((path, image))) = take(&mut self.drawing) {
            self.icons.insert(
                path,
                image.map(|i| {
                    ui.ctx()
                        .load_texture("local-game", i, egui::TextureOptions::LINEAR)
                }),
            );
        }
        if self.busy() || self.drawing.is_some() {
            ui.ctx().request_repaint_after(Duration::from_millis(180));
        }
    }

    fn entries<'a>(
        &self,
        suggestions: impl Iterator<Item = &'a str>,
        selected: &[String],
    ) -> Vec<Game> {
        let mut games: BTreeMap<String, Game> = BTreeMap::new();
        let fallback = if self
            .support
            .as_ref()
            .is_some_and(|items| items.iter().any(|item| item.inventory_available))
        {
            Capability::Search
        } else {
            Capability::Unknown
        };
        let mut insert = |s: &str, cap: Capability| {
            let name = self.titles.canonical(s);
            if !valid_title(name) {
                return;
            }
            let game = games.entry(key(name)).or_insert_with(|| Game {
                name: name.to_owned(),
                local: false,
                capability: fallback,
                icon: None,
            });
            game.capability = game.capability.max(cap);
        };
        for s in self.titles.all().chain(&self.cached).chain(selected) {
            insert(s, fallback);
        }
        for s in suggestions {
            insert(s, fallback);
        }
        for item in self.support.iter().flatten() {
            let cap = match item.enabled {
                Some(true) => Capability::Bound,
                Some(false) => Capability::Disabled,
                None if item.preset => Capability::Preset,
                None => fallback,
            };
            insert(&item.name, cap);
        }
        for s in self.scanned.library.keys().chain(self.extra.library.keys()) {
            insert(s, fallback);
        }
        for (s, icon) in self
            .scanned
            .hints
            .iter()
            .chain(&self.scanned.library)
            .chain(&self.extra.library)
        {
            if let Some(game) = games.get_mut(&key(self.titles.canonical(s))) {
                game.local = true;
                if game.icon.is_none() {
                    game.icon = icon.clone();
                }
            }
        }
        let mut games: Vec<_> = games.into_values().collect();
        games.sort_by_key(|g| (!g.local, std::cmp::Reverse(g.capability)));
        games
    }

    fn tile(
        &mut self,
        ui: &mut Ui,
        game: &Game,
        width: f32,
        selected: bool,
        enabled: bool,
        shared_status: bool,
    ) -> bool {
        let pal = controls::palette(ui);
        let enabled = enabled && ui.is_enabled();
        let sense = if enabled {
            egui::Sense::click()
        } else {
            egui::Sense::hover()
        };
        let (r, response) = ui.allocate_exact_size(vec2(width, surface::TILE), sense);
        if ui.is_rect_visible(r) {
            let p = ui.painter();
            let down = enabled && response.is_pointer_button_down_on();
            let hover = ui.ctx().animate_bool_with_time(
                response.id.with("tile-hover"),
                enabled && (response.hovered() || response.has_focus()),
                0.12,
            );
            let base = if selected {
                pal.active_tint
            } else {
                pal.card_bg
            };
            let fill = if down {
                base.lerp_to_gamma(pal.apple_blue, 0.18)
            } else {
                base.lerp_to_gamma(pal.apple_blue, 0.07 * hover)
            };
            p.rect_filled(r, surface::RADIUS, fill);
            if selected || response.has_focus() {
                p.rect_stroke(
                    r,
                    surface::RADIUS,
                    egui::Stroke::new(1.5_f32, pal.link_blue),
                    egui::StrokeKind::Inside,
                );
            }
            if let Some(path) = &game.icon
                && !self.icons.contains_key(path)
                && self.icons.len() < 128
                && self.drawing.is_none()
            {
                let path = path.clone();
                self.drawing = background(move || {
                    let image = scan::icon(&path);
                    Ok((path, image))
                });
                ui.ctx().request_repaint_after(Duration::from_millis(180));
            }
            let texture = game
                .icon
                .as_ref()
                .and_then(|path| self.icons.get(path))
                .and_then(Option::as_ref)
                .or_else(|| self.catalog_icons.textures.get(game.name.as_str()));
            let text_x = if let Some(tex) = texture {
                let rect =
                    egui::Rect::from_center_size(r.left_center() + vec2(32., 0.), vec2(44., 44.));
                egui::Image::new((tex.id(), rect.size()))
                    .corner_radius(10)
                    .paint_at(ui, rect);
                64.
            } else {
                14.
            };
            let mark = r.right_center() - vec2(19., 0.);
            if selected {
                p.circle_filled(mark, 10., pal.apple_blue);
                p.text(
                    mark,
                    egui::Align2::CENTER_CENTER,
                    icon::CHECK,
                    egui::FontId::proportional(15.),
                    Color32::WHITE,
                );
            } else {
                p.circle_stroke(mark, 8., egui::Stroke::new(1.3_f32, pal.steel));
            }
            let mut job = egui::text::LayoutJob::simple_singleline(
                game.name.clone(),
                egui::FontId::proportional(16.),
                if enabled { pal.ink } else { pal.muted },
            );
            job.wrap.max_width = (width - text_x - 32.).max(30.);
            job.wrap.max_rows = if shared_status { 2 } else { 1 };
            job.wrap.break_anywhere = true;
            let text = p.layout_job(job);
            p.galley(
                r.left_top()
                    + vec2(
                        text_x,
                        (if shared_status {
                            surface::TILE / 2.
                        } else {
                            22.
                        }) - text.size().y / 2.,
                    ),
                text,
                pal.ink,
            );
            if !shared_status {
                let color = match game.capability {
                    Capability::Bound => pal.green,
                    Capability::Preset => pal.link_blue,
                    Capability::Disabled => pal.launch_orange,
                    _ => pal.muted,
                };
                p.text(
                    r.left_top() + vec2(text_x, 46.),
                    egui::Align2::LEFT_CENTER,
                    game.capability.label(),
                    egui::FontId::proportional(14.),
                    color,
                );
            }
        }
        response.widget_info(|| {
            egui::WidgetInfo::selected(egui::WidgetType::Checkbox, enabled, selected, &game.name)
        });
        let response =
            response.on_hover_text(format!("{} · {}", game.name, game.capability.label()));
        enabled
            && response
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .clicked()
    }

    #[cfg(test)]
    pub(super) fn example(&mut self) {
        self.started = true;
        self.connected = true;
        self.feed_status = "内置名录";
        self.titles = Titles::bundled();
        self.support = Some(vec![
            GameSupport {
                name: "原神".into(),
                preset: true,
                enabled: Some(true),
                inventory_available: true,
            },
            GameSupport {
                name: "崩坏：星穹铁道".into(),
                preset: true,
                enabled: None,
                inventory_available: true,
            },
        ]);
        for name in ["原神", "崩坏：星穹铁道", "绝区零", "鸣潮"] {
            self.scanned.library.insert(name.into(), None);
        }
    }
}

#[cfg(test)]
impl Guide {
    pub(in crate::desktop) fn sample_icons(&mut self, ctx: &egui::Context) {
        if self.step == Step::Games {
            self.directory.catalog_icons.sample_textures(ctx);
        }
    }
}

impl Desktop {
    pub(super) fn pick_games(&mut self, ui: &mut Ui) {
        let online = self.connection_state.is_some();
        let d = &mut self.home.directory;
        d.tick(ui, online);
        let mut selected = d.titles.selected(&self.home.games);
        let games = d.entries(
            self.guides
                .iter()
                .chain(&self.rows)
                .chain(&self.online)
                .filter_map(|v| v["game_name"].as_str()),
            &selected,
        );
        let mut back = false;
        let query = &mut self.home.query;
        let response = ui
            .horizontal(|ui| {
                back = ui
                    .add(surface::Button::tool(ui, icon::CARET_LEFT))
                    .on_hover_text("返回首页")
                    .clicked();
                let width =
                    (ui.available_width() - 2. * (surface::CONTROL + surface::GAP)).max(80.);
                ui.visuals_mut().extreme_bg_color = controls::palette(ui).card_bg;
                let response = ui.add(
                    egui::TextEdit::singleline(query)
                        .hint_text("搜索游戏")
                        .char_limit(64)
                        .desired_width(width - 24.)
                        .min_size(vec2(width, surface::CONTROL))
                        .vertical_align(egui::Align::Center)
                        .margin(egui::Margin::symmetric(12, 0)),
                );
                let refresh_tip = if d.busy() {
                    "正在检测…".to_owned()
                } else {
                    format!("重新扫描并刷新目录 · {}", d.feed_status)
                };
                if ui
                    .add_enabled(!d.busy(), surface::Button::tool(ui, icon::ARROW_CLOCKWISE))
                    .on_hover_text(refresh_tip)
                    .clicked()
                {
                    d.refresh(online);
                }
                if ui
                    .add_enabled(d.picking.is_none(), surface::Button::tool(ui, icon::FOLDER))
                    .on_hover_text("选择本地游戏目录")
                    .clicked()
                    && let Some(path) = rfd::FileDialog::new()
                        .set_title("选择游戏目录（仅查看当前层和直接子目录）")
                        .pick_folder()
                {
                    d.picking = background(move || Ok(scan::folder(&path)));
                }
                response
            })
            .inner;
        if back {
            self.home.reset(Step::Welcome);
            return;
        }
        let canonical = key(d.titles.canonical(query));
        let exact = games.iter().find(|g| key(&g.name) == canonical);
        let target = exact.map_or_else(|| query.trim().to_owned(), |g| g.name.clone());
        let enter = response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        if valid_title(&target)
            && selected.len() < 16
            && !selected.iter().any(|s| key(s) == key(&target))
            && (enter || (exact.is_none() && link(ui, "＋ 添加游戏")))
        {
            selected.push(target);
            query.clear();
        }
        if !d.note.is_empty() {
            caption(ui, d.note);
        }
        let filter = key(query);
        let footer = 2. * surface::CONTROL + 3. * surface::GAP;
        let available = (ui.available_height() - footer).max(surface::TILE);
        egui::ScrollArea::vertical()
            .id_salt(("games", &filter))
            .max_height(available)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let mut any = false;
                for local in [true, false] {
                    let items: Vec<_> = games
                        .iter()
                        .filter(|g| g.local == local && d.titles.matches(&g.name, &filter))
                        .collect();
                    if items.is_empty() {
                        continue;
                    }
                    any = true;
                    let first = items[0].capability;
                    let shared = items.iter().all(|g| g.capability == first);
                    let group = if local { "本机" } else { "其他" };
                    let heading = if shared {
                        format!("{group} · {}", first.label())
                    } else {
                        group.to_owned()
                    };
                    ui.add_space(4.);
                    controls::group_heading(ui, &heading);
                    let columns = if ui.available_width() < 345. { 1 } else { 2 };
                    let width = (ui.available_width()
                        - ui.spacing().item_spacing.x * (columns - 1) as f32)
                        / columns as f32;
                    for row in items.chunks(columns) {
                        ui.horizontal(|ui| {
                            for game in row {
                                let index = selected.iter().position(|v| key(v) == key(&game.name));
                                let enabled = index.is_some() || selected.len() < 16;
                                if ui
                                    .push_id(&game.name, |ui| {
                                        d.tile(ui, game, width, index.is_some(), enabled, shared)
                                    })
                                    .inner
                                {
                                    if let Some(i) = index {
                                        selected.remove(i);
                                    } else {
                                        selected.push(game.name.clone());
                                    }
                                }
                            }
                        });
                    }
                }
                if !any {
                    caption(ui, "无匹配游戏");
                }
            });
        if selected != self.home.games {
            self.home.games = selected;
            self.home.save();
        }
        let count = self.home.games.len();
        ui.add_enabled_ui(count > 0, |ui| {
            let label = if count == 0 {
                "复制提示词".to_owned()
            } else {
                format!("复制提示词（{count}）")
            };
            if primary_action(ui, &label) {
                self.home.copy_prompt(ui);
                self.home.step = Step::Handoff;
            }
            if count > 0 {
                ui.horizontal(|ui| {
                    let half = (ui.available_width() - surface::GAP) * 0.5;
                    if ui
                        .add(surface::Button::secondary(ui, "手动配置").sized(half))
                        .clicked()
                    {
                        self.home.reset(Step::Environment);
                    }
                    if ui
                        .add(surface::Button::secondary(ui, "清空").sized(half))
                        .clicked()
                    {
                        self.home.games.clear();
                        self.home.save();
                    }
                });
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shared_status_is_not_repeated_on_each_tile() {
        let mut dir = Directory::default();
        let game = Game {
            name: "示例".into(),
            local: true,
            capability: Capability::Disabled,
            icon: None,
        };
        let ctx = egui::Context::default();
        for shared in [true, false] {
            let output = ctx.run(Default::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let start = ui.cursor().top();
                    dir.tile(ui, &game, 200., false, true, shared);
                    assert_eq!(
                        ui.cursor().top() - start - ui.spacing().item_spacing.y,
                        surface::TILE
                    );
                });
            });
            let has_status = output
                .shapes
                .iter()
                .any(|s| matches!(&s.shape,egui::Shape::Text(t) if t.galley.text()=="未启用"));
            assert_eq!(has_status, !shared);
        }
    }

    #[test]
    fn local_icon_wins_over_catalog_and_missing_icons_leave_the_title_selectable() {
        let ctx = egui::Context::default();
        let tex = ctx.load_texture(
            "mock",
            egui::ColorImage::from_rgba_unmultiplied([1, 1], &[255; 4]),
            egui::TextureOptions::LINEAR,
        );
        let path = PathBuf::from("fixture");
        let game = Game {
            name: "原神".into(),
            local: true,
            capability: Capability::Unknown,
            icon: Some(path.clone()),
        };
        let mut dir = Directory::default();
        let catalog = ctx.load_texture(
            "catalog",
            egui::ColorImage::from_rgba_unmultiplied([1, 1], &[192; 4]),
            egui::TextureOptions::LINEAR,
        );
        for (ready, expected) in [
            (false, None),
            (false, Some(catalog.id())),
            (true, Some(tex.id())),
        ] {
            if expected.is_some() {
                dir.catalog_icons.textures.insert("原神", catalog.clone());
            }
            dir.icons.insert(path.clone(), ready.then(|| tex.clone()));
            let out = ctx.run(Default::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    dir.tile(ui, &game, 180., true, true, true);
                });
            });
            let primitives = ctx.tessellate(out.shapes.clone(), out.pixels_per_point);
            for id in [catalog.id(), tex.id()] {
                let shown = primitives.iter().any(
                    |s| matches!(&s.primitive,egui::epaint::Primitive::Mesh(m) if m.texture_id==id),
                );
                assert_eq!(shown, expected == Some(id));
            }
            assert!(
                out.shapes
                    .iter()
                    .any(|s| matches!(&s.shape,egui::Shape::Text(t) if t.galley.text()=="原神"))
            );
            assert!(
                out.shapes.iter().any(
                    |s| matches!(&s.shape,egui::Shape::Text(t) if t.galley.text()==icon::CHECK)
                )
            );
            assert!(dir.drawing.is_none());
        }
    }

    #[test]
    fn alias_tile_copies_only_the_selected_title() {
        let mut guide = Guide::default();
        guide.directory.example();
        let games = guide.directory.entries(std::iter::empty(), &[]);
        let game = games
            .iter()
            .find(|g| guide.directory.titles.matches(&g.name, "promilia"))
            .unwrap();
        let ctx = egui::Context::default();
        let mut frame = |events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        vec2(340., 460.),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        if guide.directory.tile(ui, game, 300., false, true, true) {
                            guide.games = vec![game.name.clone()];
                            guide.copy_prompt(ui);
                        }
                    });
                },
            )
        };
        let pos = egui::pos2(60., 40.);
        let button = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let _ = frame(vec![]);
        let _ = frame(vec![egui::Event::PointerMoved(pos), button(true)]);
        let output = frame(vec![button(false)]);
        assert!(output.platform_output.commands.iter().any(|cmd|matches!(cmd, egui::OutputCommand::CopyText(s) if s.contains("蓝色星原：旅谣") && !s.contains("原神"))));
    }

    #[test]
    fn offline_and_online_sources_do_not_grant_task_status() {
        let mut d = Directory::default();
        d.example();
        d.scanned.hints.insert("Unrelated App".into(), None);
        d.scanned.hints.insert("Azur Promilia".into(), None);
        let list = d.entries(["蓝色星原", "自定义"].into_iter(), &[]);
        assert!(list.len() > 12 && list[0].local);
        assert_eq!(list[0].capability, Capability::Bound);
        assert!(!list.iter().any(|g| g.name == "Unrelated App"));
        let hit: Vec<_> = list
            .iter()
            .filter(|g| g.name.contains("蓝色星原"))
            .collect();
        assert_eq!(hit.len(), 1);
        assert!(hit[0].local && hit[0].capability == Capability::Search);
        d.check_controller(false);
        assert!(
            d.entries(std::iter::empty(), &[])
                .iter()
                .all(|g| g.capability == Capability::Unknown)
        );
    }
}
