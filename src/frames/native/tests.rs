//! Synthetic pixels and in-memory receipts only; no Windows/agent connection.
use super::*;
use crate::{
    backend::{BackendKind, Id, SessionKey},
    session_agent::{Failure, Reply, Request, Target, TargetInfo},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use image::{ImageEncoder, Rgb, RgbImage, codecs::png::PngEncoder};
use serde_json::json;

fn pin() -> SessionKey {
    SessionKey {
        backend: BackendKind::Native,
        session_id: Id::Number(2),
        session_generation: Id::Token("a".repeat(32)),
    }
}

fn row() -> TargetInfo {
    TargetInfo {
        process_exe: "Example.exe".into(),
        target: Target {
            pid: 7,
            hwnd: 9,
            size: [16, 12],
        },
        foreground: false,
    }
}

fn png() -> String {
    let mut bytes = Vec::new();
    PngEncoder::new(&mut bytes)
        .write_image(&[70; 16 * 12 * 3], 16, 12, image::ExtendedColorType::Rgb8)
        .unwrap();
    STANDARD.encode(bytes)
}

fn reply(sequence: u64) -> Reply {
    Reply::Frame {
        target: row().target,
        sequence,
        png_base64: png(),
    }
}

#[test]
fn native_only_and_exact_unique_executable() {
    let args = json!({"session":pin(), "process_exe":"example.EXE"});
    assert_eq!(client::address(&args).unwrap().0, pin());
    for (key, value) in [
        ("session", Value::Null),
        ("process_exe", json!("*.exe")),
        ("process_exe", json!("C:\\Example.exe")),
        ("hwnd", json!(9)),
        ("channel", json!("other")),
        ("transport", json!("png")),
    ] {
        let mut bad = args.clone();
        bad[key] = value;
        assert!(client::address(&bad).is_err());
    }
    let mut bad = args.clone();
    bad["session"]["backend"] = json!("yomori");
    assert!(client::address(&bad).is_err());
    bad = args;
    bad["session"]["session_generation"] = json!(2);
    assert!(client::address(&bad).is_err());
    assert_eq!(
        client::select(&[row()], "example.EXE").unwrap(),
        row().target
    );
    assert!(client::select(&[row()], "ample.exe").is_err());
    let mut other = row();
    other.target.hwnd += 1;
    assert!(client::select(&[row(), other], "Example.exe").is_err());
}

#[test]
fn reply_requires_original_target_new_time_and_bounded_rgb_png() {
    let target = row().target;
    let decoded = client::decode(&target, reply(12), 10, 14).unwrap();
    assert_eq!(decoded.0, 12);
    assert_eq!(decoded.1.dimensions(), (16, 12));
    for seq in [0, 9, 10, 15] {
        assert!(client::decode(&target, reply(seq), 10, 14).is_err());
    }
    assert!(client::decode(&target, reply(12), 10, 50_000_012).is_err());
    let mut changed = target.clone();
    changed.hwnd += 1;
    assert!(client::decode(&changed, reply(12), 10, 14).is_err());
    let control = Reply::ControlFrame {
        target: target.clone(),
        sequence: 12,
        png_base64: png(),
        control_token: "a".repeat(32),
    };
    assert!(client::decode(&target, control, 10, 14).is_err());
    for size in [[12, 16], [0, 12], [8193, 1], [4096, 4096], [u32::MAX; 2]] {
        assert!(client::pixels(size, &png()).is_err());
    }
    assert!(client::pixels(target.size, "!").is_err());
    assert!(client::pixels(target.size, &STANDARD.encode([0; 256])).is_err());
}

#[test]
fn no_replacement_after_capture_or_retry_after_failure() {
    let original = row();
    let mut other = row();
    other.target.pid += 1;
    let mut ticks = [10, 14, 15].into_iter();
    let mut calls = 0;
    let result = client::read_checked(
        &pin(),
        "example.exe",
        &original.target,
        |key, req| {
            assert_eq!(key, &pin());
            calls += 1;
            match req {
                Request::Frame { target } if target == original.target => Ok(reply(12)),
                Request::TargetList => Ok(Reply::Targets(vec![other.clone()])),
                _ => panic!("unexpected request"),
            }
        },
        || Ok(ticks.next().unwrap()),
    );
    assert!(result.is_err());
    assert_eq!(calls, 2);
    let mut sent = 0;
    let result = client::read_checked(
        &pin(),
        "example.exe",
        &original.target,
        |_, _| {
            sent += 1;
            Err(Failure::Unknown)
        },
        || Ok(10),
    );
    assert_eq!(
        result.err().unwrap().downcast::<Failure>().unwrap(),
        Failure::Unknown
    );
    assert_eq!(sent, 1);
}

#[test]
fn release_uncertainty_is_never_a_retryable_read() {
    let error = anyhow::anyhow!("close").context(crate::native_capture::ReleaseUnconfirmed);
    assert_eq!(capture_failure(error), Failure::Unknown);
    assert_eq!(
        capture_failure(anyhow::anyhow!("lost")),
        Failure::Unavailable
    );
}

fn sample(seq: u64) -> super::super::Frame {
    super::super::Frame {
        meta: json!({"sourceSeq":seq,"session":pin(),"target":row().target,
            "capturedAtMs":123,"forInput":false,"transport":"d3d11"}),
        pixels: RgbImage::from_pixel(16, 12, Rgb([70; 3])),
    }
}

#[test]
fn view_returns_only_cropped_native_image_and_no_permit() {
    let out = tools::run(
        "game_view",
        &json!({"region":[3,2,8,9]}),
        || Ok(sample(1)),
        || Ok(false),
    )
    .unwrap();
    assert_eq!(out["image"]["type"], "image");
    assert_eq!(out["image"]["mimeType"], "image/png");
    assert_eq!(out["image_size"], json!([8, 9]));
    assert_eq!(out["transport"], "d3d11");
    assert_eq!(out["input_authorized"], false);
    assert!(out.get("control_token").is_none() && out.get("target").is_none());
    assert!(client::pixels([8, 9], out["image"]["data"].as_str().unwrap()).is_ok());
    for args in [
        json!({"region":[u32::MAX,0,8,8]}),
        json!({"regions":[[0,0,8,8]]}),
        json!({"format":"bmp"}),
    ] {
        assert!(tools::run("game_view", &args, || Ok(sample(1)), || Ok(false)).is_err());
    }
}

#[test]
fn observe_requires_two_distinct_frames_of_one_window() {
    let args = json!({"region":[2,2,8,8]});
    let mut seq = 0;
    let out = tools::run(
        "game_observe",
        &args,
        || {
            seq += 1;
            Ok(sample(seq))
        },
        || Ok(false),
    )
    .unwrap();
    assert_eq!(seq, 2);
    assert_eq!(
        out["sha256"],
        crate::anchors::fingerprint(&sample(1).pixels, [2, 2, 8, 8]).unwrap()
    );
    assert_eq!(out["input_authorized"], false);
    for change in ["sequence", "pid", "generation", "pixels", "input"] {
        let mut second = sample(2);
        match change {
            "sequence" => second.meta["sourceSeq"] = json!(1),
            "pid" => second.meta["target"]["pid"] = json!(42),
            "generation" => second.meta["session"]["session_generation"] = json!("b".repeat(32)),
            "input" => second.meta["forInput"] = json!(true),
            _ => second.pixels.put_pixel(2, 2, Rgb([0; 3])),
        }
        let mut frames = [sample(1), second].into_iter();
        assert!(
            tools::run(
                "game_observe",
                &args,
                || Ok(frames.next().unwrap()),
                || Ok(false)
            )
            .is_err()
        );
    }
}

#[test]
fn wait_never_reads_on_stop_and_reuses_matching_image() {
    let args = json!({"until":"not_black", "poll_ms":50,"include_image":true});
    let out = tools::run(
        "game_wait",
        &args,
        || panic!("read after STOP"),
        || Ok(true),
    )
    .unwrap();
    assert_eq!(out["reason"], "stopped");
    let mut seq = 0;
    let out = tools::run(
        "game_wait",
        &args,
        || {
            seq += 1;
            Ok(sample(seq))
        },
        || Ok(false),
    )
    .unwrap();
    assert_eq!(seq, 2);
    assert_eq!(out["matched"], true);
    assert_eq!(out["image"]["type"], "image");
    assert_eq!(out["input_authorized"], false);
}

#[cfg(not(windows))]
#[test]
fn no_native_capture_elsewhere() {
    assert!(
        execute("game_view", &json!({}))
            .unwrap_err()
            .to_string()
            .contains("unsupported")
    );
}

#[test]
fn confirmed_read_retains_internal_binding_but_never_a_permit() {
    let target = row().target;
    let mut ticks = [10, 14, 15].into_iter();
    let frame = client::read_checked(
        &pin(),
        "example.exe",
        &target,
        |key, req| {
            assert_eq!(key, &pin());
            match req {
                Request::Frame { target: found } if found == target => Ok(reply(12)),
                Request::TargetList => Ok(Reply::Targets(vec![row()])),
                _ => panic!("unexpected request"),
            }
        },
        || Ok(ticks.next().unwrap()),
    )
    .unwrap();
    assert_eq!(frame.meta["target"], json!(target));
    assert_eq!(frame.meta["session"], json!(pin()));
    assert_eq!(frame.meta["sourceSeq"], 12);
    assert_eq!(frame.meta["forInput"], false);
    assert!(frame.meta.get("control_token").is_none());
}

#[test]
fn mapped_blob_uses_window_coordinates_and_drift_restarts_wait() {
    let blob = json!({"rgb_min":[70,70,70],"rgb_max":[70,70,70],"min_area":4,"max_drift_px":1.0});
    let args = json!({"region":[6,4,16,16],"base_size":[32,24],"color_blob":blob});
    let mut frames = [sample(1), sample(2)].into_iter();
    let out = tools::run(
        "game_observe",
        &args,
        || Ok(frames.next().unwrap()),
        || Ok(false),
    )
    .unwrap();
    assert_eq!(out["color_blob"]["region"], json!([3, 2, 8, 8]));
    let mut seq = 0;
    let out = tools::run(
        "game_wait",
        &json!({"until":"color_blob","poll_ms":50,"color_blob":blob}),
        || {
            seq += 1;
            assert!(seq <= 3);
            let mut frame = sample(seq);
            let start = if seq == 1 { 0 } else { 8 };
            for (x, _, p) in frame.pixels.enumerate_pixels_mut() {
                if !(start..start + 4).contains(&x) {
                    *p = Rgb([0; 3]);
                }
            }
            Ok(frame)
        },
        || Ok(false),
    )
    .unwrap();
    assert_eq!(out["frames"], 3);
    assert_eq!(out["matched"], true);
}

#[test]
fn unsupported_options_and_single_frame_wait_fail_before_read() {
    for (name, args) in [
        ("game_view", json!({"regions":[[0,0,8,8]]})),
        (
            "game_observe",
            json!({"region":[0,0,8,8],"auto_connect":true}),
        ),
        ("game_wait", json!({"until":"stable","confirm_frames":1})),
        ("game_wait", json!({"until":"anchor","pack":"example"})),
        ("game_input", json!({})),
    ] {
        assert!(
            tools::run(
                name,
                &args,
                || panic!("read before validation"),
                || Ok(false)
            )
            .is_err()
        );
    }
}
