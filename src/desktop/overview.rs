//! Read-only monitoring never owns the foreground job slot.
use super::*;

impl Desktop {
    pub(super) fn refresh_overview_if_due(&mut self) {
        if self.job.is_some()
            || self.overview.is_some()
            || self.last_overview.elapsed() < Duration::from_secs(5)
        {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.overview = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(service::dispatch("game_targets", json!({})));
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

pub(super) fn foreground(channel: &Value) -> Option<&str> {
    channel["windows"]
        .as_array()?
        .iter()
        .find(|w| w["foreground"] == true && w["shell"] != true)?["process_exe"]
        .as_str()
        .filter(|exe| !exe.is_empty())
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
    fn same_snapshot_paints_identically_during_and_after_poll() {
        for size in [vec2(340., 460.), vec2(420., 680.)] {
            let mut app = Desktop::initial();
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
    }
}
