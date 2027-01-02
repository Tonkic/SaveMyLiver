use super::*;
use Operation::{D3d11, MoveRelative, Run, Stop, TaskList, Track, WindowInput};
use ScriptProvider::Builtin;
use std::{cell::Cell, time::Duration};

const SCRIPTS: Consent = Consent {
    scripts: true,
    frames: false,
    input: false,
    messages: false,
};

#[test]
fn only_a_non_elevated_child_may_serve_the_console() {
    for manager in [0, 1] {
        assert!(endpoint_roles(manager, 0));
        assert!(!endpoint_roles(manager, 1));
        assert!(!endpoint_roles(manager, 2));
    }
    assert!(!endpoint_roles(2, 0));
}

fn start() -> Agent {
    Agent::start(9, 1, SCRIPTS).unwrap()
}

fn run() -> Request {
    Request::Run {
        task_id: "reviewed".into(),
        digest: "a".repeat(64),
    }
}

struct Stub {
    ops: Vec<Operation>,
    calls: usize,
    response: Option<Reply>,
}

impl Stub {
    fn new() -> Self {
        Self {
            ops: vec![
                TaskList(Builtin),
                Run(Builtin),
                Track(Builtin),
                Stop(Builtin),
            ],
            calls: 0,
            response: None,
        }
    }
}

impl Handler for Stub {
    fn probe(&mut self, _: &SessionKey) -> Vec<Operation> {
        self.ops.clone()
    }
    fn handle(&mut self, call: &Call<'_>, _: Request) -> Result<Reply, Failure> {
        assert!(native_pin(call.session, 9));
        assert!(valid_id(call.request_id));
        self.calls += 1;
        self.response.take().ok_or(Failure::Unknown)
    }
    fn shutdown(&mut self, _: &SessionKey) -> Result<()> {
        Ok(())
    }
}

fn invoke(agent: &mut Agent, stub: &mut Stub, request: Request) -> Result<Reply, Failure> {
    let ticket = agent.issue();
    agent.dispatch(
        ticket.clone(),
        Message { ticket, request },
        Instant::now() + Duration::from_secs(1),
        &|| Ok(()),
        stub,
    )
}

#[test]
fn no_console_reserved_id_implicit_or_input_only_consent() {
    for (child, console) in [(1, 1), (0, 1), (7, 0), (u32::MAX, 1), (2, u32::MAX)] {
        assert!(Agent::start(child, console, SCRIPTS).is_err());
    }
    assert!(Agent::start(2, 1, Consent::default()).is_err());
    assert!(
        Agent::start(
            2,
            1,
            Consent {
                input: true,
                ..SCRIPTS
            }
        )
        .is_err()
    );
    let mut pin = start().session;
    assert!(!native_pin(&pin, 8));
    pin.backend = BackendKind::Multi;
    assert!(!native_pin(&pin, 9));
    pin.backend = BackendKind::Native;
    pin.session_generation = Id::Number(1);
    assert!(!native_pin(&pin, 9));
}

#[test]
fn recycled_child_and_reconnected_client_cannot_reuse_tickets() {
    let mut agent = start();
    let old = start().issue();
    assert_ne!(agent.session, old.session);
    let current = agent.issue();
    let mut stub = Stub::new();
    for ticket in [old, agent.issue()] {
        let message = Message {
            ticket,
            request: run(),
        };
        assert_eq!(
            agent
                .dispatch(
                    current.clone(),
                    message,
                    Instant::now() + Duration::from_secs(1),
                    &|| Ok(()),
                    &mut stub
                )
                .unwrap_err(),
            Failure::Stale
        );
    }
    assert_eq!(stub.calls, 0);
}

#[test]
fn strict_wire_has_no_path_program_or_foreign_provider() {
    for json in [
        r#"{"run":{"task_id":"ok","digest":"a","path":"x"}}"#,
        r#"{"run":{"task_id":"ok","digest":"a","provider":"yomori"}}"#,
        r#"{"stop":{"run_id":"ok","args":[]}}"#,
        r#"{"shell":"x"}"#,
    ] {
        assert!(serde_json::from_str::<Request>(json).is_err());
    }
    for request in [
        Request::Stop { run_id: "".into() },
        Request::Track {
            run_id: "../id".into(),
        },
        Request::Run {
            task_id: "file.exe".into(),
            digest: "a".repeat(64),
        },
        Request::Run {
            task_id: "ok".into(),
            digest: "g".repeat(64),
        },
    ] {
        assert_eq!(request.validate(), Err(Failure::Invalid));
    }
}

#[test]
fn discovery_intersects_consent_probe_and_routability() {
    let mut agent = start();
    let mut stub = Stub::new();
    stub.ops = vec![
        Run(Builtin),
        TaskList(Builtin),
        Run(ScriptProvider::Yomori),
        D3d11,
        WindowInput,
    ];
    let Reply::Capabilities(ops) = invoke(&mut agent, &mut stub, Request::Discover).unwrap() else {
        panic!()
    };
    assert_eq!(ops, vec![TaskList(Builtin)]);
    assert_eq!(
        invoke(&mut agent, &mut stub, run()).unwrap_err(),
        Failure::Unsupported
    );
    let target = Target {
        pid: 1,
        hwnd: 7,
        size: [10, 10],
    };
    assert_eq!(
        invoke(
            &mut agent,
            &mut stub,
            Request::Frame {
                target: target.clone()
            }
        )
        .unwrap_err(),
        Failure::Denied
    );
    let input = Request::Input {
        target,
        control_token: fresh_id(),
        action: Action::MoveRelative { dx: 3, dy: 1 },
    };
    agent.consent.frames = true;
    assert_eq!(
        invoke(&mut agent, &mut stub, input.clone()).unwrap_err(),
        Failure::Denied
    );
    agent.consent.input = true;
    stub.ops = vec![D3d11, WindowInput, MoveRelative];
    assert_eq!(
        invoke(&mut agent, &mut stub, input).unwrap_err(),
        Failure::Denied
    );
    assert_eq!(stub.calls, 0);
}

#[test]
fn expired_or_revoked_during_probe_never_dispatches() {
    let mut agent = start();
    let mut stub = Stub::new();
    for deadline in [Instant::now(), Instant::now() + Duration::from_secs(1)] {
        let checked = Cell::new(false);
        let check = || {
            ensure!(!checked.replace(true));
            Ok(())
        };
        let ticket = agent.issue();
        let result = agent.dispatch(
            ticket.clone(),
            Message {
                ticket,
                request: run(),
            },
            deadline,
            &check,
            &mut stub,
        );
        assert_eq!(result.unwrap_err(), Failure::Stale);
    }
    assert_eq!(stub.calls, 0);
}

#[test]
fn unknown_never_unlocks_or_replays_even_after_tracking() {
    let mut agent = start();
    let mut stub = Stub::new();
    assert_eq!(
        invoke(&mut agent, &mut stub, run()).unwrap_err(),
        Failure::Unknown
    );
    assert!(agent.locked);
    stub.response = Some(Reply::Run {
        run_id: "a".into(),
        state: RunState::Ended,
        release: Release::Verified,
    });
    assert!(invoke(&mut agent, &mut stub, Request::Track { run_id: "a".into() }).is_ok());
    assert_eq!(
        invoke(&mut agent, &mut stub, run()).unwrap_err(),
        Failure::Locked
    );
    assert_eq!(stub.calls, 2);
    assert!(!Request::Stop { run_id: "a".into() }.accepts(&Reply::Run {
        run_id: "b".into(),
        state: RunState::Ended,
        release: Release::Verified
    }));
}

#[test]
fn input_requires_exact_target_and_verified_release() {
    let mut agent = start();
    agent.consent = Consent {
        frames: true,
        input: true,
        messages: true,
        scripts: false,
    };
    let mut stub = Stub::new();
    stub.ops = vec![D3d11, WindowInput, Operation::WindowMessages];
    let input = |x| Request::Input {
        target: Target {
            pid: 12,
            hwnd: 7,
            size: [10, 10],
        },
        control_token: fresh_id(),
        action: Action::Click { x, y: 3 },
    };
    assert_eq!(
        invoke(&mut agent, &mut stub, input(10)).unwrap_err(),
        Failure::Invalid
    );
    stub.response = Some(Reply::Input {
        release: Release::Unknown,
    });
    assert_eq!(
        invoke(&mut agent, &mut stub, input(9)).unwrap_err(),
        Failure::Unknown
    );
    assert_eq!(
        invoke(&mut agent, &mut stub, input(9)).unwrap_err(),
        Failure::Locked
    );
    assert_eq!(stub.calls, 1);
}

mod frames;

#[cfg(windows)]
#[test]
fn offline_duplex_single_instance_peer_and_timeout() -> Result<()> {
    use super::{identity::Process, pipe::Pipe};
    use windows_sys::Win32::System::RemoteDesktop::ProcessIdToSessionId;
    let mut session = 0;
    ensure!(unsafe { ProcessIdToSessionId(std::process::id(), &mut session) } != 0);
    let me = Process::local(session)?;
    // Reserved ID: never a production service, no station or game access.
    let id = u32::MAX;
    let server = Pipe::listen(id, &me)?;
    assert!(Pipe::listen(id, &me).is_err());
    let deadline = Instant::now() + Duration::from_secs(5);
    let worker = std::thread::spawn(move || -> Result<()> {
        server.accept(
            &|| {
                ensure!(Instant::now() < deadline);
                Ok(())
            },
            || Ok(()),
        )?;
        let _peer = me.peer(server.raw(), session, true)?;
        assert!(
            me.peer(server.raw(), session.wrapping_add(1), true)
                .is_err()
        );
        assert_eq!(server.read(32, deadline)?, b"request");
        server.write(b"response", 32, deadline)?;
        assert_eq!(server.read(32, deadline)?, b"received");
        assert!(
            server
                .read(32, Instant::now() + Duration::from_millis(30))
                .is_err()
        );
        server.disconnect()
    });
    let client = Pipe::open(id)?;
    let _server = Process::local(session)?.peer(client.raw(), session, false)?;
    assert!(client.write(b"too long", 2, deadline).is_err());
    client.write(b"request", 32, deadline)?;
    assert_eq!(client.read(32, deadline)?, b"response");
    client.write(b"received", 32, deadline)?;
    worker.join().unwrap()
}

#[cfg(windows)]
#[test]
fn lost_ack_locks_the_generation_after_one_dispatch() -> Result<()> {
    use super::{
        identity::Process,
        pipe::{MAX_REPLY, MAX_REQUEST, Pipe},
    };
    use windows_sys::Win32::System::RemoteDesktop::ProcessIdToSessionId;
    let mut session = 0;
    ensure!(unsafe { ProcessIdToSessionId(std::process::id(), &mut session) } != 0);
    let me = Process::local(session)?;
    let server = Pipe::listen(0, &me)?;
    let deadline = Instant::now() + Duration::from_secs(5);
    let worker = std::thread::spawn(move || -> Result<()> {
        server.accept(
            &|| {
                ensure!(Instant::now() < deadline);
                Ok(())
            },
            || Ok(()),
        )?;
        let _peer = me.peer(server.raw(), session, true)?;
        let mut agent = start();
        let mut stub = Stub::new();
        stub.response = Some(Reply::Run {
            run_id: "owned".into(),
            state: RunState::Running,
            release: Release::Held,
        });
        assert!(transport::respond(&server, &mut agent, &mut stub, &|| Ok(())).is_err());
        assert!(agent.locked);
        assert_eq!(
            invoke(&mut agent, &mut stub, run()).unwrap_err(),
            Failure::Locked
        );
        assert_eq!(stub.calls, 1);
        Ok(())
    });
    let client = Pipe::open(0)?;
    let _server = Process::local(session)?.peer(client.raw(), session, false)?;
    let ticket: Ticket = serde_json::from_slice(&client.read(MAX_REQUEST, deadline)?)?;
    let message = Message {
        ticket,
        request: run(),
    };
    client.write(&serde_json::to_vec(&message)?, MAX_REQUEST, deadline)?;
    let receipt: Receipt = serde_json::from_slice(&client.read(MAX_REPLY, deadline)?)?;
    assert_eq!(receipt.ticket, message.ticket);
    assert!(matches!(receipt.result, Ok(Reply::Run { .. })));
    drop(client);
    worker.join().unwrap()
}

#[test]
fn queue_receipt_is_bound_to_the_reviewed_head_and_live_batch() {
    let t = Task {
        task_id: "one".into(),
        digest: "a".repeat(64),
    };
    assert!(
        Request::Queue {
            tasks: vec![t.clone(), t.clone()]
        }
        .validate()
        .is_err()
    );
    let q = Request::Queue {
        tasks: vec![
            t.clone(),
            Task {
                task_id: "two".into(),
                digest: "b".repeat(64),
            },
        ],
    };
    let mut status = BatchStatus {
        batch_id: "c".repeat(32),
        run_id: "d".repeat(32),
        position: 1,
        total: 2,
        task_id: t.task_id,
        digest: t.digest,
        state: BatchState::Running,
        released: false,
    };
    assert!(q.validate().is_ok() && q.mutates() && q.accepts(&Reply::Batch(status.clone())));
    let read = Request::QueueStatus {
        batch_id: status.batch_id.clone(),
    };
    let stop = Request::QueueStop {
        batch_id: status.batch_id.clone(),
    };
    assert!(!read.mutates() && stop.mutates());
    assert!(
        read.accepts(&Reply::Batch(status.clone())) && !stop.accepts(&Reply::Batch(status.clone()))
    );
    status.digest = "f".repeat(64);
    assert!(!q.accepts(&Reply::Batch(status.clone())));
    status.released = true;
    assert!(!read.accepts(&Reply::Batch(status.clone())));
    status.state = BatchState::Ended;
    assert!(!read.accepts(&Reply::Batch(status.clone())));
    status.state = BatchState::Stopped;
    assert!(stop.accepts(&Reply::Batch(status.clone())));
    status.batch_id = "e".repeat(32);
    assert!(!stop.accepts(&Reply::Batch(status)));
}

#[test]
fn review_is_not_a_control_token_or_a_delivery_receipt() {
    let target = Target {
        pid: 7,
        hwnd: 9,
        size: [32, 32],
    };
    let action = Action::Key {
        vk: b'W',
        hold_ms: 100,
    };
    let ask = Request::ReviewStep {
        target: target.clone(),
        action: action.clone(),
    };
    let id = "a".repeat(32);
    assert!(ask.validate().is_ok() && ask.mutates());
    assert!(!ask.accepts(&Reply::WindowPair));
    assert!(!ask.accepts(&Reply::StepReview {
        id: id.clone(),
        ready: true
    }));
    let read = Request::StepStatus { id: id.clone() };
    assert!(!read.mutates());
    assert!(!read.accepts(&Reply::StepReview {
        id: "b".repeat(32),
        ready: true
    }));
    let invalid = Request::ApplyStep {
        id,
        target: target.clone(),
        action,
        control_token: "12".into(),
    };
    assert!(invalid.validate().is_err());
    assert!(
        Request::ReviewStep {
            target,
            action: Action::MoveRelative { dx: 1, dy: 2 }
        }
        .validate()
        .is_err()
    );
}
