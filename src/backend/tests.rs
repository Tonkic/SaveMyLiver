use super::*;
use Operation::*;
use ScriptProvider::{Builtin, Yomori};
use serde_json::json;

fn key(backend: BackendKind) -> SessionKey {
    SessionKey {
        backend,
        session_id: match backend {
            BackendKind::Native => Id::Number(3),
            _ => Id::Token("ch1".into()),
        },
        session_generation: Id::Number(7),
    }
}

#[test]
fn native_default_never_fills_a_missing_pin() {
    assert_eq!(BackendKind::default(), BackendKind::Native);
    let pin = key(BackendKind::Native);
    let valid = json!({"backend":"native", "session_id":3, "session_generation":7});
    assert_eq!(json!(pin), valid);
    for field in ["backend", "session_id", "session_generation"] {
        let mut missing = valid.clone();
        missing.as_object_mut().unwrap().remove(field);
        assert!(serde_json::from_value::<SessionKey>(missing).is_err());
    }
    for backend in ["desktop", "automas", "auto"] {
        let mut invalid = valid.clone();
        invalid["backend"] = json!(backend);
        assert!(serde_json::from_value::<SessionKey>(invalid).is_err());
    }
    for id in [
        Id::Number(0),
        Id::Number(u32::MAX.into()),
        Id::Token("3".into()),
    ] {
        let bad = SessionKey {
            session_id: id,
            ..pin.clone()
        };
        assert!(Runtime::new(bad, true, [D3d11]).is_err());
    }
    for id in [Id::Token(String::new()), Id::Token(" ".into())] {
        let bad = SessionKey {
            session_generation: id,
            ..pin.clone()
        };
        assert!(Runtime::new(bad, true, [D3d11]).is_err());
    }
}

#[test]
fn unverified_agent_is_status_only_even_with_advertised_features() {
    let pin = key(BackendKind::Native);
    let ops = [
        WindowList,
        D3d11,
        WindowInput,
        MoveRelative,
        TaskList(Builtin),
        Run(Builtin),
        Stop(Builtin),
        Track(Builtin),
    ];
    let inventory = [Runtime::new(pin.clone(), false, ops).unwrap()];
    assert!(route(&inventory, &pin, Status).is_ok());
    assert_eq!(json!(inventory[0])["available"], json!(["status"]));
    for op in ops {
        assert!(route(&inventory, &pin, op).is_err());
    }
}

#[test]
fn no_fallback_on_missing_capability_or_identity_change() {
    let pin = key(BackendKind::Multi);
    let other = Runtime::new(key(BackendKind::Yomori), true, [D3d11]).unwrap();
    let inventory = [
        other,
        Runtime::new(pin.clone(), true, [WindowList]).unwrap(),
    ];
    assert_eq!(route(&inventory, &pin, WindowList).unwrap().session(), &pin);
    assert!(route(&inventory, &pin, D3d11).is_err());
    assert!(route(&inventory[..1], &pin, Status).is_err());
    for id in [Id::Token("ch2".into()), Id::Token("CH1".into())] {
        let changed = SessionKey {
            session_id: id,
            ..pin.clone()
        };
        assert!(route(&inventory, &changed, Status).is_err());
    }
    for generation in [Id::Number(8), Id::Token("7".into())] {
        let changed = SessionKey {
            session_generation: generation,
            ..pin.clone()
        };
        assert!(route(&inventory, &changed, Status).is_err());
    }
}

#[test]
fn ambiguous_live_inventory_blocks_even_an_exact_match() {
    let pin = key(BackendKind::Yomori);
    for id in ["ch1", "CH1"] {
        let duplicate = SessionKey {
            session_id: Id::Token(id.into()),
            session_generation: Id::Number(8),
            ..pin.clone()
        };
        let inventory = [
            Runtime::new(pin.clone(), true, [D3d11]).unwrap(),
            Runtime::new(duplicate, true, [D3d11]).unwrap(),
        ];
        assert!(route(&inventory, &pin, D3d11).is_err());
    }
}

#[test]
fn observation_is_not_input_and_input_requires_frames() {
    let pin = key(BackendKind::Native);
    for (ops, input, relative) in [
        (vec![D3d11], false, false),
        (vec![WindowInput, MoveRelative], false, false),
        (vec![D3d11, MoveRelative], false, false),
        (vec![D3d11, WindowInput], true, false),
        (vec![D3d11, WindowInput, MoveRelative], true, true),
    ] {
        let inventory = [Runtime::new(pin.clone(), true, ops).unwrap()];
        assert_eq!(route(&inventory, &pin, WindowInput).is_ok(), input);
        assert_eq!(route(&inventory, &pin, MoveRelative).is_ok(), relative);
    }
}

#[test]
fn scripts_do_not_borrow_control_or_vision_from_other_providers() {
    let pin = key(BackendKind::Native);
    for missing in [Stop(Builtin), Track(Builtin)] {
        let ops = [
            TaskList(Builtin),
            Run(Builtin),
            Stop(Builtin),
            Track(Builtin),
            Stop(Yomori),
            Track(Yomori),
        ];
        let advertised = ops.into_iter().filter(|op| *op != missing);
        let inventory = [Runtime::new(pin.clone(), true, advertised).unwrap()];
        assert!(route(&inventory, &pin, TaskList(Builtin)).is_ok());
        for op in [missing, Run(Builtin), D3d11, WindowInput] {
            assert!(route(&inventory, &pin, op).is_err());
        }
    }
}

#[test]
fn script_operations_require_the_bound_backend_even_if_both_are_advertised() {
    let ops = |provider| {
        [
            TaskList(provider),
            Run(provider),
            Stop(provider),
            Track(provider),
        ]
    };
    for (backend, allowed) in [
        (BackendKind::Native, Some(Builtin)),
        (BackendKind::Yomori, Some(Yomori)),
        (BackendKind::Multi, None),
    ] {
        let pin = key(backend);
        let advertised = ops(Builtin).into_iter().chain(ops(Yomori));
        let inventory = [Runtime::new(pin.clone(), true, advertised).unwrap()];
        for provider in [Builtin, Yomori] {
            for op in ops(provider) {
                assert_eq!(
                    route(&inventory, &pin, op).is_ok(),
                    allowed == Some(provider)
                );
            }
        }
    }
    assert_eq!(json!(Run(Builtin)), json!({"run":"builtin"}));
    for op in ["task_list", "run", "stop", "track"] {
        assert!(serde_json::from_value::<Operation>(json!({(op):"automas"})).is_err());
    }
}
