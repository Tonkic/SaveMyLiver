//! Translate one already-authorized action per request. Never retry a gesture or
//! carry a window's coordinates over to a desktop target.
use crate::yomori::{
    Backend,
    receipts::{self, Delivery},
};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::path::Path;
use uuid::Uuid;

#[derive(Debug, Clone)]
pub(super) enum DirectAction {
    Click {
        point: [u32; 2],
        button: String,
        hold_ms: u64,
        pre_hover_ms: u64,
        preposition: bool,
        atomic: bool,
        double: bool,
    },
    Move {
        point: [u32; 2],
    },
    MoveRelative {
        dx: i32,
        dy: i32,
        steps: Option<u32>,
        step_delay_ms: Option<u64>,
        button: Option<String>,
    },
    Drag {
        from: [u32; 2],
        to: [u32; 2],
        button: String,
        hold_ms: u64,
        steps: u32,
    },
    Wheel {
        point: [u32; 2],
        delta: i64,
    },
    Key {
        key: String,
        hold_ms: u64,
    },
    Chord {
        keys: Vec<String>,
        hold_ms: u64,
    },
    Type {
        text: String,
    },
    Wait {
        ms: u64,
    },
    Raw {
        action: String,
        params: serde_json::Map<String, Value>,
    },
}

fn stateless_receipt(reply: Value) -> Result<Value> {
    if crate::exploration_evidence::active() {
        crate::exploration_evidence::receipt("stateless", &reply);
        crate::exploration_evidence::check()
            .context("delivery or release unconfirmed; check input status")?;
    }
    Ok(reply)
}

pub(crate) fn normalize_key_v2(raw: &str) -> String {
    let mut parts = vec![];
    for part in raw.split('+') {
        let trimmed = part.trim();
        let lower = trimmed.to_ascii_lowercase();
        let mapped = match lower.as_str() {
            "esc" | "escape" => "Esc".to_owned(),
            "enter" | "return" => "Enter".to_owned(),
            "space" => "Space".to_owned(),
            "tab" => "Tab".to_owned(),
            "backspace" => "Backspace".to_owned(),
            "up" => "Up".to_owned(),
            "down" => "Down".to_owned(),
            "left" => "Left".to_owned(),
            "right" => "Right".to_owned(),
            "ctrl" | "control" => "Ctrl".to_owned(),
            "alt" => "Alt".to_owned(),
            "shift" => "Shift".to_owned(),
            "win" | "meta" | "super" => "Win".to_owned(),
            s if s.starts_with('f')
                && s.len() >= 2
                && s[1..].bytes().all(|b| b.is_ascii_digit()) =>
            {
                s.to_ascii_uppercase()
            }
            s if s.len() == 1 && s.bytes().all(|b| b.is_ascii_alphabetic()) => {
                s.to_ascii_uppercase()
            }
            _ => trimmed.to_owned(),
        };
        parts.push(mapped);
    }
    parts.join("+")
}

#[derive(Debug)]
struct Settled(&'static str, Value);
impl std::fmt::Display for Settled {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{}; release verified; recheck target, do not replay: {}",
            self.0, self.1
        )
    }
}
impl std::error::Error for Settled {}

pub(super) fn settled_failure(error: &anyhow::Error) -> bool {
    error.is::<Settled>()
}

pub(super) struct Request {
    args: Value,
    expected: Option<(String, u64)>,
}

pub(super) fn valid_reference(r: &str) -> bool {
    r.len() == 32
        && r.bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'+' | b'/'))
}

impl Request {
    pub(super) fn prepare(
        commands: bool,
        channel: &str,
        process: Option<&str>,
        reference: Option<&str>,
        origin: [u32; 2],
        payload: &Value,
    ) -> Result<Self> {
        if !commands {
            return Ok(Self {
                args: payload.clone(),
                expected: None,
            });
        }
        ensure!(payload["channel"] == channel, "input channel mismatch");
        let target = match (process, reference) {
            (Some(_), Some(r)) if valid_reference(r) => {
                json!({"scope":"window","window_ref":r})
            }
            (None, None) if origin == [0, 0] => json!({"scope":"desktop"}),
            _ => bail!("invalid command target; recheck window binding"),
        };
        let command = translate(payload, origin)?;
        let cost = command["count"].as_u64().unwrap_or(1);
        let id = Uuid::new_v4().simple().to_string();
        Ok(Self {
            args: json!({"channel_id":channel, "target":target,"request_id":id,"commands":[command]}),
            expected: Some((id, cost)),
        })
    }

    pub(super) fn mark(&self, path: &Path) -> Result<()> {
        let record = if let Some((id, cost)) = &self.expected {
            json!({"format":1,"channel_id":self.args["channel_id"],"request_id":id,"cost":cost})
        } else {
            json!({"format":2,"kind":"stateless","channel_id":self.args["channel"]})
        };
        crate::dispatch::record_pending(path, record)
    }

    pub(super) fn send(self, api: &impl Backend) -> Result<Value> {
        let channel = self.args["channel_id"].as_str().map(str::to_owned);
        let mut reply = match api.call("yomori_input", self.args) {
            Ok(r) => r,
            Err(e) => {
                if let Some((id, cost)) = &self.expected
                    && let Some(r) = e.downcast_ref::<receipts::Refusal>()
                    && receipts::classify(&r.0, id, *cost, false) == Delivery::Rejected
                {
                    return Err(Settled("not dispatched", receipts::summary(&r.0)).into());
                }
                // Only recover a missing transport reply. Never reinterpret a
                // contradictory response or continue the original batch on a late reply.
                if let (Some((id, cost)), Some(ch)) = (&self.expected, channel)
                    && api.can_check_lost_input(&e)
                    && let Ok(r) = receipts::query(api, &ch, id)
                {
                    let outcome = match receipts::classify(&r, id, *cost, false) {
                        Delivery::Sent => "dispatch confirmed after lost reply",
                        Delivery::Rejected => "not dispatched",
                        Delivery::Unknown => return Err(e),
                    };
                    return Err(Settled(outcome, receipts::summary(&r)).into());
                }
                return Err(e);
            }
        };
        if let Some((id, cost)) = self.expected {
            ensure!(
                receipts::classify(&reply, &id, cost, true) == Delivery::Sent,
                "unconfirmed command receipt for {id}; check delivery and release, do not replay"
            );
            // Evidence consumers use a boolean. Preserve the controller count separately.
            reply["dispatch_count"] = json!(cost);
            reply["dispatched"] = json!(true);
        }
        stateless_receipt(reply)
    }
}

fn keys(names: &[&str]) -> Result<Vec<String>> {
    ensure!((1..=4).contains(&names.len()), "expected one to four keys");
    let mut result = Vec::new();
    for name in names {
        let k = normalize_key_v2(name).to_ascii_lowercase();
        ensure!(
            (1..=24).contains(&k.len())
                && k.bytes().all(|c| c.is_ascii_alphanumeric())
                && !result.contains(&k),
            "invalid or repeated command key"
        );
        result.push(k);
    }
    Ok(result)
}

fn text_ok(text: &str) -> bool {
    !text.is_empty()
        && text.encode_utf16().count() <= 2000
        && !text
            .chars()
            .any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'))
}

pub(super) fn preflight(actions: &[DirectAction]) -> Result<()> {
    use DirectAction::*;
    for action in actions {
        match action {
            Raw { .. } => bail!("commands protocol requires typed actions, not raw"),
            MoveRelative {
                steps,
                step_delay_ms,
                button,
                ..
            } => ensure!(
                steps.is_none() && step_delay_ms.is_none() && button.is_none(),
                "commands move_relative accepts dx/dy only"
            ),
            Click { hold_ms, .. } => ensure!(
                *hold_ms == 60,
                "commands click uses the controller duration; custom hold_ms is unsupported"
            ),
            Type { text } => ensure!(
                text_ok(text),
                "commands text requires a single line of at most 2000 UTF-16 units"
            ),
            Key { key, .. } => {
                keys(&key.split('+').collect::<Vec<_>>())?;
            }
            Chord { keys: names, .. } => {
                keys(&names.iter().map(String::as_str).collect::<Vec<_>>())?;
            }
            _ => (),
        }
    }
    Ok(())
}

fn translate(p: &Value, origin: [u32; 2]) -> Result<Value> {
    let point = |x: &str, y: &str| -> Result<Value> {
        let axis = |field: &str, offset: u32| {
            p[field]
                .as_u64()
                .and_then(|v| v.checked_sub(u64::from(offset)))
                .filter(|&v| v <= 65535)
                .context("invalid command coordinate")
        };
        Ok(json!({"x":axis(x,origin[0])?,"y":axis(y,origin[1])?}))
    };
    let kind = p["action"].as_str().context("missing input action")?;
    Ok(match kind {
        "move" | "click" | "double_click" | "wheel" => {
            let mut cmd = point("x", "y")?;
            match kind {
                "move" => cmd["type"] = json!("move"),
                "wheel" => {
                    cmd["type"] = json!("scroll");
                    cmd["dy"] = json!(
                        p["delta"]
                            .as_i64()
                            .filter(|v| (-24..=24).contains(v) && *v != 0)
                            .context("invalid scroll delta")?
                            * 120
                    );
                }
                _ => {
                    cmd["type"] = json!("click");
                    cmd["button"] = p["button"].clone();
                    cmd["count"] = json!(if kind == "double_click" { 2 } else { 1 });
                }
            }
            cmd
        }
        "move_relative" => {
            ensure!(
                ["button", "steps", "step_delay_ms"]
                    .iter()
                    .all(|k| p.get(*k).is_none()),
                "commands move_relative accepts dx/dy only"
            );
            json!({"type":"move_relative","dx":p["dx"],"dy":p["dy"]})
        }
        "drag" => {
            json!({"type":"drag","points":[point("x","y")?,point("end_x","end_y")?],"button":p["button"],"ms":p["hold_ms"]})
        }
        "key" => {
            let names = if let Some(a) = p["keys"].as_array() {
                a.iter()
                    .map(|v| v.as_str().context("missing key name"))
                    .collect::<Result<Vec<_>>>()?
            } else {
                p["key"]
                    .as_str()
                    .context("missing key")?
                    .split('+')
                    .collect()
            };
            json!({"type":"press","keys":keys(&names)?,"ms":p["hold_ms"]})
        }
        "type" => json!({"type":"text","text":p["text"]}),
        _ => bail!("unsupported command action"),
    })
}

#[cfg(test)]
mod tests {
    use super::super::direct;
    use super::*;
    use std::cell::Cell;
    const REF: &str = "0123456789abcdef0123456789abcd+/";

    #[test]
    fn client_coordinates_and_command_shapes() -> Result<()> {
        for (p, want) in [
            (
                json!({"action":"move","x":103,"y":52}),
                json!({"type":"move","x":3,"y":2}),
            ),
            (
                json!({"action":"wheel","x":103,"y":52,"delta":-3}),
                json!({"type":"scroll","x":3,"y":2,"dy":-360}),
            ),
            (
                json!({"action":"drag","x":103,"y":52,"end_x":108,"end_y":59,"button":"right","hold_ms":300}),
                json!({"type":"drag","points":[{"x":3,"y":2},{"x":8,"y":9}],"button":"right","ms":300}),
            ),
            (
                json!({"action":"double_click","x":103,"y":52,"button":"left"}),
                json!({"type":"click","x":3,"y":2,"button":"left","count":2}),
            ),
            (
                json!({"action":"move_relative","dx":-8,"dy":5}),
                json!({"type":"move_relative","dx":-8,"dy":5}),
            ),
            (
                json!({"action":"key","key":"Ctrl+A","hold_ms":100}),
                json!({"type":"press","keys":["ctrl","a"],"ms":100}),
            ),
            (
                json!({"action":"key","keys":["W","D"],"hold_ms":420}),
                json!({"type":"press","keys":["w","d"],"ms":420}),
            ),
            (
                json!({"action":"type","text":"example"}),
                json!({"type":"text","text":"example"}),
            ),
        ] {
            assert_eq!(translate(&p, [100, 50])?, want);
        }
        let p = json!({"channel":"a","action":"move","x":103,"y":52});
        let make = || Request::prepare(true, "a", Some("demo.exe"), Some(REF), [100, 50], &p);
        let args = make()?.args;
        assert_eq!(args.as_object().unwrap().len(), 4);
        assert_eq!(args["channel_id"], "a");
        assert_eq!(args["target"], json!({"scope":"window","window_ref":REF}));
        assert_eq!(args["commands"][0]["x"], 3);
        assert_ne!(args["request_id"], make()?.args["request_id"]);
        assert!(Request::prepare(true, "a", Some("demo.exe"), None, [0, 0], &p).is_err());
        assert!(Request::prepare(true, "a", None, Some(REF), [0, 0], &p).is_err());
        assert!(Request::prepare(true, "b", None, None, [0, 0], &p).is_err());
        assert!(translate(&p, [104, 50]).is_err());
        Ok(())
    }

    struct Mock<'a>(&'a str, Cell<usize>);
    impl Backend for Mock<'_> {
        fn call(&self, name: &str, args: Value) -> Result<Value> {
            assert_eq!(name, "yomori_input");
            self.1.set(self.1.get() + 1);
            assert_eq!(args["target"], json!({"scope":"desktop"}));
            let id = args["request_id"].as_str().unwrap();
            assert_eq!(id.len(), 32);
            assert!(
                id.bytes()
                    .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
            );
            let mut r = json!({"request_id":id,"held":0,"released":true,"results":[{"index":0,"status":"succeeded"}],"dispatched":2});
            match self.0 {
                "ok" => (),
                "timeout" => bail!("timeout"),
                "index" => r["results"][0]["index"] = json!(1),
                "interrupted" => r["results"][0]["status"] = json!("interrupted"),
                "count" => r["dispatched"] = json!(1),
                field => r[field] = Value::Null,
            }
            Ok(r)
        }
    }

    #[test]
    fn require_matching_complete_released_receipt_without_retry() -> Result<()> {
        for fault in [
            "ok",
            "timeout",
            "request_id",
            "released",
            "held",
            "results",
            "index",
            "interrupted",
            "count",
        ] {
            let mock = Mock(fault, Cell::new(0));
            let request = Request::prepare(
                true,
                "a",
                None,
                None,
                [0, 0],
                &json!({"channel":"a","action":"double_click","button":"left","x":1,"y":2}),
            )?;
            let result = request.send(&mock);
            assert_eq!(result.is_ok(), fault == "ok");
            assert_eq!(mock.1.get(), 1);
        }
        Ok(())
    }

    #[test]
    fn lost_reply_checks_once_without_replay_or_continuation() -> Result<()> {
        struct Lost<'a>(&'a str, Cell<usize>, std::cell::RefCell<Value>);
        impl Backend for Lost<'_> {
            fn can_check_lost_input(&self, _: &anyhow::Error) -> bool {
                true
            }
            fn call(&self, name: &str, args: Value) -> Result<Value> {
                let n = self.1.get();
                self.1.set(n + 1);
                if n == 0 {
                    assert_eq!(name, "yomori_input");
                    self.2.replace(args["request_id"].clone());
                    bail!("lost")
                }
                assert_eq!(name, "yomori_status");
                assert_eq!(
                    args,
                    json!({"view":"input_request","channel":"a","request_id":*self.2.borrow()})
                );
                let mut reply = json!({"request_id":args["request_id"],"success":true,"delivery":"dispatched","dispatch_attempted":true,"dispatched":1,"released":true,"held":0,"release_verified":true,"retry_safe":false,"results":[{"index":0,"status":"succeeded"}]});
                match self.0 {
                    "sent"=>(),
                    "rejected"=>return Err(receipts::Refusal(json!({"request_id":args["request_id"],"success":false,"delivery":"not_dispatched","dispatch_attempted":false,"dispatched":0,"released":true,"held":0,"release_verified":true,"retry_safe":false,"results":[{"index":0,"status":"skipped"}],"error":"INPUT_TARGET"})).into()),
                    "missing"=>bail!("unavailable"),
                    "request"=>reply["request_id"]=json!("other"),
                    "channel"=>reply["channel_id"]=json!("other"),
                    "pending"=>reply["state"]=json!("pending"),
                    _=>reply["release_verified"]=json!(false),
                }
                Ok(reply)
            }
        }
        for outcome in [
            "sent",
            "rejected",
            "missing",
            "request",
            "channel",
            "pending",
            "unreleased",
        ] {
            let mock = Lost(outcome, Cell::new(0), std::cell::RefCell::default());
            let request = Request::prepare(
                true,
                "a",
                None,
                None,
                [0, 0],
                &json!({"channel":"a","action":"move","x":2,"y":3}),
            )?;
            let error = request.send(&mock).unwrap_err();
            assert_eq!(
                settled_failure(&error),
                matches!(outcome, "sent" | "rejected")
            );
            assert_eq!(mock.1.get(), 2);
        }
        Ok(())
    }

    #[test]
    fn reject_incompatible_tail_before_any_input() -> Result<()> {
        for tail in [
            json!({"type":"raw","action":"click"}),
            json!({"type":"move_relative","dx":1,"steps":3}),
            json!({"type":"type","text":"a\nb"}),
            json!({"type":"key","key":"Ctrl+Control"}),
            json!({"type":"click","x":1,"y":2,"hold_ms":400}),
        ] {
            let actions = direct::parse_actions(
                &json!({"actions":[{"type":"key","key":"Space"},tail]}),
                [100, 100],
            )?;
            assert!(preflight(&actions).is_err());
        }
        Ok(())
    }
}
