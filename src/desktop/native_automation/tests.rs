use super::*;

fn run() -> Run {
    Run {
        name: "示例".into(),
        session: json!({"session_id":3,"session_generation":"one"}),
        id: "job1".into(),
        state: "running".into(),
        released: false,
        queue: None,
    }
}

#[test]
fn only_the_original_terminal_receipt_can_release_a_run() {
    let mut current = run();
    let mut reply =
        json!({"session":current.session,"run_id":"job1","state":"ended","release":"held"});
    current.update(&reply).unwrap();
    assert!(!current.released);
    reply["release"] = json!("verified");
    for (key, value) in [
        ("run_id", json!("other")),
        (
            "session",
            json!({"session_id":3,"session_generation":"two"}),
        ),
        ("state", json!("running")),
        ("state", json!("unknown")),
    ] {
        let mut wrong = reply.clone();
        wrong[key] = value;
        assert!(current.update(&wrong).is_err());
        assert!(!current.released);
    }
    current.update(&reply).unwrap();
    assert!(current.released);
}

#[test]
fn loss_of_a_reply_locks_without_another_dispatch() {
    let (tx, rx) = mpsc::channel();
    let mut panel = Panel {
        run: Some(run()),
        job: Some(Job {
            kind: Work::Stop,
            rx,
        }),
        ..Default::default()
    };
    drop(tx);
    panel.tick(&egui::Context::default(), None, false);
    assert!(panel.locked && panel.busy() && panel.job.is_none());
    assert_eq!(panel.run.as_ref().unwrap().id, "job1");
}

#[test]
fn names_do_not_authorize_an_updated_program_or_another_task() {
    let mut task = Task {
        task_id: "demo".into(),
        name: "测试".into(),
        version: 1,
        digest: "a".repeat(64),
        program_sha256: String::new(),
        config_sha256: String::new(),
    };
    let link = Connection {
        session: run().session,
        approved: vec![json!({"task_id":"demo","digest":task.digest})],
        frames: false,
    };
    assert!(link.permits(&task));
    task.digest = "b".repeat(64);
    assert!(!link.permits(&task));
    task.digest = "a".repeat(64);
    task.task_id = "other".into();
    assert!(!link.permits(&task));
}

#[test]
fn mismatched_install_digest_never_starts_a_worker() {
    let mut panel = Panel {
        preview: Some(Preview {
            previous: None,
            dir: PathBuf::new(),
            trusted: "b".repeat(64),
            task: Task {
                task_id: "demo".into(),
                name: "测试".into(),
                version: 1,
                digest: "a".repeat(64),
                program_sha256: String::new(),
                config_sha256: String::new(),
            },
        }),
        ..Default::default()
    };
    panel.install(&egui::Context::default());
    assert!(panel.job.is_none() && panel.message.contains("不匹配"));
}

#[test]
fn queue_panel_tracks_the_exact_session_order_and_digest() -> Result<()> {
    let mut panel = Panel::default();
    panel.example();
    let mut tasks = panel.tasks;
    let mut next = tasks[0].clone();
    next.task_id = "next".into();
    next.digest = "b".repeat(64);
    tasks.push(next);
    let session = run().session;
    let mut reply = json!({"session":session,"batch_id":"c".repeat(32),"run_id":"first","position":1,"total":2,"task_id":tasks[0].task_id,"digest":tasks[0].digest,"state":"running","released":false,"release":"held"});
    let mut q = Run::queued(session, tasks.clone(), &reply)?;
    let old = reply.clone();
    reply["position"] = json!(2);
    assert!(q.update(&reply).is_err());
    reply["task_id"] = json!(tasks[1].task_id);
    reply["digest"] = json!(tasks[1].digest);
    assert!(q.update(&reply).is_err());
    reply["run_id"] = json!("second");
    q.update(&reply)?;
    assert!(q.update(&old).is_err());
    reply["state"] = json!("ended");
    assert!(q.update(&reply).is_err());
    reply["released"] = json!(true);
    reply["release"] = json!("verified");
    q.update(&reply)?;
    assert!(q.released);
    let queue = q.queue.as_ref().unwrap();
    assert!(queue.rows(&q.state).all(|(_, status)| status == "已释放"));
    Ok(())
}

#[test]
fn queue_details_distinguish_release_from_unstarted_items() -> Result<()> {
    let mut panel = Panel::default();
    panel.example();
    let tasks: Vec<_> = ["one", "two", "three", "four"]
        .map(|id| Task {
            task_id: id.into(),
            ..panel.tasks[0].clone()
        })
        .into();
    let session = run().session;
    let first = json!({
        "session":session, "batch_id":"d".repeat(32), "run_id":"first", "position":1,
        "total":4, "task_id":"one", "digest":tasks[0].digest, "state":"running",
        "released":false, "release":"held"
    });
    for (state, released, expected) in [
        ("running", false, ["运行中", "排队中", "排队中"]),
        (
            "awaiting_release",
            false,
            ["待确认释放", "排队中", "排队中"],
        ),
        ("stopping", false, ["正在停止", "未启动", "未启动"]),
        ("stopped", true, ["已停止", "未启动", "未启动"]),
        ("failed", true, ["运行失败", "未启动", "未启动"]),
        ("blocked", true, ["已释放", "未能启动", "未启动"]),
    ] {
        let mut current = Run::queued(session.clone(), tasks.clone(), &first)?;
        let mut reply = first.clone();
        reply["position"] = json!(2);
        reply["run_id"] = json!("second");
        reply["task_id"] = json!("two");
        reply["state"] = json!(state);
        reply["released"] = json!(released);
        reply["release"] = json!(if released { "verified" } else { "held" });
        current.update(&reply)?;
        let queue = current.queue.as_ref().unwrap();
        let rows: Vec<_> = queue
            .rows(&current.state)
            .map(|(task, status)| (task.task_id.as_str(), status))
            .collect();
        assert_eq!(
            rows,
            [
                ("one", "已释放"),
                ("two", expected[0]),
                ("three", expected[1]),
                ("four", expected[2]),
            ],
            "{state}"
        );
    }
    Ok(())
}

#[test]
fn queue_details_expand_without_dispatch_and_hide_on_lost_receipt() {
    for size in [egui::vec2(340., 460.), egui::vec2(420., 680.)] {
        let ctx = egui::Context::default();
        let mut panel = Panel::default();
        panel.example();
        let mut tasks = panel.tasks.clone();
        tasks.push(Task {
            name: "很长的脚本名称".repeat(8),
            task_id: "later".into(),
            ..tasks[0].clone()
        });
        let render = |panel: &mut Panel, events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| panel.show_run(ui, true));
                },
            )
        };
        let find = |frame: &egui::FullOutput, label: &str| {
            frame.shapes.iter().find_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.text() == label => {
                    let center = t.pos + t.galley.size() * 0.5;
                    s.clip_rect.contains(center).then_some(center)
                }
                _ => None,
            })
        };
        panel.run = Some(run());
        assert!(find(&render(&mut panel, vec![]), "队列详情").is_none());
        panel.run = Some(Run {
            queue: Some(Progress {
                tasks,
                position: 1,
                run_id: "first".into(),
            }),
            state: "awaiting_release".into(),
            ..run()
        });
        let closed = render(&mut panel, vec![]);
        assert!(find(&closed, "排队中").is_none());
        let pos = find(&closed, "队列详情").unwrap();
        for pressed in [true, false] {
            let events = vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    pressed,
                    button: egui::PointerButton::Primary,
                    modifiers: egui::Modifiers::NONE,
                },
            ];
            let _ = render(&mut panel, events);
        }
        let open = render(&mut panel, vec![]);
        for label in ["待确认释放", "排队中", "停止队列"] {
            assert!(find(&open, label).is_some(), "{label}");
        }
        assert!(panel.job.is_none());
        panel.failed(Work::Track);
        let locked = render(&mut panel, vec![]);
        for label in ["队列详情", "排队中", "停止队列"] {
            assert!(find(&locked, label).is_none(), "{label}");
        }
    }
}
