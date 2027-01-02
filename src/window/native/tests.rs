use super::{control::*, entry::*, preview::observe};
use crate::{
    backend::{Id, SessionKey},
    session_agent::{Action, Failure, Release, Reply, Request, Target, TargetInfo},
};
use anyhow::Result;
use image::RgbImage;
use serde_json::{Value, json};
use std::{fs, time::Instant};

fn args() -> Value {
    json!({"session":{"backend":"native","session_id":7,"session_generation":"a".repeat(32)},
        "process_exe":"demo.exe", "action":{"type":"click","x":5,"y":8}})
}

fn target() -> Target {
    Target {
        pid: 18,
        hwnd: 35,
        size: [32, 24],
    }
}

#[test]
fn only_exact_native_session_and_typed_input_are_accepted() -> Result<()> {
    let mut a = args();
    assert!(direct_action(&a, target().size).is_err());
    a["confirm_input"] = json!(true);
    let selected = Selection::parse("game_input", &a)?;
    assert_eq!(selected.lane, "native-7");
    assert_eq!(selected.pin.session_id, Id::Number(7));
    assert_eq!(selected.exe, "demo.exe");
    for key in [
        "channel",
        "channel_id",
        "target",
        "auto_connect",
        "force",
        "allow_busy_queue",
        "hwnd",
        "control_token",
        "password",
        "session_generation",
    ] {
        let mut bad = a.clone();
        bad[key] = json!(false);
        assert!(Selection::parse("game_input", &bad).is_err(), "{key}");
    }
    for (key, value) in [
        ("backend", json!("multi")),
        ("session_id", json!(0)),
        ("session_id", json!("7")),
        ("session_generation", json!(7)),
        ("session_generation", json!("deadbeef")),
        ("hwnd", json!(12)),
    ] {
        let mut bad = a.clone();
        bad["session"][key] = value;
        assert!(Selection::parse("game_input", &bad).is_err());
    }
    for exe in ["", ".exe", "*.exe", "x/demo.exe", " demo.exe", "d:demo.exe"] {
        let mut bad = a.clone();
        bad["process_exe"] = json!(exe);
        assert!(Selection::parse("game_input", &bad).is_err());
    }
    for action in [
        json!({"type":"raw"}),
        json!({"type":"click","x":32,"y":0}),
        json!({"type":"key","key":"Win"}),
        json!({"type":"key","key":"Alt+F4"}),
        json!({"type":"key","key":"w","hold_ms":2001}),
        json!({"type":"key","key":"w","control_token":"a"}),
        json!({"type":"click","x":5,"y":8,"hwnd":35}),
    ] {
        assert!(
            direct_action(
                &json!({"action":action,"confirm_input":true}),
                target().size
            )
            .is_err()
        );
    }
    for (key, vk) in [("w", b'W'), ("ENTER", 13), ("left", 37), ("1", b'1')] {
        let mut k = json!({"action":{"type":"key","key":key}});
        assert!(direct_action(&k, target().size).is_err());
        k["confirm_input"] = json!(true);
        assert!(
            matches!(direct_action(&k,target().size)?,Action::Key{vk:code,hold_ms:60} if code==vk)
        );
        for ms in [json!(0), json!(1.5), json!(null), json!("60"), json!(65536)] {
            k["action"]["hold_ms"] = ms;
            assert!(direct_action(&k, target().size).is_err());
        }
    }
    assert!(matches!(
        direct_action(&a, target().size)?,
        Action::Click { x: 5, y: 8 }
    ));
    Ok(())
}

#[test]
fn button_requires_exact_label_position_and_explicit_confirmation() -> Result<()> {
    let mut a = args();
    a["action"] = json!({"type":"invoke_button","x":5,"y":8,"name":"刷新"});
    assert!(direct_action(&a, target().size).is_err());
    a["confirm_input"] = json!(true);
    Selection::parse("game_input", &a)?;
    assert!(
        matches!(direct_action(&a,target().size)?,Action::InvokeButton{x:5,y:8,name} if name=="刷新")
    );
    for (field, bad) in [
        ("x", json!(-1)),
        ("y", json!(24)),
        ("x", json!(32)),
        ("x", json!(1.5)),
        ("name", json!("")),
        ("name", json!("  ")),
        ("name", json!("a\nb")),
        ("name", json!("A".repeat(129))),
        ("hwnd", json!(35)),
        ("key", json!("ENTER")),
    ] {
        let mut invalid = a.clone();
        invalid["action"][field] = bad;
        assert!(direct_action(&invalid, target().size).is_err(), "{field}");
    }
    Ok(())
}

#[test]
fn single_writer_and_pending_survive_generation_changes() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let mut a = args();
    let first = Selection::parse("game_input", &a)?;
    let (lock, scoped) = first.lock(root)?;
    a["session"]["session_generation"] = json!("b".repeat(32));
    let next = Selection::parse("game_input", &a)?;
    assert!(next.lock(root).is_err());
    drop(lock);
    for marker in [
        scoped,
        crate::dispatch::input_pending_path(root, None),
        root.join("STOP"),
        root.join("local/builtin-v1/native-7.pending"),
        root.join("runs/rust-daily/pending.json"),
        root.join(crate::dispatch::UPDATE_PENDING),
    ] {
        fs::create_dir_all(marker.parent().unwrap())?;
        fs::write(&marker, b"unknown")?;
        assert!(next.lock(root).is_err());
        assert_eq!(fs::read(&marker)?, b"unknown");
        fs::remove_file(marker)?;
    }
    Ok(())
}

#[test]
fn duplicate_or_background_windows_cannot_receive_input() -> Result<()> {
    let row = TargetInfo {
        target: target(),
        foreground: true,
        process_exe: "Demo.EXE".into(),
    };
    assert_eq!(select(vec![row.clone()], "demo.exe")?, target());
    let mut other = row.clone();
    other.target.hwnd += 1;
    other.foreground = false;
    assert!(select(vec![row, other.clone()], "demo.exe").is_err());
    assert!(select(vec![other], "demo.exe").is_err());
    Ok(())
}

#[test]
fn permit_is_bound_to_the_exact_generation_target_and_local_lifetime() -> Result<()> {
    let pin: SessionKey = serde_json::from_value(args()["session"].clone())?;
    let mut stale = pin.clone();
    stale.session_generation = Id::Token("f".repeat(32));
    let mut other = target();
    other.hwnd += 1;
    let now = Instant::now();
    let issue = || Permit::issue(&pin, &target(), 51, now);
    let p = issue();
    assert_ne!(p.token, issue().token);
    let token = p.token.clone();
    let mut issued = Some(p);
    assert_eq!(consume(&mut issued, &pin, &target(), &token, now)?, 51);
    assert_eq!(
        consume(&mut issued, &pin, &target(), &token, now),
        Err(Failure::Stale)
    );
    for (session, window, at, forged) in [
        (&stale, target(), now, false),
        (&pin, other, now, false),
        (&pin, target(), now + TTL, false),
        (&pin, target(), now, true),
    ] {
        let p = issue();
        let token = if forged {
            format!("{:032x}", 51)
        } else {
            p.token.clone()
        };
        let mut issued = Some(p);
        assert_eq!(
            consume(&mut issued, session, &window, &token, at),
            Err(Failure::Stale)
        );
        assert!(issued.is_none());
    }
    Ok(())
}

#[test]
fn input_rejects_relative_motion_system_keys_and_out_of_bounds_points() {
    for action in [
        Action::Click { x: 32, y: 0 },
        Action::Click { x: 0, y: 24 },
        Action::Key {
            vk: 0x5b,
            hold_ms: 60,
        },
        Action::Key {
            vk: b'W',
            hold_ms: 0,
        },
        Action::Key {
            vk: b'W',
            hold_ms: 2001,
        },
        Action::MoveRelative { dx: 1, dy: 0 },
    ] {
        assert!(check_action(&action, target().size).is_err());
    }
    assert!(
        check_action(
            &Action::Key {
                vk: b'W',
                hold_ms: 60
            },
            target().size
        )
        .is_ok()
    );
}

#[test]
fn unknown_or_missing_release_never_retries_or_clears_the_marker() -> Result<()> {
    for outcome in [
        Err(Failure::Unknown),
        Ok(Reply::Input {
            release: Release::Verified,
        }),
        Ok(Reply::Input {
            release: Release::Held,
        }),
        Ok(Reply::Input {
            release: Release::Unknown,
        }),
        Ok(Reply::Targets(vec![])),
    ] {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("pending");
        let mut calls = 0;
        assert!(
            dispatch_once(&path, "native-7", false, || {
                calls += 1;
                assert!(path.exists());
                outcome
            })
            .is_err()
        );
        assert_eq!(calls, 1);
        assert!(path.exists());
        assert!(dispatch_once(&path, "native-7", false, || panic!("must not retry")).is_err());
    }
    Ok(())
}

#[test]
fn watch_requires_distinct_matching_frames_and_never_requests_control() -> Result<()> {
    let img = RgbImage::new(32, 24);
    let digest = crate::anchors::fingerprint(&img, [0, 0, 16, 16])?;
    let p = crate::modules::Program::from_reader("sample", |_| {
        Ok(json!({"size":[32,24],"entry":"start","budget":1,"nodes":[
            {"id":"start","region":[0,0,16,16],"sha256":digest,"skill":"click_handoff","click":[5,8],"next":[]}
        ]}))
    })?;
    let pin = json!({"pack":"sample","digest":p.digest});
    assert!(approve(&p, &pin, target().size, false, false).is_ok());
    assert!(approve(&p, &pin, target().size, false, true).is_err());
    assert!(
        approve(
            &p,
            &json!({"pack":"sample","digest":"b".repeat(64)}),
            target().size,
            true,
            false
        )
        .is_err()
    );
    assert!(approve(&p, &pin, [33, 24], true, false).is_err());
    let live = json!({"pack":"sample","digest":p.digest,"confirm_input":true});
    assert!(
        approve(&p, &live, target().size, true, true)
            .unwrap_err()
            .to_string()
            .contains("unsupported")
    );
    let mut reviewed = live.clone();
    reviewed["review_steps"] = json!(true);
    approve(&p, &reviewed, target().size, true, true)?;
    assert!(approve(&p, &reviewed, target().size, false, true).is_err());
    let mut raw = p.raw.clone();
    raw["nodes"][0]["preposition"] = json!(true);
    let unsupported = crate::modules::Program::from_reader("sample", |_| Ok(raw.clone()))?;
    reviewed["digest"] = json!(unsupported.digest);
    assert!(approve(&unsupported, &reviewed, target().size, true, true).is_err());
    for (second, changed, success) in [
        (10, false, false),
        (9, false, false),
        (11, true, false),
        (11, false, true),
    ] {
        let mut n = 0;
        let out = observe(
            &p,
            false,
            || Ok(()),
            |request| {
                assert!(matches!(request, Request::Frame { .. }));
                n += 1;
                let mut pixels = img.clone();
                if changed && n == 2 {
                    pixels.put_pixel(0, 0, image::Rgb([1; 3]));
                }
                Ok((if n == 1 { 10 } else { second }, pixels))
            },
            &target(),
        );
        assert_eq!(success, out.is_ok());
        if success {
            let out = out?;
            assert_eq!(out["reason"], "before_click");
            assert_eq!(out["input_authorized"], false);
            assert_eq!(out["input_dispatched"], false);
            assert_eq!(out["frames"], 2);
        }
    }
    Ok(())
}

#[test]
fn wait_only_graph_respects_stop_budget_and_both_terminal_frames() -> Result<()> {
    let a = RgbImage::new(32, 24);
    let b = RgbImage::from_pixel(32, 24, image::Rgb([17; 3]));
    let first = crate::anchors::fingerprint(&a, [0, 0, 16, 16])?;
    let last = crate::anchors::fingerprint(&b, [0, 0, 16, 16])?;
    let graph = |budget: usize| {
        crate::modules::Program::from_reader("waiter", |_| {
            Ok(json!({
                "size":[32,24],"entry":"start","budget":budget,"nodes":[
                    {"id":"start","region":[0,0,16,16],"sha256":first,"skill":"wait","next":["end"]},
                    {"id":"end","region":[0,0,16,16],"sha256":last,"next":[]}
                ]
            }))
        })
    };
    let p = graph(1)?;
    let args = json!({"pack":"waiter","digest":p.digest,"confirm_input":true});
    approve(&p, &args, target().size, true, true)?;
    assert!(approve(&p, &args, target().size, false, true).is_err());
    let run = |p: &crate::modules::Program, stop_at: u64| {
        let count = std::cell::Cell::new(0u64);
        let result = observe(
            p,
            true,
            || {
                anyhow::ensure!(count.get() < stop_at, "stopped");
                Ok(())
            },
            |req| {
                assert!(matches!(req, Request::Frame { target: ref t } if *t == target()));
                count.set(count.get() + 1);
                Ok((
                    count.get(),
                    if count.get() <= 3 {
                        a.clone()
                    } else {
                        b.clone()
                    },
                ))
            },
            &target(),
        );
        (count.get(), result)
    };
    let (count, result) = run(&p, 6);
    let out = result?;
    assert_eq!(count, 5);
    assert_eq!(out["reason"], "confirmed");
    assert_eq!(out["trace"], json!(["start"]));
    assert_eq!(out["input_dispatched"], false);
    for stop in [0, 1, 4, 5] {
        let (count, result) = run(&p, stop);
        assert_eq!(count, stop);
        assert!(result.is_err());
    }
    let (count, result) = run(&graph(0)?, 6);
    assert_eq!(count, 2);
    assert!(result.unwrap_err().to_string().contains("budget"));
    Ok(())
}

#[test]
fn only_button_receipt_or_definite_refusal_can_settle_invocation() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("pending");
    assert!(dispatch_once(&path, "native-7", true, || Err(Failure::Unsupported)).is_err());
    assert!(!path.try_exists()?);
    dispatch_once(&path, "native-7", true, || Ok(Reply::ButtonInvoked))?;
    assert!(!path.try_exists()?);
    dispatch_once(&path, "native-7", false, || Ok(Reply::WindowPair))?;
    for (button, reply) in [(true, Reply::WindowPair), (false, Reply::ButtonInvoked)] {
        assert!(dispatch_once(&path, "native-7", button, || Ok(reply)).is_err());
        assert!(path.try_exists()?);
        fs::remove_file(&path)?;
    }
    assert!(!path.try_exists()?);
    Ok(())
}

#[cfg(windows)]
#[test]
fn no_window_release_provider_means_no_control_capability() -> Result<()> {
    let mut controls = Controls::new();
    assert!(controls.probe().is_empty());
    controls.shutdown()?;
    controls.shutdown()?;
    assert!(controls.probe().is_empty());
    Ok(())
}

#[cfg(not(windows))]
#[test]
fn never_falls_back_to_legacy_on_other_platforms() {
    for name in [
        "game_input",
        "event_watch",
        "event_execute",
        "game_align",
        "game_navigate",
    ] {
        assert!(
            super::execute(name, &args())
                .unwrap_err()
                .to_string()
                .contains("unsupported")
        );
    }
}
