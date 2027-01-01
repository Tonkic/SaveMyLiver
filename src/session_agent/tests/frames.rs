use super::*;
use Operation::WindowList;

fn target(hwnd: u64) -> Target {
    Target {
        pid: 7,
        hwnd,
        size: [800, 600],
    }
}

fn row(hwnd: u64) -> TargetInfo {
    TargetInfo {
        process_exe: "示例 App.EXE".into(),
        target: target(hwnd),
        foreground: false,
    }
}

fn control() -> Request {
    Request::ControlFrame { target: target(8) }
}

fn issued(token: String) -> Reply {
    Reply::ControlFrame {
        target: target(8),
        sequence: 41,
        png_base64: "YWJj".into(),
        control_token: token,
    }
}

#[test]
fn button_invocation_needs_both_grants_and_its_own_receipt() {
    let mut agent = start();
    let mut stub = Stub::new();
    stub.ops = vec![
        WindowInput,
        D3d11,
        Operation::InvokeButton,
        Operation::WindowMessages,
    ];
    let invoke_button = || Request::Input {
        target: target(8),
        control_token: fresh_id(),
        action: Action::InvokeButton {
            x: 2,
            y: 3,
            name: "刷新".into(),
        },
    };
    agent.consent.frames = true;
    assert_eq!(
        invoke(&mut agent, &mut stub, invoke_button()).unwrap_err(),
        Failure::Denied
    );
    assert_eq!(stub.calls, 0);
    agent.consent.input = true;
    let click = Request::Input {
        target: target(8),
        control_token: fresh_id(),
        action: Action::Click { x: 2, y: 3 },
    };
    assert_eq!(
        invoke(&mut agent, &mut stub, click.clone()).unwrap_err(),
        Failure::Denied
    );
    agent.consent.messages = true;
    agent.consent.input = false;
    assert_eq!(
        invoke(&mut agent, &mut stub, invoke_button()).unwrap_err(),
        Failure::Denied
    );
    stub.response = Some(Reply::WindowPair);
    assert!(invoke(&mut agent, &mut stub, click).is_ok());
    stub.calls = 0;
    agent.consent.input = true;
    stub.response = Some(Reply::ButtonInvoked);
    assert!(matches!(
        invoke(&mut agent, &mut stub, invoke_button()),
        Ok(Reply::ButtonInvoked)
    ));
    stub.response = Some(Reply::Input {
        release: Release::Verified,
    });
    assert_eq!(
        invoke(&mut agent, &mut stub, invoke_button()).unwrap_err(),
        Failure::Unknown
    );
    assert_eq!(
        invoke(&mut agent, &mut stub, invoke_button()).unwrap_err(),
        Failure::Locked
    );
    assert_eq!(stub.calls, 2);
}

#[test]
fn inventory_is_frame_authorized_and_independently_probed() {
    let mut agent = start();
    let mut stub = Stub::new();
    stub.ops = vec![WindowList];
    assert_eq!(Request::TargetList.operation(), WindowList);
    assert!(!Request::TargetList.mutates());
    assert_eq!(
        invoke(&mut agent, &mut stub, Request::TargetList).unwrap_err(),
        Failure::Denied
    );
    assert!(
        matches!(invoke(&mut agent, &mut stub, Request::Discover), Ok(Reply::Capabilities(ops)) if ops.is_empty())
    );
    agent.consent.frames = true;
    stub.ops.clear();
    assert_eq!(
        invoke(&mut agent, &mut stub, Request::TargetList).unwrap_err(),
        Failure::Unsupported
    );
    stub.ops.push(WindowList);
    assert!(
        matches!(invoke(&mut agent, &mut stub, Request::Discover), Ok(Reply::Capabilities(ops)) if ops == [WindowList])
    );
    stub.response = Some(Reply::Targets(vec![row(8)]));
    assert!(
        matches!(invoke(&mut agent, &mut stub, Request::TargetList), Ok(Reply::Targets(rows)) if rows.len() == 1)
    );
    assert_eq!(stub.calls, 1);
}

#[test]
fn inventory_rejects_duplicates_invalid_names_sizes_and_hidden_fields() {
    let accepts = |rows| Request::TargetList.accepts(&Reply::Targets(rows));
    assert!(accepts(Vec::new()));
    assert!(accepts((1..=128).map(row).collect()));
    assert!(!accepts((1..=129).map(row).collect()));
    let mut duplicate = row(1);
    duplicate.target.pid += 1;
    assert!(!accepts(vec![row(1), duplicate]));
    for name in [
        "",
        ".exe",
        "a",
        "a.exe:stream.exe",
        "a/b.exe",
        r"a\b.exe",
        "a\n.exe",
        "*.exe",
        "a\".exe",
    ] {
        let mut bad = row(1);
        bad.process_exe = name.into();
        assert!(!accepts(vec![bad]));
    }
    for (pid, hwnd, size) in [
        (0, 4, [1, 1]),
        (1, 0, [1, 1]),
        (1, 4, [0, 1]),
        (1, 4, [1, 65536]),
    ] {
        let mut bad = row(hwnd);
        bad.target.pid = pid;
        bad.target.size = size;
        assert!(!accepts(vec![bad]));
    }
    let mut wire = serde_json::to_value(Reply::Targets(vec![row(8)])).unwrap();
    wire["targets"][0]["title"] = "hidden".into();
    assert!(serde_json::from_value::<Reply>(wire).is_err());
    assert!(serde_json::from_str::<Request>(r#"{"target_list":{"path":"x"}}"#).is_err());
}

#[test]
fn control_needs_live_input_and_d3d11_and_cannot_be_replayed_after_unknown() {
    let mut agent = start();
    let mut stub = Stub::new();
    assert_eq!(control().operation(), WindowInput);
    assert!(control().mutates());
    agent.consent.frames = true;
    stub.ops = vec![WindowInput, D3d11];
    assert_eq!(
        invoke(&mut agent, &mut stub, control()).unwrap_err(),
        Failure::Denied
    );
    agent.consent.input = true;
    for ops in [vec![D3d11], vec![WindowInput]] {
        stub.ops = ops;
        assert_eq!(
            invoke(&mut agent, &mut stub, control()).unwrap_err(),
            Failure::Unsupported
        );
    }
    assert_eq!(stub.calls, 0);
    stub.ops = vec![D3d11, WindowInput];
    stub.response = Some(issued(fresh_id()));
    assert!(matches!(
        invoke(&mut agent, &mut stub, control()),
        Ok(Reply::ControlFrame { .. })
    ));
    stub.response = Some(issued("41".into()));
    assert_eq!(
        invoke(&mut agent, &mut stub, control()).unwrap_err(),
        Failure::Unknown
    );
    assert_eq!(
        invoke(&mut agent, &mut stub, control()).unwrap_err(),
        Failure::Locked
    );
    assert_eq!(stub.calls, 2);
    stub.shutdown(&agent.session).unwrap();
}

#[test]
fn ordinary_reads_never_issue_control_and_input_rejects_source_sequences() {
    let read = Request::Frame { target: target(8) };
    let frame = Reply::Frame {
        target: target(8),
        sequence: 41,
        png_base64: "YWJj".into(),
    };
    assert!(read.accepts(&frame));
    assert!(!control().accepts(&frame));
    assert!(!read.accepts(&issued(fresh_id())));
    let mut wire = serde_json::to_value(frame).unwrap();
    wire["frame"]["control_token"] = fresh_id().into();
    assert!(serde_json::from_value::<Reply>(wire).is_err());
    let mut extra = serde_json::to_value(control()).unwrap();
    extra["control_frame"]["sequence"] = 41.into();
    assert!(serde_json::from_value::<Request>(extra).is_err());
    for token in [
        "41".into(),
        format!("{:032x}", u64::MAX),
        format!("{:032}", u64::MAX),
        "0".repeat(32),
        "z".repeat(32),
        "f".repeat(33),
        "a".repeat(31),
    ] {
        assert!(!control().accepts(&issued(token.clone())));
        let input = Request::Input {
            target: target(8),
            control_token: token,
            action: Action::Click { x: 0, y: 0 },
        };
        assert_eq!(input.validate(), Err(Failure::Invalid));
    }
    for (hwnd, seq, image) in [(9, 41, "YWJj"), (8, 0, "YWJj"), (8, 41, "")] {
        assert!(!control().accepts(&Reply::ControlFrame {
            target: target(hwnd),
            sequence: seq,
            png_base64: image.into(),
            control_token: fresh_id()
        }));
    }
    assert_eq!(
        Request::ControlFrame { target: target(0) }.validate(),
        Err(Failure::Invalid)
    );
}

#[test]
fn oversized_issued_permit_is_unknown_not_an_unavailable_read() {
    let mut agent = start();
    let mut receipt = Receipt {
        ticket: agent.issue(),
        result: Ok(issued(fresh_id())),
        ack: fresh_id(),
    };
    let limit = serde_json::to_vec(&receipt).unwrap().len() - 1;
    let payload = agent.encode_receipt(&mut receipt, true, limit).unwrap();
    assert!(agent.locked);
    assert!(payload.len() <= limit);
    let decoded: Receipt = serde_json::from_slice(&payload).unwrap();
    assert_eq!(decoded.result.unwrap_err(), Failure::Unknown);
}

#[test]
fn misrouted_control_reply_cannot_leak_a_permit_through_a_read() {
    let mut agent = start();
    agent.consent.frames = true;
    let mut stub = Stub::new();
    stub.ops = vec![D3d11];
    stub.response = Some(issued(fresh_id()));
    let read = Request::Frame { target: target(8) };
    assert_eq!(
        invoke(&mut agent, &mut stub, read).unwrap_err(),
        Failure::Unknown
    );
    assert!(agent.locked);
}
