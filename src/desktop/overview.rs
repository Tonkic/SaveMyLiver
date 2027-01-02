//! Read-only monitoring never owns the foreground job slot.
use super::*;

impl Desktop {
    pub(super) fn refresh_overview_if_due(&mut self) {
        if !self.session.legacy()
            || self.job.is_some()
            || self.overview.is_some()
            || self.last_overview.elapsed() < Duration::from_secs(5)
        {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.overview = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(service::dispatch(
                "game_targets",
                json!({"backend":"yomori"}),
            ));
        });
    }

    pub(super) fn poll_overview(&mut self) {
        let Some(rx) = &self.overview else { return };
        let result = match rx.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(_) => Err(anyhow::anyhow!("刷新线程退出")),
        };
        self.overview = None;
        if !self.session.legacy() {
            return;
        }
        self.apply_overview(result, true);
    }

    pub(super) fn apply_overview(&mut self, result: Result<Value>, background: bool) {
        self.last_overview = Instant::now();
        match result {
            Ok(v) => {
                if background
                    && self.connection_state.as_ref() == Some(&v)
                    && self.connection == assistance::connection_summary(&v)
                {
                    return;
                }
                self.yomori_offline = false;
                self.connection = assistance::connection_summary(&v);
                self.connection_detail = serde_json::to_string_pretty(&v).ok();
                self.connection_state = Some(v);
            }
            Err(e) => {
                self.yomori_offline = true;
                self.connection_state = None;
                self.connection_detail = Some(format!("{e:#}"));
                self.connection = "未连接 · 检查主控 MCP".into();
            }
        }
        if background {
            self.reload_targets();
        } else {
            self.reload();
        }
    }
}

pub(super) fn details(
    name: &str,
    id: &str,
    dims: &str,
    running_task: Option<&Value>,
    windows: &[String],
    tasks: &[String],
) -> String {
    let mut lines = vec![name.to_owned(), id.to_owned()];
    if !dims.is_empty() {
        lines.push(dims.to_owned());
    }
    if let Some(task) = running_task {
        lines.push("\n当前任务".into());
        if let Some(task_name) = task["name"].as_str().filter(|s| !s.is_empty()) {
            lines.push(task_name.to_owned());
        }
        let mut meta = Vec::new();
        if let Some(progress) = task["progress"].as_str().filter(|s| !s.is_empty()) {
            meta.push(format!("进度 {progress}"));
        }
        if let Some(elapsed) = task["elapsed"].as_str().filter(|s| !s.is_empty()) {
            meta.push(format!("已耗时 {elapsed}"));
        }
        if let Some(kind) = task["type"].as_str().filter(|s| !s.is_empty()) {
            meta.push(format!("类型 {kind}"));
        }
        if !meta.is_empty() {
            lines.push(meta.join(" · "));
        }
    }
    for (title, items) in [("窗口", windows), ("已启用日常", tasks)] {
        lines.push(format!("\n{title}（{}）", items.len()));
        lines.extend_from_slice(items);
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_keep_permissions_and_update_controls_in_view() {
        for size in [vec2(340., 460.), vec2(420., 680.), vec2(440., 680.)] {
            for dark in [false, true] {
                let ctx = egui::Context::default();
                theme_mode(&ctx, dark);
                let mut app = Desktop::initial();
                app.page = 2;
                app.dark_mode = dark;
                app.updates = update::Updates::preview();
                let frame = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                        ..Default::default()
                    },
                    |ctx| app.panel(ctx),
                );
                let visible = |label: &str| {
                    let (rect, clip) = frame
                        .shapes
                        .iter()
                        .find_map(|s| match &s.shape {
                            egui::Shape::Text(t) if t.galley.text() == label => Some((
                                egui::Rect::from_min_size(t.pos, t.galley.size()),
                                s.clip_rect,
                            )),
                            _ => None,
                        })
                        .unwrap_or_else(|| panic!("missing {label} at {size:?}"));
                    assert!(
                        clip.expand(1.).contains_rect(rect),
                        "{label} at {size:?}: {rect:?} outside {clip:?}"
                    );
                    rect
                };
                for label in [
                    "中断时交给 AI",
                    "完全访问模式（免审批）",
                    "深色外观",
                    "检查更新",
                ] {
                    visible(label);
                }
                if size.y >= 680. {
                    assert!(visible("分身方式").bottom() < visible("插件打包").top());
                    assert!(visible("高级").bottom() < visible("首页").top());
                }
                assert!(app.job.is_none() && app.confirm.is_none());
            }
        }
    }

    #[test]
    fn native_monitor_keeps_yomori_discovery_opt_in() {
        let mut app = Desktop::initial();
        assert!(app.session.native());
        app.session.example("active");
        app.runs.insert(
            "local".into(),
            json!({"state":"running","pack":"demo","id":"one"}),
        );
        app.connection_state = Some(json!({"queue_running":true}));
        app.last = Instant::now();
        app.last_overview = Instant::now() - Duration::from_secs(60);
        let ctx = egui::Context::default();
        let out = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| app.monitor(ui));
        });
        assert!(app.overview.is_none() && app.job.is_none());
        assert!(out.shapes.iter().all(|s| !matches!(&s.shape,
            egui::Shape::Text(t) if t.galley.text().contains("Yomori"))));
    }

    #[test]
    fn three_separate_resource_rings_above_tasks_in_both_themes() {
        for size in [vec2(340., 460.), vec2(420., 680.)] {
            for dark in [false, true] {
                let mut app = Desktop::initial();
                app.session.example_yomori();
                let state = json!({"control_allowed":true,"channels":[{
                    "id":"test", "name":"很长的通道名字用于检查标题不会覆盖时间",
                    "state":"Connected", "online":true, "ready":true,
                    "running_task":{"name":"示例任务", "elapsed":"00:18:42"}
                },{"id":"idle","state":"Connected","online":true,"ready":true,
                    "windows":[{"process_exe":"not-a-task.exe","foreground":true}],
                    "enabled_tasks":[{"name":"尚未执行的任务"}]}]});
                app.connection = assistance::connection_summary(&state);
                app.connection_state = Some(state);
                app.resources.usage = [Some(100), Some(54), Some(0)];
                let ctx = egui::Context::default();
                theme_mode(&ctx, dark);
                let out = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                        ..Default::default()
                    },
                    |ctx| app.panel(ctx),
                );
                let bounds = |label: &str| {
                    out.shapes
                        .iter()
                        .find_map(|s| match &s.shape {
                            egui::Shape::Text(t) if t.galley.text() == label => {
                                Some(egui::Rect::from_min_size(t.pos, t.galley.size()))
                            }
                            _ => None,
                        })
                        .unwrap_or_else(|| panic!("missing {label}"))
                };
                let [cpu, ram, gpu] = ["100%", "54%", "0%"].map(bounds);
                assert!(ram.left() >= 0. && ram.right() < cpu.left());
                assert!(cpu.right() < gpu.left() && gpu.right() <= size.x);
                assert!(gpu.bottom() < bounds("示例任务").top());
                let rings: Vec<_> = out
                    .shapes
                    .iter()
                    .filter_map(|s| match &s.shape {
                        egui::Shape::Circle(c) if c.radius > 30. && c.stroke.width > 0. => Some(c),
                        _ => None,
                    })
                    .collect();
                assert_eq!(rings.len(), 3);
                for (ring, (value, label)) in
                    rings
                        .iter()
                        .zip([(ram, "内存"), (cpu, "CPU"), (gpu, "显存")])
                {
                    assert!(ring.center.distance(value.center()) < 1.5);
                    assert!((ring.center.x - bounds(label).center().x).abs() < 1.5);
                    assert!(ring.center.y + ring.radius < bounds(label).top());
                }
                for pair in rings.windows(2) {
                    assert_eq!(pair[0].radius, pair[1].radius);
                    assert_eq!(pair[0].center.y, pair[1].center.y);
                    assert!(
                        pair[1].center.x - pair[0].center.x
                            > 2. * pair[0].radius + pair[0].stroke.width
                    );
                }
                let labels: Vec<_> = out
                    .shapes
                    .iter()
                    .filter_map(|s| match &s.shape {
                        egui::Shape::Text(t) => Some(t.galley.text()),
                        _ => None,
                    })
                    .collect();
                for label in ["CPU", "内存", "显存", "示例任务"] {
                    assert_eq!(labels.iter().filter(|&&t| t == label).count(), 1);
                }
                assert!(!labels.contains(&"not-a-task.exe") && !labels.contains(&"尚未执行的任务"));
            }
        }
    }

    #[test]
    fn channel_row_opens_details_without_stopping_the_task() {
        let task = json!({"id":"one", "name":"星海一号", "running_task":{
            "name":"每日实训", "progress":"2 / 4", "elapsed":"00:18:42"
        }});
        for (size, dark) in [(vec2(340., 460.), true), (vec2(420., 680.), false)] {
            let ctx = egui::Context::default();
            theme_mode(&ctx, dark);
            let mut app = Desktop::initial();
            let render = |app: &mut Desktop, channel: &Value, events| {
                let mut stop = false;
                let out = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                        events,
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default().show(ctx, |ui| {
                            stop = app.ready_card(ui, 0, channel);
                        });
                    },
                );
                (out, stop)
            };
            let (out, _) = render(&mut app, &task, vec![]);
            let center = |label: &str| {
                out.shapes
                    .iter()
                    .find_map(|s| match &s.shape {
                        egui::Shape::Text(t) if t.galley.text() == label => {
                            Some(t.pos + t.galley.size() * 0.5)
                        }
                        _ => None,
                    })
                    .unwrap_or_else(|| panic!("missing {label}"))
            };
            let name = center("星海一号");
            let meta = center("2 / 4  ·  00:18:42");
            let dots = center(icon::DOTS_THREE);
            let stop = center(&format!("{} 停止", icon::STOP));
            assert!(name.x < meta.x && meta.x < dots.x && dots.x < size.x);
            assert!((name.y - dots.y).abs() < 1.5 && stop.y > name.y + 30.);
            for pos in [name, meta, dots, stop] {
                let button = |pressed| egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                };
                let (_, pressed) = render(
                    &mut app,
                    &task,
                    vec![egui::Event::PointerMoved(pos), button(true)],
                );
                assert!(!pressed && app.detail.is_none());
                let (_, stopped) = render(&mut app, &task, vec![button(false)]);
                assert_eq!(stopped, pos == stop);
                if pos != stop {
                    assert!(app.detail.take().unwrap().contains("每日实训"));
                }
                assert!(app.detail.is_none() && app.job.is_none());
            }
            let mut idle = json!({"id":"one", "name":"星海一号"});
            for uncertain in [false, true] {
                idle["task_uncertain"] = json!(uncertain);
                if uncertain {
                    idle["running_task"] = task["running_task"].clone();
                }
                let (out, _) = render(&mut app, &idle, vec![]);
                let has = |label: &str| {
                    out.shapes.iter().any(|s| {
                        matches!(&s.shape, egui::Shape::Text(t) if t.galley.text().contains(label))
                    })
                };
                assert_eq!(has("暂无任务"), !uncertain);
                assert_eq!(has("任务待确认"), uncertain);
                assert!(!has("停止") && !has("每日实训"));
            }
        }
    }

    #[test]
    fn same_snapshot_paints_identically_during_and_after_poll() {
        for size in [vec2(340., 460.), vec2(420., 680.)] {
            let mut app = Desktop::initial();
            app.session.example_yomori();
            app.full_access = true;
            let state = json!({"channels":[{"name":"Long channel name for narrow window layout","state":"Connected","online":true,"ready":true,"id":"demo","enabled_tasks":[{"name":"example"}]}],"control_allowed":true});
            app.connection_state = Some(state.clone());
            app.connection = assistance::connection_summary(&state);
            app.connection_detail = Some(state.to_string());
            app.message = "完成".into();
            let ctx = egui::Context::default();
            let render = |app: &mut Desktop| {
                let input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                    ..Default::default()
                };
                ctx.run(input, |ctx| app.panel(ctx)).shapes
            };
            render(&mut app);
            render(&mut app);
            let before = render(&mut app);
            let (tx, rx) = mpsc::channel();
            app.overview = Some(rx);
            app.poll();
            assert!(app.job.is_none());
            assert_eq!(before, render(&mut app));
            tx.send(Ok(state)).unwrap();
            app.poll();
            assert!(app.overview.is_none());
            assert_eq!(before, render(&mut app));
        }
    }

    #[test]
    fn queue_banner_during_press_keeps_the_original_channel_details_click() {
        for size in [vec2(340., 460.), vec2(420., 680.)] {
            let mut app = Desktop::initial();
            app.session.example_yomori();
            app.full_access = false;
            let mut state = json!({"channels":[{"id":"demo-id","name":"Demo","state":"Connected","ready":true,"online":true}],"queue_running":false});
            app.apply_overview(Ok(state.clone()), true);
            let ctx = egui::Context::default();
            let render = |app: &mut Desktop, events| {
                app.last = Instant::now();
                app.last_overview = Instant::now();
                let raw = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                    events,
                    ..Default::default()
                };
                ctx.run(raw, |ctx| {
                    app.poll();
                    app.panel(ctx);
                })
            };
            let details_center = |output: egui::FullOutput| {
                output
                    .shapes
                    .iter()
                    .find_map(|clipped| {
                        if let egui::Shape::Text(text) = &clipped.shape
                            && text.galley.text() == icon::DOTS_THREE
                        {
                            return Some(text.pos + text.galley.size() * 0.5);
                        }
                        None
                    })
                    .expect("channel details icon")
            };
            let _ = render(&mut app, vec![]);
            let pos = details_center(render(&mut app, vec![]));
            let button = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            let _ = render(&mut app, vec![egui::Event::PointerMoved(pos), button(true)]);
            assert!(app.detail.is_none());
            state["queue_running"] = json!(true);
            let (tx, rx) = mpsc::channel();
            app.overview = Some(rx);
            tx.send(Ok(state)).unwrap();
            let moved = details_center(render(&mut app, vec![]));
            assert!(moved.y > pos.y + 32.);
            let _ = render(&mut app, vec![button(false)]);
            assert!(
                app.detail
                    .as_deref()
                    .is_some_and(|text| text.lines().any(|line| line == "demo-id"))
            );
            assert!(app.confirm.is_none() && app.job.is_none());
        }
    }

    #[test]
    fn foreground_job_discards_late_snapshot() {
        let mut app = Desktop::initial();
        let (tx, rx) = mpsc::channel();
        app.overview = Some(rx);
        app.start(|| Ok(json!({})));
        assert!(app.job.is_some());
        assert!(tx.send(Ok(json!({"queue_running":true}))).is_err());
    }

    #[test]
    fn offline_does_not_keep_live_controls() {
        let mut app = Desktop::initial();
        app.connection_state = Some(json!({"queue_running":true}));
        app.apply_overview(Err(anyhow::anyhow!("offline")), true);
        assert!(app.yomori_offline && app.connection_state.is_none());
        assert!(app.connection.contains("未连接"));
    }

    #[test]
    fn renders_all_six_acceptance_states_at_both_window_sizes() {
        let cases = [
            // 1. offline
            (true, None, None),
            // 2. idle with foreground app + enabled tasks + disconnected channel
            (
                false,
                Some(json!({
                    "control_allowed": true,
                    "queue_running": false,
                    "capabilities": {"connect": true},
                    "channels": [
                        {"id": "ch1", "name": "Gamer2 · 极长通道名称用于验证窄屏截断显示", "state": "Connected", "online": true, "ready": true, "width": 1920, "height": 1080, "windows": [{"process_exe": "StarRail.exe", "foreground": true, "shell": false}], "enabled_tasks": [{"name": "每日实训"}]},
                        {"id": "ch2", "name": "gamer3", "state": "Disconnected", "online": false, "ready": false}
                    ]
                })),
                None,
            ),
            // 3. running queue task (wrapper)
            (
                false,
                Some(json!({
                    "control_allowed": true,
                    "queue_running": true,
                    "queue": {"isRunning": true, "currentTask": "崩铁货币战争 cwagent", "progress": "1 / 2", "elapsed": "02:47:17"},
                    "channels": [
                        {"id": "ch1", "name": "Gamer2", "state": "Connected", "online": true, "ready": true, "running_task": {"name": "崩铁货币战争 cwagent", "elapsed": "02:47:17", "type": "wrapper"}}
                    ]
                })),
                None,
            ),
            // 4. manual stop (compact history)
            (
                false,
                Some(
                    json!({"control_allowed": true, "channels": [{"id": "ch1", "name": "Gamer", "state": "Connected", "online": true, "ready": true}]}),
                ),
                Some(
                    json!({"target": "ch1", "pack": "demo", "mode": "event_execute", "state": "stopped", "reason": "cancelled by user", "elapsed_ms": 4200}),
                ),
            ),
            // 5. uncertain input
            (
                false,
                Some(
                    json!({"control_allowed": true, "channels": [{"id": "ch1", "name": "Gamer", "state": "Connected", "online": true, "ready": true}]}),
                ),
                Some(
                    json!({"target": "ch1", "pack": "demo", "mode": "event_execute", "state": "handoff", "diagnosis": {"code": "release_uncertain"}, "elapsed_ms": 1800}),
                ),
            ),
            // 6. pending repair (slow handoff)
            (
                false,
                Some(
                    json!({"control_allowed": true, "channels": [{"id": "ch1", "name": "Gamer", "state": "Connected", "online": true, "ready": true}]}),
                ),
                Some(
                    json!({"target": "ch1", "id": "run-1", "pack": "demo", "digest": "a".repeat(64), "mode": "event_execute", "state": "handoff", "route": "slow", "reason": "unknown_screen", "elapsed_ms": 9500}),
                ),
            ),
        ];
        for size in [vec2(340., 460.), vec2(420., 680.)] {
            for (offline, state, run) in &cases {
                let mut app = Desktop::initial();
                app.session.example_yomori();
                app.compatibility = true;
                app.yomori_offline = *offline;
                if let Some(s) = state {
                    app.connection = assistance::connection_summary(s);
                    app.connection_detail = Some(s.to_string());
                    app.connection_state = Some(s.clone());
                } else {
                    app.connection = "未连接 · 检查主控 MCP".into();
                }
                if let Some(r) = run {
                    app.runs.insert("ch1".into(), r.clone());
                }
                let ctx = egui::Context::default();
                theme(&ctx);
                let out = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                        ..Default::default()
                    },
                    |ctx| app.panel(ctx),
                );
                assert!(!out.shapes.is_empty());
            }
        }
    }

    #[test]
    fn details_includes_running_task_and_read_only_jobs_do_not_block_close() {
        let task = json!({
            "name": "崩铁货币战争 cwagent",
            "progress": "1 / 2",
            "elapsed": "00:12:34",
            "type": "wrapper"
        });
        let text = details(
            "Gamer2",
            "1acafc0f",
            "1920×1080",
            Some(&task),
            &["StarRail.exe · 1920×1080（前台）".into()],
            &["三月七小助手".into()],
        );
        assert!(text.contains("当前任务"));
        assert!(text.contains("崩铁货币战争 cwagent"));
        assert!(text.contains("进度 1 / 2"));
        assert!(text.contains("已耗时 00:12:34"));
        assert!(text.contains("类型 wrapper"));

        let mut app = Desktop::initial();
        let (_tx, rx) = mpsc::channel();
        app.job = Some(rx);
        app.job_kind = JobKind::CheckYomori;
        assert!(!app.blocks_close());
        app.job_kind = JobKind::CommunityFeed;
        assert!(!app.blocks_close());
        app.job_kind = JobKind::StopQueue;
        assert!(app.blocks_close());
        app.job_kind = JobKind::Environment;
        assert!(app.blocks_close());
    }

    #[test]
    fn render_ui_visual_snapshots_when_requested() {
        let Ok(out_dir) = std::env::var("SML_UI_SNAPSHOT_DIR") else {
            return;
        };
        let dir = std::path::PathBuf::from(out_dir);
        fs::create_dir_all(&dir).unwrap();

        struct Tex {
            w: usize,
            h: usize,
            px: Vec<[u8; 4]>,
        }
        impl Tex {
            fn sample(&self, u: f32, v: f32) -> [f32; 4] {
                if self.w == 0 || self.h == 0 {
                    return [1., 1., 1., 1.];
                }
                let fx = (u.clamp(0., 1.) * self.w as f32 - 0.5).clamp(0., (self.w - 1) as f32);
                let fy = (v.clamp(0., 1.) * self.h as f32 - 0.5).clamp(0., (self.h - 1) as f32);
                let x0 = fx.floor() as usize;
                let y0 = fy.floor() as usize;
                let x1 = (x0 + 1).min(self.w - 1);
                let y1 = (y0 + 1).min(self.h - 1);
                let tx = fx - x0 as f32;
                let ty = fy - y0 as f32;
                let p = |x, y| self.px[y * self.w + x];
                let (c00, c10, c01, c11) = (p(x0, y0), p(x1, y0), p(x0, y1), p(x1, y1));
                let mut out = [0f32; 4];
                for i in 0..4 {
                    let top = c00[i] as f32 * (1. - tx) + c10[i] as f32 * tx;
                    let bot = c01[i] as f32 * (1. - tx) + c11[i] as f32 * tx;
                    out[i] = (top * (1. - ty) + bot * ty) / 255.;
                }
                out
            }
        }

        let capture = |name: &str, size: egui::Vec2, dark: bool, app: &mut Desktop| {
            let ppp = 1.5_f32;
            let ctx = egui::Context::default();
            theme_mode(&ctx, dark);
            app.dark_mode = dark;
            app.brand_tex = None;
            app.home.sample_icons(&ctx);
            app.last = Instant::now();
            let mut textures: BTreeMap<egui::TextureId, Tex> = BTreeMap::new();
            let apply_delta = |textures: &mut BTreeMap<egui::TextureId, Tex>,
                               delta: &egui::TexturesDelta| {
                for (id, d) in &delta.set {
                    let (w, h, pixels): (usize, usize, Vec<[u8; 4]>) = match &d.image {
                        egui::ImageData::Color(c) => (
                            c.size[0],
                            c.size[1],
                            c.pixels.iter().map(|p| p.to_array()).collect(),
                        ),
                        egui::ImageData::Font(f) => (
                            f.size[0],
                            f.size[1],
                            f.srgba_pixels(None).map(|p| p.to_array()).collect(),
                        ),
                    };
                    if let Some([px, py]) = d.pos {
                        if let Some(tex) = textures.get_mut(id) {
                            for y in 0..h {
                                for x in 0..w {
                                    tex.px[(py + y) * tex.w + (px + x)] = pixels[y * w + x];
                                }
                            }
                        }
                    } else {
                        textures.insert(*id, Tex { w, h, px: pixels });
                    }
                }
            };
            let mut last_out = None;
            for frame in 0..3 {
                let mut raw = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                    time: Some(frame as f64 * 0.25),
                    ..Default::default()
                };
                raw.viewports
                    .entry(egui::ViewportId::ROOT)
                    .or_default()
                    .native_pixels_per_point = Some(ppp);
                let out = ctx.run(raw, |ctx| app.panel(ctx));
                apply_delta(&mut textures, &out.textures_delta);
                last_out = Some(out);
            }
            let out = last_out.unwrap();
            let primitives = ctx.tessellate(out.shapes, ppp);
            let pw = (size.x * ppp).round() as usize;
            let ph = (size.y * ppp).round() as usize;
            let bg = controls::Palette::for_mode(dark).canvas.to_array();
            let mut buf = vec![
                [
                    bg[0] as f32 / 255.,
                    bg[1] as f32 / 255.,
                    bg[2] as f32 / 255.,
                    1.
                ];
                pw * ph
            ];

            for prim in primitives {
                let egui::epaint::Primitive::Mesh(mesh) = prim.primitive else {
                    continue;
                };
                let tex = textures.get(&mesh.texture_id);
                let cx0 = (prim.clip_rect.min.x * ppp).floor().max(0.) as usize;
                let cy0 = (prim.clip_rect.min.y * ppp).floor().max(0.) as usize;
                let cx1 = (prim.clip_rect.max.x * ppp).ceil().min(pw as f32) as usize;
                let cy1 = (prim.clip_rect.max.y * ppp).ceil().min(ph as f32) as usize;
                if cx0 >= cx1 || cy0 >= cy1 {
                    continue;
                }
                for tri in mesh.indices.as_chunks::<3>().0 {
                    let v0 = mesh.vertices[tri[0] as usize];
                    let v1 = mesh.vertices[tri[1] as usize];
                    let v2 = mesh.vertices[tri[2] as usize];
                    let (x0, y0) = (v0.pos.x * ppp, v0.pos.y * ppp);
                    let (x1, y1) = (v1.pos.x * ppp, v1.pos.y * ppp);
                    let (x2, y2) = (v2.pos.x * ppp, v2.pos.y * ppp);
                    let area = (x1 - x0) * (y2 - y0) - (y1 - y0) * (x2 - x0);
                    if area.abs() < 1e-5 {
                        continue;
                    }
                    let inv = 1. / area;
                    let bx0 = x0.min(x1).min(x2).floor().max(cx0 as f32) as usize;
                    let by0 = y0.min(y1).min(y2).floor().max(cy0 as f32) as usize;
                    let bx1 = (x0.max(x1).max(x2).ceil().min(cx1 as f32) as usize).min(pw);
                    let by1 = (y0.max(y1).max(y2).ceil().min(cy1 as f32) as usize).min(ph);
                    let c0 = v0.color.to_array().map(|c| c as f32 / 255.);
                    let c1 = v1.color.to_array().map(|c| c as f32 / 255.);
                    let c2 = v2.color.to_array().map(|c| c as f32 / 255.);
                    for py in by0..by1 {
                        let fy = py as f32 + 0.5;
                        for px in bx0..bx1 {
                            let fx = px as f32 + 0.5;
                            let w0 = ((x1 - fx) * (y2 - fy) - (y1 - fy) * (x2 - fx)) * inv;
                            let w1 = ((x2 - fx) * (y0 - fy) - (y2 - fy) * (x0 - fx)) * inv;
                            let w2 = 1. - w0 - w1;
                            if w0 < -1e-4 || w1 < -1e-4 || w2 < -1e-4 {
                                continue;
                            }
                            let u = w0 * v0.uv.x + w1 * v1.uv.x + w2 * v2.uv.x;
                            let v = w0 * v0.uv.y + w1 * v1.uv.y + w2 * v2.uv.y;
                            let tc = tex.map_or([1., 1., 1., 1.], |t| t.sample(u, v));
                            let sr = (w0 * c0[0] + w1 * c1[0] + w2 * c2[0]) * tc[0];
                            let sg = (w0 * c0[1] + w1 * c1[1] + w2 * c2[1]) * tc[1];
                            let sb = (w0 * c0[2] + w1 * c1[2] + w2 * c2[2]) * tc[2];
                            let sa = (w0 * c0[3] + w1 * c1[3] + w2 * c2[3]) * tc[3];
                            let dst = &mut buf[py * pw + px];
                            let inv_a = 1. - sa;
                            dst[0] = (sr + dst[0] * inv_a).clamp(0., 1.);
                            dst[1] = (sg + dst[1] * inv_a).clamp(0., 1.);
                            dst[2] = (sb + dst[2] * inv_a).clamp(0., 1.);
                        }
                    }
                }
            }
            let mut img = image::RgbaImage::new(pw as u32, ph as u32);
            for (idx, px) in buf.iter().enumerate() {
                let x = (idx % pw) as u32;
                let y = (idx / pw) as u32;
                img.put_pixel(
                    x,
                    y,
                    image::Rgba([
                        (px[0] * 255.).round() as u8,
                        (px[1] * 255.).round() as u8,
                        (px[2] * 255.).round() as u8,
                        255,
                    ]),
                );
            }
            img.save(dir.join(format!("{name}.png"))).unwrap();
        };

        let live_state = json!({
            "control_allowed": true,
            "queue_running": false,
            "capabilities": {"connect": true},
            "channels": [
                {
                    "id": "ch1",
                    "name": "camera",
                    "state": "Connected",
                    "online": true,
                    "ready": true,
                    "width": 1920,
                    "height": 1080,
                    "windows": [{"process_exe": "StarRail.exe", "foreground": true, "shell": false}],
                    "enabled_tasks": [{"name": "每日实训"}, {"name": "清体力"}]
                },
                {
                    "id": "ch2",
                    "name": "gamer2",
                    "state": "Disconnected",
                    "online": false,
                    "ready": false
                }
            ]
        });

        let mut home = Desktop::initial();
        home.page = SCRIPTS;
        home.session.example_yomori();
        home.yomori_offline = true;
        capture("monitor_channels_home", vec2(420., 680.), false, &mut home);
        home.yomori_offline = false;
        home.daily_example(false);
        capture("monitor_channels_ready", vec2(420., 680.), false, &mut home);
        capture(
            "monitor_channels_home_dark",
            vec2(420., 680.),
            true,
            &mut home,
        );
        capture(
            "monitor_channels_home_compact",
            vec2(340., 460.),
            true,
            &mut home,
        );
        let mut native = Desktop::initial();
        native.page = HOME;
        native.session.choosing = true;
        capture(
            "monitor_channels_first_start",
            vec2(420., 680.),
            false,
            &mut native,
        );
        capture(
            "monitor_channels_first_compact",
            vec2(340., 460.),
            true,
            &mut native,
        );
        native.session.choosing = false;
        native.session.example_multi();
        native.multi_view.example(true);
        capture(
            "monitor_channels_multi",
            vec2(420., 680.),
            false,
            &mut native,
        );
        native.multi_view.example(false);
        capture(
            "monitor_channels_multi_compact",
            vec2(340., 460.),
            true,
            &mut native,
        );
        native.page = SCRIPTS;
        capture(
            "monitor_channels_scripts_empty",
            vec2(340., 460.),
            true,
            &mut native,
        );
        native.page = HOME;
        native.session.example("absent");
        capture(
            "monitor_channels_native",
            vec2(420., 680.),
            false,
            &mut native,
        );
        native.session.example("disconnected");
        capture(
            "monitor_channels_native_compact",
            vec2(340., 460.),
            true,
            &mut native,
        );
        native.session.example_wrapper("absent");
        capture(
            "monitor_channels_native_conflict",
            vec2(340., 460.),
            false,
            &mut native,
        );
        native.session.example_transition("backed_up");
        capture(
            "monitor_channels_native_restore",
            vec2(340., 460.),
            true,
            &mut native,
        );
        native.session.example_transition("restart_required");
        capture(
            "monitor_channels_native_restart",
            vec2(420., 680.),
            false,
            &mut native,
        );
        native.session.example_transition("review_required");
        capture(
            "monitor_channels_native_review",
            vec2(340., 460.),
            true,
            &mut native,
        );
        native.session.example("active");
        capture(
            "monitor_channels_native_active",
            vec2(340., 460.),
            false,
            &mut native,
        );
        native.page = SCRIPTS;
        native.automation.example();
        native.full_access = true;
        capture(
            "monitor_channels_native_tasks",
            vec2(420., 680.),
            false,
            &mut native,
        );
        native.automation = Default::default();
        native.page = HOME;
        native.session.example_windows();
        capture(
            "monitor_channels_native_windows",
            vec2(420., 680.),
            true,
            &mut native,
        );
        home.daily_example(true);
        capture(
            "monitor_channels_confirm",
            vec2(340., 460.),
            false,
            &mut home,
        );
        let mut home = Desktop::initial();
        home.page = SCRIPTS;
        home.session.example_yomori();
        home.connection_state = Some(live_state.clone());
        for screen in ["handoff", "games", "plans", "transfer"] {
            home.home.example(screen);
            capture(
                &format!("monitor_channels_{screen}"),
                vec2(420., 680.),
                false,
                &mut home,
            );
            if screen == "games" {
                capture(
                    "monitor_channels_games_dark",
                    vec2(420., 680.),
                    true,
                    &mut home,
                );
                capture(
                    "monitor_channels_games_compact",
                    vec2(340., 460.),
                    true,
                    &mut home,
                );
            }
        }

        let mut app = Desktop::initial();
        app.session.example_yomori();
        app.full_access = true;
        app.compatibility = true;
        app.connection = assistance::connection_summary(&live_state);
        app.connection_detail = Some(live_state.to_string());
        app.connection_state = Some(live_state.clone());
        app.rows = vec![json!({
            "pack": "zzz-knight-curtain",
            "digest": "a".repeat(64),
            "activity_name": "骑士帷幕限时活动",
            "game_name": "绝区零",
            "start_date": "2026-04-10",
            "visual": true,
            "installed": true,
            "version": "1.0.0"
        })];
        app.runs.insert(
            "ch1".into(),
            json!({
                "target": "ch1",
                "pack": "zzz-knight-curtain",
                "digest": "a".repeat(64),
                "mode": "event_execute",
                "state": "confirmed",
                "elapsed_ms": 14200
            }),
        );
        app.resources.usage = [Some(24), Some(58), None];
        capture("01_monitor_live", vec2(440., 680.), false, &mut app);
        capture("06_monitor_dark", vec2(440., 680.), true, &mut app);

        let mut cards = Desktop::initial();
        cards.session.example_yomori();
        cards.resources.usage = [Some(36), Some(62), Some(48)];
        let state = json!({"control_allowed":true, "queue_running":true, "channels":[
            {"id":"one", "name":"星海一号", "state":"Connected", "ready":true, "online":true,
                "running_task":{"name":"每日实训", "elapsed":"00:18:42", "progress":"2 / 4"}},
            {"id":"two", "name":"绿洲二号", "state":"Connected", "ready":true, "online":true,
                "running_task":{"name":"收取派遣奖励", "elapsed":"00:03:21", "progress":"1 / 3"}},
            {"id":"three", "name":"远航三号", "state":"Connected", "ready":true, "online":true}
        ]});
        cards.connection_detail = Some(state.to_string());
        cards.connection = assistance::connection_summary(&state);
        cards.connection_state = Some(state);
        capture(
            "monitor_channels_light",
            vec2(420., 715.),
            false,
            &mut cards,
        );
        capture("monitor_channels_dark", vec2(420., 715.), true, &mut cards);
        capture(
            "monitor_channels_compact",
            vec2(340., 460.),
            false,
            &mut cards,
        );

        let running_state = json!({
            "control_allowed": true,
            "queue_running": true,
            "queue": {"isRunning": true, "currentTask": "崩铁货币战争 cwagent", "progress": "1 / 2", "elapsed": "00:18:42"},
            "channels": [
                {"id": "ch1", "name": "camera", "state": "Connected", "online": true, "ready": true, "running_task": {"name": "崩铁货币战争 cwagent", "elapsed": "00:18:42", "type": "wrapper"}}
            ]
        });
        let mut run_app = Desktop::initial();
        run_app.session.example_yomori();
        run_app.compatibility = true;
        run_app.connection = assistance::connection_summary(&running_state);
        run_app.connection_detail = Some(running_state.to_string());
        run_app.connection_state = Some(running_state);
        run_app.runs.insert(
            "ch1".into(),
            json!({
                "target": "ch1",
                "id": "run-1",
                "pack": "knight-event",
                "digest": "b".repeat(64),
                "mode": "event_execute",
                "state": "handoff",
                "route": "slow",
                "reason": "unknown_screen",
                "elapsed_ms": 9500
            }),
        );
        capture("02_monitor_running", vec2(440., 680.), false, &mut run_app);

        // The preview artifact only exports monitor_channels_*.png.
        let mut comm_app = Desktop::initial();
        comm_app.page = 1;
        comm_app.mine = false;
        comm_app.online = vec![
            json!({"id": "zzz-knight-curtain", "activity_name": "骑士帷幕限时活动", "game_name": "绝区零", "start_date": "2026-04-10", "version": "1.0.0", "sha256": "c".repeat(64)}),
            json!({"id": "hsr-currency-war", "activity_name": "货币战争活动指引", "game_name": "崩坏：星穹铁道", "start_date": "2026-04-02", "version": "1.1.0", "sha256": "d".repeat(64)}),
            json!({"id": "sample-new", "activity_name":"探索挑战与限时任务第二阶段", "game_name":"绝区零", "start_date":"2026-04-12", "version":"1.0.0", "sha256":"e".repeat(64)}),
            json!({"id": "sample-update", "activity_name":"街区委托", "game_name":"绝区零", "version":"1.2.0", "sha256":"f".repeat(64)}),
        ];
        comm_app.rows = app.rows.clone();
        comm_app.rows.push(json!({"pack":"sample-update", "activity_name":"街区委托", "game_name":"绝区零", "installed":true, "version":"1.0.0"}));
        comm_app.targets = assistance::merge_targets(&[], Some(&live_state));
        comm_app.target = "ch1".into();
        let sizes = [
            ("", vec2(420., 680.), false),
            ("_dark", vec2(420., 680.), true),
            ("_compact", vec2(340., 460.), false),
        ];
        for (suffix, size, dark) in sizes {
            capture(
                &format!("monitor_channels_community{suffix}"),
                size,
                dark,
                &mut comm_app,
            );
        }

        comm_app.mine = true;
        comm_app.expanded = Some("zzz-knight-curtain".into());
        capture(
            "monitor_channels_mine",
            vec2(420., 680.),
            false,
            &mut comm_app,
        );

        let mut set_app = Desktop::initial();
        set_app.page = 2;
        set_app.updates = update::Updates::preview();
        set_app.full_access = true;
        set_app.compatibility = true;
        for (suffix, size, dark) in sizes {
            capture(
                &format!("monitor_channels_settings{suffix}"),
                size,
                dark,
                &mut set_app,
            );
        }
    }
}
