//! Select once, before trial dispatch, usage capture, or client construction.
//! No desktop preferences, discovery-based defaults or cross-adapter retries.
use crate::backend::{BackendKind, Id, SessionKey};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};

mod scripts;
#[cfg(test)]
mod tests;

pub(super) enum Route {
    Legacy,
    NativeStatus,
    NativeWindows,
    Agent,
    Targets(SessionKey),
    Multi,
    Plan(SessionKey),
    Frames,
    Window,
    Provider,
}

impl Route {
    pub(super) fn execute(self, name: &str, args: &Value) -> Result<Value> {
        match self {
            Self::Legacy => bail!("expected an explicit route"),
            Self::NativeStatus => crate::native_session::status(),
            Self::NativeWindows => crate::native_session::windows(args["process_exe"].as_str()),
            Self::Agent => {
                #[cfg(windows)]
                {
                    let runtime = crate::native_session::discover_runtime()?;
                    let mut result = serde_json::to_value(runtime)?;
                    result["native_actions"] = native_actions(
                        &result["available"],
                        crate::repair::is_full_access().unwrap_or(false),
                    );
                    result["input_authorized"] = json!(false);
                    Ok(result)
                }
                #[cfg(not(windows))]
                bail!("unsupported: native agent requires Windows")
            }
            Self::Targets(pin) => native_targets(&pin),
            Self::Multi => crate::multi_session::status(),
            Self::Plan(key) => {
                crate::multi_session::connection_plan(&key, args["confirm_connect"] == true)
            }
            Self::Frames => crate::frames::native::execute(name, args),
            Self::Window => {
                if name != "event_watch" {
                    crate::repair::require_full_access()?;
                }
                crate::window::native::execute(name, args)
            }
            Self::Provider => crate::scripts::providers::execute(name, args),
        }
    }
}

#[cfg(windows)]
fn native_targets(pin: &SessionKey) -> Result<Value> {
    let targets = crate::frames::native::targets(pin)?;
    Ok(json!({"session":pin,"targets":targets,"input_authorized":false}))
}

#[cfg(not(windows))]
fn native_targets(_: &SessionKey) -> Result<Value> {
    bail!("unsupported: native targets require Windows")
}

fn session_schema(multi: bool) -> Value {
    let (backend, id, generation) = if multi {
        (
            "multi",
            json!({"type":"string","pattern":"^multi-[1-9][0-9]{0,9}$"}),
            "^[0-9a-f]{64}$",
        )
    } else {
        (
            "native",
            json!({"type":"integer","minimum":1,"maximum":4294967294_u64}),
            "^[0-9a-fA-F]{32}$",
        )
    };
    json!({"type":"object","additionalProperties":false,
        "description":"原样传回 game_targets 给出的会话标识和代次。不可与通道、别名或自动连接混用。",
        "required":["backend","session_id","session_generation"],
        "properties":{"backend":{"type":"string","const":backend},"session_id":id,
            "session_generation":{"type":"string","pattern":generation}}})
}

const FRAMES: &[&str] = &["game_view", "game_observe", "game_wait"];
const WINDOW: &[&str] = &[
    "game_input",
    "game_align",
    "game_navigate",
    "event_watch",
    "event_execute",
];
const SCRIPTS: &[&str] = &["script_tasks", "script_run", "script_patrol"];

pub(super) fn schema(name: &str, fields: &mut Value) {
    if SCRIPTS.contains(&name) {
        scripts::schema(name, fields);
    } else if name == "game_targets" {
        fields["backend"] = json!({"type":"string","enum":["yomori","native","multi"]});
    } else if name == "game_connect" {
        fields["backend"] = json!({"type":"string","enum":["yomori","multi"]});
    } else if FRAMES.contains(&name) || WINDOW.contains(&name) {
        fields["backend"] = json!({"type":"string","enum":["yomori","native"],
            "description":"原生须传 session 和 process_exe。活动须精确 digest，执行另需 full 和 confirm_input；无可核实释放的输入端时不支持输入。"});
    } else {
        return;
    }
    if name == "game_input" {
        fields["confirm_input"] =
            json!({"type":"boolean","const":true,"description":"桌面分身必须明确确认本次操作。"});
        fields["action"]["description"] = json!(
            "桌面分身仅支持 native_actions 内的单个动作：{type:invoke_button,x,y,name}、{type:click,x,y} 或 {type:key,key,hold_ms}。使用原客户区像素，单键 1–2000 ms。须传 session、process_exe 和 confirm_input:true。"
        );
    }
    fields["session"] = session_schema(name == "game_connect");
}

fn pin(args: &Value, backend: BackendKind) -> Result<SessionKey> {
    let raw = &args["session"];
    let key: SessionKey = serde_json::from_value(raw.clone()).context("invalid session")?;
    ensure!(
        key.backend == backend && raw["backend"].is_string(),
        "unexpected session backend"
    );
    let valid = match (&key.session_id, &key.session_generation) {
        (Id::Number(id), Id::Token(g)) if backend == BackendKind::Native => {
            (1..u64::from(u32::MAX)).contains(id)
                && g.len() == 32
                && g.bytes().all(|b| b.is_ascii_hexdigit())
        }
        (Id::Token(id), Id::Token(g)) if backend == BackendKind::Multi => {
            id.strip_prefix("multi-").is_some_and(|slot| {
                !slot.starts_with('0')
                    && slot.bytes().all(|b| b.is_ascii_digit())
                    && slot.parse::<u32>().is_ok_and(|n| n != u32::MAX)
            }) && g.len() == 64
                && g.bytes()
                    .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        }
        _ => false,
    };
    ensure!(valid, "invalid session ID or generation");
    Ok(key)
}

fn only(args: &Value, allowed: &[&str]) -> bool {
    args.as_object().is_some_and(|fields| {
        fields.keys().all(|k| {
            matches!(k.as_str(), "activity_id" | "host_tokens") || allowed.contains(&k.as_str())
        })
    })
}

pub(super) fn select(name: &str, args: &mut Value) -> Result<Route> {
    let route = if SCRIPTS.contains(&name) {
        scripts::select(name, args)?
    } else if name == "game_targets"
        || name == "game_connect"
        || FRAMES.contains(&name)
        || WINDOW.contains(&name)
    {
        let backend = args.as_object_mut().unwrap().remove("backend");
        let route = if name == "game_targets"
            && only(args, &[])
            && backend.as_ref().is_none_or(|b| b == "native")
        {
            Route::NativeStatus
        } else {
            game(name, args)?
        };
        let expected = match route {
            Route::Legacy => "yomori",
            Route::Multi | Route::Plan(_) => "multi",
            _ => "native",
        };
        ensure!(
            backend.is_none_or(|value| value == expected),
            "conflicting backend or missing scope/session"
        );
        route
    } else {
        // Other tools have no new selectors. In particular guide_search owns
        // its existing, unrelated provider field.
        Route::Legacy
    };
    if !matches!(route, Route::Legacy) {
        // usage::measure defaults an event's group to its pack name. Neither
        // explicit nor implicit groups can opt another adapter into exploration.
        let group = args.get("activity_id").or_else(|| args.get("pack"));
        ensure!(
            !group
                .and_then(Value::as_str)
                .is_some_and(|id| id.starts_with("smlx-")),
            "unsupported exploration backend"
        );
    }
    Ok(route)
}

fn game(name: &str, args: &Value) -> Result<Route> {
    if name == "game_targets" {
        return match args["scope"].as_str() {
            Some("native") => {
                ensure!(
                    only(args, &["scope"]),
                    "native scope accepts no channel or connection options"
                );
                Ok(Route::NativeStatus)
            }
            Some("native_windows") => {
                ensure!(
                    only(args, &["scope", "process_exe"]),
                    "native windows accept only process_exe"
                );
                Ok(Route::NativeWindows)
            }
            Some("native_agent" | "multi") => {
                ensure!(only(args, &["scope"]), "unexpected discovery options");
                Ok(if args["scope"] == "multi" {
                    Route::Multi
                } else {
                    Route::Agent
                })
            }
            Some("native_targets") => {
                ensure!(
                    only(args, &["scope", "session"]),
                    "native_targets accepts only session"
                );
                Ok(Route::Targets(pin(args, BackendKind::Native)?))
            }
            _ => {
                ensure!(
                    args.get("session").is_none(),
                    "unexpected session for this scope"
                );
                Ok(Route::Legacy)
            }
        };
    }
    if name == "game_input"
        && (args.get("session").is_some()
            || args["action"]["type"] == "invoke_button"
            || args.get("confirm_input").is_some())
    {
        ensure!(
            args.get("session").is_some()
                && matches!(
                    args["action"]["type"].as_str(),
                    Some("invoke_button" | "click" | "key")
                )
                && args["confirm_input"] == true
                && only(args, &["session", "process_exe", "action", "confirm_input"]),
            "game_input requires one confirmed native action"
        );
    }
    if args.get("session").is_none() {
        ensure!(
            args.get("confirm_connect").is_none(),
            "multi session required"
        );
        return Ok(Route::Legacy);
    }
    if name == "game_connect" {
        ensure!(
            only(args, &["session", "confirm_connect"]) && args["confirm_connect"] == true,
            "multi requires only session and confirm_connect:true"
        );
        return Ok(Route::Plan(pin(args, BackendKind::Multi)?));
    }
    pin(args, BackendKind::Native)?;
    let exe = args["process_exe"]
        .as_str()
        .context("native process_exe required")?;
    crate::local_paths::validate_exe_name(exe)?;
    ensure!(
        [
            "target",
            "channel",
            "channel_id",
            "auto_connect",
            "allow_busy_queue",
            "force",
            "handoff",
            "experiment",
            "trial_id",
            "watch_id",
            "candidate",
            "alternatives",
            "ignore_loop",
            "max_segments"
        ]
        .iter()
        .all(|k| args.get(*k).is_none()),
        "conflicting native selectors or unsupported controls"
    );
    if FRAMES.contains(&name) {
        return Ok(Route::Frames);
    }
    ensure!(WINDOW.contains(&name), "unsupported native tool");
    if matches!(name, "event_watch" | "event_execute") {
        ensure!(
            crate::queue::digest(&args["digest"])
                && (name == "event_watch" || args["confirm_input"] == true),
            "native event requires digest and execution requires confirm_input:true"
        );
    }
    Ok(Route::Window)
}

#[cfg(any(windows, test))]
fn native_actions(available: &Value, full: bool) -> Value {
    let has = |key: &str| {
        available
            .as_array()
            .is_some_and(|ops| ops.iter().any(|op| op == key))
    };
    let mut actions = Vec::new();
    if full && has("window_list") && has("window_input") && has("d3d11") {
        if has("invoke_button") {
            actions.push("invoke_button");
        }
        if has("window_messages") {
            actions.extend(["click", "key"]);
        }
    }
    json!(actions)
}
