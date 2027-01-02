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
    Ok(())
}
