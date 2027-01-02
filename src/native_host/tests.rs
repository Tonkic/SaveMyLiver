use super::*;
use crate::backend::{BackendKind, Id};

fn pin() -> SessionKey {
    SessionKey {
        backend: BackendKind::Native,
        session_id: Id::Number(9),
        session_generation: Id::Token("a".repeat(32)),
    }
}

#[test]
fn local_release_requires_the_same_run_and_generation() {
    let key = pin();
    let mut changed = key.clone();
    changed.session_generation = Id::Token("b".repeat(32));
    let (tx, rx) = std::sync::mpsc::channel();
    let mut review = Review::new(&key, "run1", rx);
    assert!(!review.ready(&key, "run1").unwrap());
    tx.send(true).unwrap();
    assert!(review.ready(&changed, "run1").is_err());
    assert!(review.ready(&key, "run2").is_err());
    assert!(review.ready(&key, "run1").unwrap());
    assert!(!review.ready(&key, "run1").unwrap());
}

#[test]
fn decline_and_lost_confirmation_never_release() {
    for response in [None, Some(false)] {
        let (tx, rx) = std::sync::mpsc::channel();
        let key = pin();
        let mut review = Review::new(&key, "run1", rx);
        if let Some(answer) = response {
            tx.send(answer).unwrap();
        }
        drop(tx);
        assert!(review.ready(&key, "run1").is_err());
    }
}

#[test]
fn owners_block_each_other_but_not_read_only_inspection_or_cleanup() {
    for request in [
        Request::TaskList,
        Request::Track { run_id: "a".into() },
        Request::Stop { run_id: "a".into() },
        Request::QueueStatus {
            batch_id: "b".repeat(32),
        },
        Request::QueueStop {
            batch_id: "b".repeat(32),
        },
    ] {
        assert!(check_owner(&request, true, true).is_ok());
    }
    let run = Request::Run {
        task_id: "demo".into(),
        digest: "a".repeat(64),
    };
    let target = crate::session_agent::Target {
        pid: 2,
        hwnd: 3,
        size: [10, 10],
    };
    let control = Request::ControlFrame {
        target: target.clone(),
    };
    let queue = Request::Queue {
        tasks: vec![crate::session_agent::Task {
            task_id: "demo".into(),
            digest: "a".repeat(64),
        }],
    };
    assert_eq!(check_owner(&queue, false, true), Err(Failure::Busy));
    assert_eq!(check_owner(&queue, true, false), Err(Failure::Busy));
    assert!(check_owner(&queue, false, false).is_ok());
    assert_eq!(check_owner(&run, false, true), Err(Failure::Busy));
    assert_eq!(check_owner(&run, true, false), Err(Failure::Busy));
    assert_eq!(check_owner(&control, true, false), Err(Failure::Busy));
    assert!(check_owner(&Request::Frame { target }, true, false).is_ok());
    assert!(check_owner(&run, false, false).is_ok());
}
