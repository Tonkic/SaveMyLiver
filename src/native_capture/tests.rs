use super::*;
use std::{cell::Cell, time::Duration};

fn pin() -> SessionKey {
    SessionKey {
        backend: BackendKind::Native,
        session_id: Id::Number(7),
        session_generation: Id::Token("a".repeat(32)),
    }
}

#[test]
fn only_local_frame_consent_and_exact_child_generation() {
    let key = pin();
    assert_eq!(child(&key, 2, true).unwrap(), 7);
    assert!(child(&key, 2, false).is_err());
    for id in [0, 7, u32::MAX] {
        assert!(child(&key, id, true).is_err());
    }
    for id in [0, u64::from(u32::MAX), u64::MAX] {
        assert!(
            child(
                &SessionKey {
                    session_id: Id::Number(id),
                    ..pin()
                },
                2,
                true
            )
            .is_err()
        );
    }
    assert!(
        child(
            &SessionKey {
                backend: BackendKind::Multi,
                ..pin()
            },
            2,
            true
        )
        .is_err()
    );
    assert!(
        child(
            &SessionKey {
                session_generation: Id::Number(1),
                ..pin()
            },
            2,
            true
        )
        .is_err()
    );
    let other = SessionKey {
        session_generation: Id::Token("b".repeat(32)),
        ..pin()
    };
    let live = Cell::new(true);
    let check = || {
        ensure!(live.get(), "revoked");
        Ok(())
    };
    let mut scope = Scope {
        session: &key,
        deadline: Instant::now() + Duration::from_secs(5),
        recheck: &check,
    };
    scope.check(&key).unwrap();
    assert!(scope.check(&other).is_err());
    live.set(false);
    assert!(scope.check(&key).is_err());
    live.set(true);
    scope.deadline = Instant::now();
    assert!(scope.check(&key).is_err());
}

#[test]
fn station_and_filename_are_exact_not_substrings_or_paths() {
    assert!(station("0123456789abcdef#12"));
    for name in [
        "Console",
        "RDP-Tcp#1",
        "0123456789abcdef#",
        "0123456789abcdef#1x",
    ] {
        assert!(!station(name));
    }
    assert!(valid_name("测试.EXE"));
    for name in [
        "",
        ".exe",
        "*.exe",
        "a\0.exe",
        "C:\\test.exe",
        "a/b.exe",
        "test.exe ",
        "test",
    ] {
        assert!(!valid_name(name));
    }
    assert!(unique(Vec::<u32>::new()).is_err());
    assert!(unique(vec![1, 2]).is_err());
    assert_eq!(unique(vec![4]).unwrap(), 4);
}

#[test]
fn crop_is_physical_relative_and_never_clamped() {
    let outer = [-500, -100, 500, 500];
    let client = [-490, -70, 490, 490];
    let layout = Layout::new(outer, client, [980, 560]).unwrap();
    assert_eq!(layout.origin, [10, 30]);
    assert_eq!(layout.outer, [1000, 600]);
    assert!(Layout::new(outer, client, [979, 560]).is_err());
    for bad in [
        [-501, 0, 0, 1],
        [0, 0, 501, 1],
        [0, 0, 0, 0],
        [0, 0, 1, 501],
    ] {
        assert!(Layout::new(outer, bad, [1, 1]).is_err());
    }
    for bad in [
        [i32::MIN, 0, i32::MAX, 1],
        [0, 0, 8193, 1],
        [0, 0, 8192, 8192],
    ] {
        assert!(Layout::new(bad, [0, 0, 1, 1], [1, 1]).is_err());
    }
}

#[test]
fn raw_target_does_not_prove_window_lifetime() {
    let w = Window {
        pid: 3,
        hwnd: 4,
        size: [10, 8],
        created: 5,
        thread: 6,
        class: 7,
    };
    w.matches(3, 4, [10, 8]).unwrap();
    assert!(w.matches(3, 5, w.size).is_err());
    assert!(w.matches(4, 4, w.size).is_err());
    assert!(w.matches(3, 4, [8, 10]).is_err());
    assert_ne!(w, Window { created: 8, ..w });
    assert_ne!(w, Window { thread: 8, ..w });
    assert_ne!(w, Window { class: 8, ..w });
}

#[test]
fn only_new_source_times_even_for_equal_pixels() {
    assert_eq!(sequence(100, 99, 98, 110).unwrap(), 100);
    assert_eq!(sequence(101, 100, 100, 110).unwrap(), 101);
    for (stamp, begin, last, now) in [
        (-1, 1, 0, 2),
        (0, 0, 0, 2),
        (99, 99, 98, 110),
        (100, 99, 100, 110),
        (111, 99, 98, 110),
    ] {
        assert!(sequence(stamp, begin, last, now).is_err());
    }
}

#[test]
fn release_is_required_even_on_error_and_unwind() {
    let count = Cell::new(0);
    let close = |_: &()| {
        count.set(count.get() + 1);
        Ok(())
    };
    let failed: Result<()> = with_close((), close, |_| anyhow::bail!("read failed"));
    assert!(!failed.unwrap_err().is::<ReleaseUnconfirmed>());
    assert_eq!(count.get(), 1);
    let result = with_close((), |_| anyhow::bail!("unknown release"), |_| Ok(42));
    assert!(result.unwrap_err().is::<ReleaseUnconfirmed>());
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _: Result<()> = with_close((), close, |_| panic!("unwind"));
    }));
    assert_eq!(count.get(), 2);
}

#[test]
fn rgb_png_round_trip_and_wire_budget() {
    let mut rgb = [0; 6];
    convert_row(&[3, 2, 1, 255, 6, 5, 4, 255], &mut rgb);
    assert_eq!(rgb, [1, 2, 3, 4, 5, 6]);
    let pixels = image::RgbImage::from_raw(2, 1, rgb.to_vec()).unwrap();
    let encoded = encode(&pixels, Instant::now() + Duration::from_secs(5)).unwrap();
    let bytes = STANDARD.decode(encoded).unwrap();
    let decoded = image::load_from_memory(&bytes).unwrap();
    assert_eq!(decoded.to_rgb8(), pixels);
    assert!(encode(&pixels, Instant::now()).is_err());
    let deadline = Instant::now() + Duration::from_secs(5);
    assert!(encode_limited(&pixels, deadline, bytes.len()).is_ok());
    assert!(encode_limited(&pixels, deadline, bytes.len() - 1).is_err());
    assert_eq!(MAX_PNG / 3 * 4 + 4096, 16 * 1024 * 1024);
}
