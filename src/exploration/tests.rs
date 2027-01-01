use super::*;
#[test]
fn consent_options_and_private_input_are_fail_closed() -> Result<()> {
    let mut a = run(&Offline, &json!({"action":"help"}))?["start"].clone();
    a["action"] = json!("start");
    policy::validate(&a)?;
    let t = policy::new_task(&a)?;
    policy::remaining(&t)?;
    a["confirm_record"] = json!(false);
    assert!(policy::validate(&a).is_err());
    a["limits"]["rounds"] = json!(0);
    assert!(policy::new_task(&a).is_err());
    for action in [
        json!({"type":"type","text":"secret"}),
        json!({"type":"raw"}),
        json!({"type":"key","key":"password"}),
    ] {
        assert!(!policy::allowed(
            "game_input",
            &json!({"actions":[{"type":"click"},action]})
        ));
    }
    assert!(
        capture(
            &Offline,
            "game_input",
            Some("smlx-old"),
            json!({}),
            |_| panic!()
        )
        .is_err()
    );
    assert!(!ev::active());
    assert!(policy::validate(&json!({"action":"list","goal":{}})).is_err());
    Ok(())
}
#[test]
fn trial_options_are_rejected_before_any_window_or_catalog_lookup() {
    let mut request = json!({"pack":"example","experiment":{"exploration_id":"local","version_digest":"a".repeat(64),"round_id":"r"}});
    for field in [
        "allow_busy_queue",
        "ignore_loop",
        "cache_frames",
        "adaptive_contrast",
    ] {
        for value in [true, false] {
            request[field] = json!(value);
            for tool in ["event_watch", "event_execute"] {
                let err = trial::route(tool, &request).unwrap_err();
                assert_eq!(err.to_string(), "conflicting experiment options");
            }
        }
        request.as_object_mut().unwrap().remove(field);
    }
    request["experiment"]
        .as_object_mut()
        .unwrap()
        .remove("round_id");
    for name in ["event_watch", "event_execute"] {
        assert_eq!(
            trial::route(name, &request).unwrap_err().to_string(),
            "invalid experiment reference"
        );
    }
}

#[test]
fn segments_are_pinned_and_nonblocking() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path();
    let guard = store::lock(dir, "writer")?;
    assert!(store::lock(dir, "writer").is_err());
    drop(guard);
    let (tx, done) = store::writer(dir, &json!({}))?;
    tx.try_send(json!({"substep":1,"action":{"kind":"observe"}}))?;
    drop(tx);
    let pin = done.recv_timeout(Duration::from_secs(2))??;
    let r = json!({"calls":[{"first":1,"count":1,"lost":0,"segment":pin}]});
    assert_eq!(summary::rows(dir, &r, 1, 1)?.len(), 1);
    fs::write(dir.join(pin), b"changed")?;
    assert!(summary::rows(dir, &r, 1, 1).is_err());
    Ok(())
}
#[test]
fn repeated_frames_and_unknown_release_never_confirm() -> Result<()> {
    let rx = sample_capture(1);
    repeated_and_missing(rx)
}
fn sample_capture(capacity: usize) -> std::sync::mpsc::Receiver<Value> {
    let (tx, rx) = std::sync::mpsc::sync_channel(capacity);
    ev::install(ev::Capture {
        regions: vec![[0, 0, 8, 8]],
        generation: json!(2),
        origin: [0, 0],
        remaining: 4,
        channel: "a".into(),
        reference: "r".into(),
        size: [16, 16],
        deadline: Instant::now() + Duration::from_secs(5),
        tx,
        source: "game_input".into(),
        start: Instant::now(),
        dropped: 0,
        count: 0,
        spent: 0,
        failed: false,
        frames: Default::default(),
        current: Value::Null,
        node: Value::Null,
        closed: json!("unknown"),
        context: Value::Null,
        deferred: Default::default(),
    });
    rx
}
#[test]
fn drag_release_stays_with_the_press_and_requires_its_lease() -> Result<()> {
    let rx = sample_capture(4);
    ev::request(
        &json!({"action":"mouse_down","button":"left","x":1,"y":1}),
        false,
    )?;
    ev::lease_receipt("mouse_down", &Value::Null, &json!({"dispatched":true}))?;
    ev::request(&json!({"action":"move","x":3,"y":4}), false)?;
    ev::lease_receipt("move", &Value::Null, &json!({"dispatched":true}))?;
    assert!(rx.try_recv().is_err());
    assert!(ev::lease_receipt("mouse_up", &json!("left"), &json!({})).is_err());
    assert!(ev::lease_receipt("close", &Value::Null, &json!({})).is_err());
    ev::lease_receipt("mouse_up", &json!("left"), &json!({"released":true}))?;
    let mut c = ev::take();
    c.flush();
    let press = rx.try_recv()?;
    assert_eq!(press["action"]["kind"], "mouse_down");
    assert_eq!(press["released"], true);
    let movement = rx.try_recv()?;
    assert_eq!(movement["action"]["kind"], "move");
    assert_ne!(movement["released"], true);
    assert!(!c.failed);
    Ok(())
}
fn repeated_and_missing(rx: std::sync::mpsc::Receiver<Value>) -> Result<()> {
    assert!(ev::verify("b", Some("r"), [16, 16], [0, 0]).is_err());
    let image = image::RgbImage::new(8, 8);
    let f = |seq| {
        ev::frame(
            &json!({"sessionGeneration":2,"stream":"s","sourceSeq":seq}),
            &image,
            [0, 0, 8, 8],
        )
    };
    f(1)?;
    f(1)?;
    for key in ["left", "space"] {
        ev::request(&json!({"action":"key_down","key":key}), false)?;
        ev::lease_receipt("key_down", &Value::Null, &json!({"dispatched":true}))?;
    }
    assert!(ev::lease_receipt("key_up", &json!("space"), &json!({"released":false})).is_err());
    ev::lease_receipt("key_up", &json!("space"), &json!({"released":true}))?;
    let mut c = ev::take();
    assert_eq!(c.current["released"], true);
    assert_eq!(c.deferred[0]["released"], "unknown");
    ev::install(c);
    ev::lease_receipt("key_up", &json!("left"), &json!({"released":true}))?;
    c = ev::take();
    assert_eq!(c.deferred[0]["released"], true);
    c.deferred.clear();
    c.current = Value::Null;
    c.spent = 0;
    ev::install(c);
    f(1)?;
    f(1)?;
    let action = json!({"action":"click","x":1,"y":1,"unexpected":"secret"});
    ev::request(&action, true)?;
    ev::receipt("stateless", &json!({"dispatched":true,"private":"secret"}));
    f(2)?;
    f(3)?;
    let mut c = ev::take();
    c.flush();
    c.begin(json!({"kind":"observe"}));
    c.flush();
    assert_eq!(c.dropped, 1);
    let row = rx.try_recv()?;
    assert!(!row.to_string().contains("secret"));
    assert_eq!(row["released"], "unknown");
    assert_eq!(row["screen_changed"], "unknown");
    Ok(())
}

#[test]
fn continuous_segment_stops_at_the_first_gap() -> Result<()> {
    let pair = |i: u64, h: &str| json!([{"seq":i,"local_us":i,"stream":"s","samples":[h.repeat(64)]},{"seq":i+1,"local_us":i+1,"stream":"s","samples":[h.repeat(64)]}]);
    let step = |i: u64, a: &str, b: &str| json!({"source":"game_input","step_id":i,"issue":"","request_us":i+2,"response_us":i+3,"action":{"kind":"mouse_down","button":"left","point":[3,4]},"dispatched":true,"released":true,"call":{"failed":false,"closed":true,"count":1},"before":pair(i,a),"after":pair(i+4,b)});
    let mut rows = [step(1, "a", "b"), step(8, "b", "c")];
    let draft = |rows: &[Value]| {
        crate::demonstration::segment::draft(&json!([32, 32]), &[[0, 0, 8, 8]], rows)
    };
    let graph = draft(&rows)?["graph"].clone();
    assert_eq!(graph["nodes"][2]["next"], json!([]));
    let frames = json!([{"id":"a","hits":["s0"]},{"id":"b","hits":["s1"]},{"id":"c","hits":["s2"]},{"id":"d","hits":["s2"]}]);
    assert_eq!(
        crate::modules::replay(json!({"graph":graph,"frames":frames}))?["reason"],
        "confirmed"
    );
    let mut observed = [
        rows[0].clone(),
        json!({"issue":"","action":{"kind":"observe"},"after":pair(8,"b")}),
        step(11, "b", "c"),
    ];
    assert!(draft(&observed)?["graph"].is_object());
    observed[1]["after"] = pair(8, "d");
    assert_eq!(draft(&observed)?["issues"][0]["reason"], "observation_gap");
    observed[1]["after"] = Value::Null;
    assert!(draft(&observed)?["graph"].is_null());
    rows[1]["before"] = pair(8, "d");
    assert!(draft(&rows)?["graph"].is_null());
    assert!(draft(&rows[..1])?["graph"].is_object());
    Ok(())
}
#[test]
fn isolation_stale_revisions_and_reverting_pointers() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let mut t = policy::new_task(&run(&Offline, &json!({"action":"help"}))?["start"])?;
    let dir = tmp.path().join(queue::id(&t["exploration_id"])?);
    fs::create_dir(&dir)?;
    t["rounds"] =
        json!([{"round_id":"r","state":"sealed","pending":false,"dropped":0,"size":[32,32]}]);
    let mut a = json!({"action":"stage","round_id":"r","reason":"manual","expected_revision":0,"pack":"demo","graphs":{"demo":{"budget":1,"size":[32,32],"entry":"end","nodes":[{"id":"end","region":[0,0,8,8],"sha256":"a".repeat(64),"next":[]}]}}});
    let v = versions::run(&Offline, &dir, &mut t, &a)?;
    assert_eq!(versions::run(&Offline, &dir, &mut t, &a)?, v);
    a["parent_version"] = v["version_digest"].clone();
    a["graphs"]["demo"]["nodes"][0]["sha256"] = json!("b".repeat(64));
    assert!(versions::run(&Offline, &dir, &mut t, &a).is_err());
    a["expected_revision"] = json!(1);
    let v2 = versions::run(&Offline, &dir, &mut t, &a)?;
    assert_ne!(v2["digest"], v["digest"]);
    versions::run(
        &Offline,
        &dir,
        &mut t,
        &json!({"action":"checkout","version_digest":v["version_digest"],"expected_revision":2}),
    )?;
    assert_eq!(store::load(&dir)?["testing"], v["version_digest"]);
    assert!(!dir.join("active.json").exists());
    Ok(())
}
#[test]
fn expiration_skips_locked_records_and_rejects_overquota_writes() -> Result<()> {
    let root = tempfile::tempdir()?;
    let mut task = policy::new_task(&run(&Offline, &json!({"action":"help"}))?["start"])?;
    let dir = root.path().join(queue::id(&task["exploration_id"])?);
    fs::create_dir(&dir)?;
    task["expires"] = json!(1);
    task["capacity_mib"] = json!(1);
    let guard = store::lock(&dir, "writer")?;
    store::save(&dir, &task)?;
    assert!(store::list(root.path())?.is_empty());
    assert!(dir.exists());
    assert!(store::delete(&dir).is_err());
    assert_eq!(store::load(&dir)?, task);
    let full = File::create_new(dir.join("filled"))?;
    full.set_len(1 << 20)?;
    drop(full);
    assert!(store::writer(&dir, &task).is_err());
    assert!(store::save(&dir, &task).is_err());
    assert_eq!(store::load(&dir)?, task);
    drop(guard);
    assert!(store::list(root.path())?.is_empty());
    assert!(!dir.exists());
    Ok(())
}

#[test]
fn changing_the_testing_pointer_does_not_replenish_limits() -> Result<()> {
    let task = policy::new_task(&run(&Offline, &json!({"action":"help"}))?["start"])?;
    for (field, limit) in [
        ("spent", "actions"),
        ("failures", "failures"),
        ("stalled", "no_progress_rounds"),
    ] {
        let mut exhausted = task.clone();
        exhausted[field] = task["limits"][limit].clone();
        exhausted["testing"] = json!("b".repeat(64));
        assert!(policy::remaining(&exhausted).is_err());
    }
    let mut expired = task;
    expired["created"] = json!(now()?.saturating_sub(301));
    assert!(policy::remaining(&expired).is_err());
    Ok(())
}

#[test]
fn single_peak_is_not_stability() {
    let mut t = json!({"versions":{"a":{},"b":{}},"rounds":[]});
    for (i, (pin, value)) in [("a", 12), ("b", 15), ("b", 14), ("b", 13), ("b", 0)]
        .into_iter()
        .enumerate()
    {
        t["rounds"].as_array_mut().unwrap().push(json!({"trial_id":i,"parent_version":pin,"state":"sealed","pending":false,"dropped":0,"outcome":{"version":pin,"verified":value>0,"value":value}}));
        compare::update(&mut t, i);
        assert_eq!(t["best_observed"]["version"], "a");
        assert_eq!(t["stable"].is_object(), i == 3);
    }
}

#[test]
fn rating_trials_do_not_treat_a_lower_grade_or_missing_evidence_as_progress() -> Result<()> {
    let mut t = policy::new_task(&run(&Offline, &json!({"action":"help"}))?["start"])?;
    t["goal"] = json!({"metric":"rating","condition":"finish","threshold":1,"sha256":"a".repeat(64),"levels":[{"label":"S","sha256":"b".repeat(64)},{"label":"A","sha256":"c".repeat(64)},{"label":"B","sha256":"d".repeat(64)}]});
    for (i, (version, letter, expected_best)) in [
        ("v1", "c", "v1"),
        ("v2", "d", "v1"),
        ("v2", "e", "v1"),
        ("v3", "b", "v3"),
    ]
    .into_iter()
    .enumerate()
    {
        t["versions"][version] = json!({});
        t["rounds"].as_array_mut().unwrap().push(json!({"trial_id":format!("trial-{i}"),"parent_version":version,"state":"sealed","pending":false,"dropped":0,"goal_met":"unknown","calls":[{"spent":1,"reason":"graph_terminal"}]}));
        let f = |n: u64| json!({"stream":"s","seq":n,"local_us":n,"samples":["a".repeat(64),letter.repeat(64)]});
        let mut result = Ok(json!({"reason":"confirmed","graph_terminal":"finish"}));
        trial::complete(&mut t, i, &mut result, false, true, &json!([f(1), f(2)]));
        compare::update(&mut t, i);
        assert_eq!(t["best_observed"]["version"], expected_best);
        assert_eq!(t["stopped"] == true, i == 3);
        if i == 2 {
            assert!(t["rounds"][i]["outcome"]["value"].is_null());
        }
    }
    assert!(policy::remaining(&t).is_err());
    Ok(())
}
