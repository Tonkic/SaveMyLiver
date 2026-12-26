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
