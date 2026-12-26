use super::*;
#[test]
fn consent_options_and_private_input_are_fail_closed() -> Result<()> {
    let mut a = run(&json!({"action":"help"}))?["start"].clone();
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
    assert!(capture("game_input", Some("smlx-old"), json!({}), |_| panic!()).is_err());
    assert!(!ev::active());
    assert!(policy::validate(&json!({"action":"list","goal":{}})).is_err());
    Ok(())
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
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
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
    });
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
    rows[1]["before"] = pair(8, "d");
    assert!(draft(&rows)?["graph"].is_null());
    assert!(draft(&rows[..1])?["graph"].is_object());
    Ok(())
}
#[test]
fn isolation_stale_revisions_and_reverting_pointers() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let mut t = policy::new_task(&run(&json!({"action":"help"}))?["start"])?;
    let dir = tmp.path().join(queue::id(&t["exploration_id"])?);
    fs::create_dir(&dir)?;
    t["rounds"] =
        json!([{"round_id":"r","state":"sealed","pending":false,"dropped":0,"size":[32,32]}]);
    let mut a = json!({"action":"stage","round_id":"r","reason":"manual","expected_revision":0,"pack":"demo","graphs":{"demo":{"budget":1,"size":[32,32],"entry":"end","nodes":[{"id":"end","region":[0,0,8,8],"sha256":"a".repeat(64),"next":[]}]}}});
    let v = versions::run(&dir, &mut t, &a)?;
    assert_eq!(versions::run(&dir, &mut t, &a)?, v);
    a["parent_version"] = v["version_digest"].clone();
    a["graphs"]["demo"]["nodes"][0]["sha256"] = json!("b".repeat(64));
    assert!(versions::run(&dir, &mut t, &a).is_err());
    a["expected_revision"] = json!(1);
    let v2 = versions::run(&dir, &mut t, &a)?;
    assert_ne!(v2["digest"], v["digest"]);
    versions::run(
        &dir,
        &mut t,
        &json!({"action":"checkout","version_digest":v["version_digest"],"expected_revision":2}),
    )?;
    assert_eq!(store::load(&dir)?["testing"], v["version_digest"]);
    assert!(!dir.join("active.json").exists());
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
