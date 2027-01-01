use super::*;
use crate::native_session::{inventory, policy::Child};
use std::time::Duration;

fn identity() -> Identity {
    Identity {
        child: 7,
        console: 1,
        station: "0123456789abcdef#1".into(),
        logon: 100,
        connected: 90,
        disconnected: 0,
    }
}

#[test]
fn stop_marker_is_checked_without_reading_or_clearing_it() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let marker = temp.path().join("STOP");
    assert!(!stopped(temp.path())?);
    std::fs::write(&marker, [])?;
    assert!(stopped(temp.path())?);
    assert!(marker.try_exists()?);
    Ok(())
}

#[test]
fn fresh_choices_only_and_input_requires_frames() -> Result<()> {
    let mut prompts = Vec::new();
    let grant = choose(|right| {
        prompts.push(right);
        Ok(true)
    })?
    .unwrap();
    assert!(grant.scripts && grant.frames && grant.input);
    assert_eq!(
        prompts,
        [Right::Scripts, Right::Frames, Right::Input, Right::Messages]
    );
    let buttons = choose(|r| Ok(matches!(r, Right::Frames | Right::Input)))?.unwrap();
    assert!(buttons.input && !buttons.messages);
    let keys = choose(|r| Ok(matches!(r, Right::Frames | Right::Messages)))?.unwrap();
    assert!(!keys.input && keys.messages);
    for scripts in [true, false] {
        let next = choose(|right| match right {
            Right::Scripts => Ok(scripts),
            Right::Frames => Ok(false),
            Right::Input | Right::Messages => panic!("cannot offer input without frames"),
        })?;
        assert_eq!(next.is_some(), scripts);
        if let Some(grant) = next {
            assert!(grant.scripts && !grant.frames && !grant.input);
        }
    }
    let frames = choose(|right| Ok(right == Right::Frames))?.unwrap();
    assert!(frames.frames && !frames.input && !frames.scripts);
    assert!(
        choose(|right| {
            ensure!(right != Right::Frames, "cancelled");
            Ok(true)
        })
        .is_err()
    );
    Ok(())
}

#[test]
fn inventory_consent_never_returns_handles_or_automation() -> Result<()> {
    let mut row =
        serde_json::json!({"pid":9,"size":[50,60],"process_exe":"demo.exe","foreground":true});
    let inspect = |row| {
        inventory::inspect(
            None,
            || Ok(Child::Active(7)),
            |_| {
                Ok(serde_json::to_vec(
                    &serde_json::json!({"session_id":7,"windows":[row]}),
                )?)
            },
        )
    };
    let report = inspect(row.clone())?;
    assert_eq!(report["input_authorized"], false);
    for op in ["scripts", "d3d11", "window_input", "move_relative"] {
        assert_eq!(report["capabilities"][op], false);
    }
    assert!(report["windows"][0].get("hwnd").is_none());
    row["hwnd"] = 23.into();
    assert!(inspect(row).is_err());
    Ok(())
}

#[test]
fn invalid_console_station_or_missing_times_rejected() {
    for (child, console) in [(1, 1), (0, 1), (7, 0), (7, u32::MAX), (u32::MAX, 1)] {
        assert!(
            Identity {
                child,
                console,
                ..identity()
            }
            .validate()
            .is_err()
        );
    }
    for bad in [
        Identity {
            station: "RDP-Tcp#7".into(),
            ..identity()
        },
        Identity {
            logon: 0,
            ..identity()
        },
        Identity {
            connected: 0,
            ..identity()
        },
        Identity {
            disconnected: 91,
            ..identity()
        },
    ] {
        assert!(bad.validate().is_err());
    }
}

#[test]
fn no_reconnect_replacement_expiry_or_stop() -> Result<()> {
    let original = identity();
    original.validate()?;
    let start = Instant::now();
    let expires = start + LIFETIME;
    original.recheck(&identity(), start, expires, false)?;
    for changed in [
        Identity {
            child: 8,
            ..identity()
        },
        Identity {
            console: 2,
            ..identity()
        },
        Identity {
            station: "0123456789abcdef#2".into(),
            ..identity()
        },
        Identity {
            logon: 101,
            ..identity()
        },
        Identity {
            connected: 110,
            disconnected: 105,
            ..identity()
        },
    ] {
        assert!(original.recheck(&changed, start, expires, false).is_err());
    }
    for (now, stopped) in [
        (expires, false),
        (expires + Duration::from_secs(1), false),
        (start, true),
    ] {
        assert!(
            original
                .recheck(&identity(), now, expires, stopped)
                .is_err()
        );
    }
    Ok(())
}

#[test]
fn exact_live_window_only_and_input_needs_unique_foreground() {
    let target = Target {
        pid: 12,
        hwnd: 64,
        size: [800, 600],
    };
    let row = |foreground| TargetInfo {
        target: target.clone(),
        process_exe: "demo.exe".into(),
        foreground,
    };
    assert!(matches_target(&[row(false)], &target, false));
    assert!(!matches_target(&[row(false)], &target, true));
    assert!(matches_target(&[row(true)], &target, true));
    assert!(!matches_target(&[row(true), row(false)], &target, false));
    let mut second = row(false);
    second.process_exe = "DEMO.EXE".into();
    second.target.hwnd += 1;
    assert!(!matches_target(&[row(true), second], &target, true));
    for other in [
        Target {
            pid: 13,
            ..target.clone()
        },
        Target {
            hwnd: 65,
            ..target.clone()
        },
        Target {
            size: [801, 600],
            ..target.clone()
        },
    ] {
        assert!(!matches_target(&[row(true)], &other, false));
    }
}

#[test]
fn control_frame_and_input_require_the_same_current_unique_foreground() {
    use crate::session_agent::Action;
    let row = TargetInfo {
        process_exe: "demo.exe".into(),
        foreground: true,
        target: Target {
            pid: 12,
            hwnd: 64,
            size: [800, 600],
        },
    };
    let mut background = row.clone();
    background.foreground = false;
    let mut duplicate = background.clone();
    duplicate.target.hwnd += 1;
    duplicate.process_exe = "Demo.EXE".into();
    let frame = Request::Frame {
        target: row.target.clone(),
    };
    assert!(target_for(std::slice::from_ref(&background), &frame).is_ok());
    for request in [
        Request::ControlFrame {
            target: row.target.clone(),
        },
        Request::Input {
            target: row.target.clone(),
            control_token: "a".repeat(32),
            action: Action::Click { x: 1, y: 1 },
        },
    ] {
        assert_eq!(
            target_for(std::slice::from_ref(&row), &request).unwrap(),
            "demo.exe"
        );
        assert!(target_for(std::slice::from_ref(&background), &request).is_err());
        assert!(target_for(&[row.clone(), duplicate.clone()], &request).is_err());
        for target in [
            Target {
                pid: 13,
                ..row.target.clone()
            },
            Target {
                hwnd: 65,
                ..row.target.clone()
            },
            Target {
                size: [801, 600],
                ..row.target.clone()
            },
        ] {
            assert!(
                target_for(
                    &[TargetInfo {
                        target,
                        ..row.clone()
                    }],
                    &request
                )
                .is_err()
            );
        }
    }
    assert!(target_for(&[row], &Request::TargetList).is_err());
}

#[test]
fn window_list_requires_consent_and_a_successful_probe() {
    use crate::backend::Operation::{Status, WindowList};
    for (frames, available) in [(false, false), (false, true), (true, false), (true, true)] {
        let mut ops = vec![Status, WindowList, WindowList];
        probe_list(&mut ops, frames, || {
            assert!(frames);
            available
        });
        assert_eq!(
            ops,
            if frames && available {
                vec![Status, WindowList]
            } else {
                vec![Status]
            }
        );
    }
}

fn pin() -> crate::backend::SessionKey {
    use crate::backend::{BackendKind, Id, SessionKey};
    SessionKey {
        backend: BackendKind::Native,
        session_id: Id::Number(7),
        session_generation: Id::Token("a".repeat(32)),
    }
}

#[test]
fn continuing_grant_is_bound_once_and_revocation_reaches_workers() -> Result<()> {
    use crate::backend::{Id, Operation::*, ScriptProvider::Builtin};
    let key = pin();
    let grant = AutomationGrant::new(
        7,
        Consent {
            scripts: true,
            ..Consent::default()
        },
        || Ok(()),
    );
    assert!(grant.check(&key, Run(Builtin)).is_err());
    let mut old = key.clone();
    old.session_id = Id::Number(8);
    assert!(grant.bind(&old).is_err());
    grant.bind(&key)?;
    grant.check(&key, Run(Builtin))?;
    old = key.clone();
    old.session_generation = Id::Token("b".repeat(32));
    assert!(grant.bind(&old).is_err());
    assert!(grant.check(&old, Run(Builtin)).is_err());
    for op in [WindowList, D3d11, WindowInput, MoveRelative] {
        assert!(grant.check(&key, op).is_err());
    }
    let worker = grant.clone();
    let guard = grant.revoke_on_drop();
    grant.check(&key, Track(Builtin))?;
    drop(guard);
    assert!(
        std::thread::spawn(move || worker.check(&key, Run(Builtin)))
            .join()
            .unwrap()
            .is_err()
    );
    assert!(grant.live().is_err());
    Ok(())
}

#[test]
fn temporary_wts_failure_retires_all_clones_and_frames_do_not_grant_control() -> Result<()> {
    use crate::backend::{Operation::*, ScriptProvider::Builtin};
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };
    let fail = Arc::new(AtomicBool::new(false));
    let flag = fail.clone();
    let grant = AutomationGrant::new(
        7,
        Consent {
            frames: true,
            ..Consent::default()
        },
        move || {
            ensure!(!flag.load(Ordering::Acquire), "changed");
            Ok(())
        },
    );
    grant.bind(&pin())?;
    grant.check(&pin(), WindowList)?;
    grant.check(&pin(), D3d11)?;
    assert!(grant.check(&pin(), WindowInput).is_err());
    assert!(grant.check(&pin(), Run(Builtin)).is_err());
    let worker = grant.clone();
    fail.store(true, Ordering::Release);
    assert!(worker.live().is_err());
    fail.store(false, Ordering::Release);
    assert!(grant.check(&pin(), D3d11).is_err());
    Ok(())
}

#[test]
fn uncertain_shutdown_fences_work_but_keeps_same_run_cleanup_until_revoked() -> Result<()> {
    use crate::backend::{Operation::*, ScriptProvider::Builtin};
    let grant = AutomationGrant::new(
        7,
        Consent {
            scripts: true,
            frames: true,
            input: true,
            messages: true,
        },
        || Ok(()),
    );
    grant.bind(&pin())?;
    let worker = grant.clone();
    worker.check(&pin(), Run(Builtin))?;
    worker.check(&pin(), WindowInput)?;
    grant.fence();
    grant.bind(&pin())?;
    for op in [
        Run(Builtin),
        WindowInput,
        WindowMessages,
        InvokeButton,
        MoveRelative,
    ] {
        assert!(worker.check(&pin(), op).is_err());
    }
    worker.check(&pin(), Track(Builtin))?;
    worker.check(&pin(), Stop(Builtin))?;
    grant.revoke();
    assert!(worker.check(&pin(), Track(Builtin)).is_err());
    assert!(worker.check(&pin(), Stop(Builtin)).is_err());
    Ok(())
}
