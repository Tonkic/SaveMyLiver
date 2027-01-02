//! Shared desktop and MCP boundary. Legacy tasks, patrol and run keep their
//! distinct existing handlers in service; never infer a provider here.
use crate::backend::{BackendKind, Id, SessionKey};
use anyhow::{Context, Result, bail, ensure};
use serde_json::Value;

fn fields(args: &Value, allowed: &[&str]) -> Result<()> {
    ensure!(
        args.as_object().is_some_and(|map| map.keys().all(|key| {
            matches!(
                key.as_str(),
                "provider" | "action" | "host_tokens" | "activity_id"
            ) || allowed.contains(&key.as_str())
        })),
        "unexpected script provider field"
    );
    Ok(())
}

fn builtin(name: &str, args: &Value) -> Result<Value> {
    let pin: SessionKey = serde_json::from_value(
        args.get("session")
            .cloned()
            .context("missing native session")?,
    )?;
    ensure!(
        pin.backend == BackendKind::Native
            && matches!(pin.session_id, Id::Number(id) if (1..u64::from(u32::MAX)).contains(&id))
            && matches!(&pin.session_generation, Id::Token(g) if g.len()==32 && g.bytes().all(|b| b.is_ascii_hexdigit())),
        "invalid native session"
    );
    let action = args["action"]
        .as_str()
        .context("explicit builtin action required")?;
    match (name, action) {
        ("script_tasks", "list" | "status") => fields(args, &["session", "day"])?,
        ("script_patrol", "queue_watch") => {
            fields(args, &["session", "batch_id", "timeout_secs"])?;
            crate::queue::batch_id(&args["batch_id"])?;
            let timeout = args
                .get("timeout_secs")
                .map_or(Some(15), Value::as_u64)
                .filter(|s| (1..=120).contains(s))
                .context("invalid native patrol timeout")?;
            #[cfg(windows)]
            return super::watch::wait(timeout, || {
                native_request(&pin, "script_run", "queue_status", args)
            });
            #[cfg(not(windows))]
            let _ = timeout;
        }
        ("script_run", "queue") => {
            fields(args, &["session", "items", "confirm_input"])?;
            crate::queue::reviewed_items(&args["items"])?;
        }
        ("script_run", "queue_status" | "queue_stop") => {
            fields(args, &["session", "batch_id", "confirm_input"])?;
            crate::queue::batch_id(&args["batch_id"])?;
            ensure!(
                action == "queue_stop" || args.get("confirm_input").is_none(),
                "unexpected confirmation"
            );
        }
        ("script_run", "start") => {
            fields(args, &["session", "task_id", "digest", "confirm_input"])?;
            crate::queue::id(&args["task_id"])?;
            ensure!(crate::queue::digest(&args["digest"]), "invalid task digest");
        }
        ("script_run" | "script_patrol", "status" | "track") | ("script_run", "stop") => {
            fields(args, &["session", "run_id", "confirm_input"])?;
            crate::queue::id(&args["run_id"])?;
        }
        _ => bail!("unsupported builtin script action"),
    }
    if matches!(action, "start" | "stop" | "queue" | "queue_stop") {
        ensure!(
            args["confirm_input"] == true,
            "confirm_input: true required"
        );
        crate::local_paths::access::require_full_access()?;
    }
    #[cfg(windows)]
    {
        native_request(&pin, name, action, args)
    }
    #[cfg(not(windows))]
    bail!("native script provider is unsupported on this platform")
}

#[cfg(windows)]
fn native_request(pin: &SessionKey, name: &str, action: &str, args: &Value) -> Result<Value> {
    use crate::{
        backend::{Operation, ScriptProvider::Builtin, route},
        dispatch, native_session,
        session_agent::{Reply, Request},
    };
    use serde_json::json;
    let (op, request) = match (name, action) {
        ("script_tasks", _) => (Operation::TaskList(Builtin), Request::TaskList),
        (_, "queue") => (
            Operation::Run(Builtin),
            Request::Queue {
                tasks: serde_json::from_value(args["items"].clone())?,
            },
        ),
        (_, "queue_status") => (
            Operation::Track(Builtin),
            Request::QueueStatus {
                batch_id: crate::queue::batch_id(&args["batch_id"])?.into(),
            },
        ),
        (_, "queue_stop") => (
            Operation::Stop(Builtin),
            Request::QueueStop {
                batch_id: crate::queue::batch_id(&args["batch_id"])?.into(),
            },
        ),
        (_, "start") => (
            Operation::Run(Builtin),
            Request::Run {
                task_id: crate::queue::id(&args["task_id"])?.into(),
                digest: args["digest"].as_str().context("missing digest")?.into(),
            },
        ),
        (_, "stop") => (
            Operation::Stop(Builtin),
            Request::Stop {
                run_id: crate::queue::id(&args["run_id"])?.into(),
            },
        ),
        _ => (
            Operation::Track(Builtin),
            Request::Track {
                run_id: crate::queue::id(&args["run_id"])?.into(),
            },
        ),
    };
    let root = crate::local_paths::home()?;
    let Id::Number(id) = pin.session_id else {
        bail!("invalid native session")
    };
    let lane = format!("native-{id}");
    let _owner = match request {
        Request::TaskList | Request::QueueStatus { .. } => None,
        Request::Run { .. } | Request::Queue { .. } => Some(
            dispatch::direct_guard(&root, &lane, false, || {
                ensure!(
                    !crate::script_engine::Store::pending(pin)?,
                    "unresolved native run"
                );
                Ok(())
            })?
            .0,
        ),
        _ => Some(dispatch::dispatch_lock_for(&root, Some(&lane))?),
    };
    let live = native_session::discover_runtime()?;
    route(std::slice::from_ref(&live), pin, op)?;
    match native_session::agent_request(pin, request)? {
        Reply::Tasks(tasks) => {
            if let Some(day) = args.get("day") {
                let index = match day.as_str() {
                    Some("today") => crate::script_engine::calendar::today(),
                    Some(name) => ["mon", "tue", "wed", "thu", "fri", "sat", "sun"]
                        .iter()
                        .position(|s| *s == name)
                        .context("invalid weekday")?,
                    None => bail!("invalid weekday"),
                };
                let rows = serde_json::to_value(tasks)?;
                let items = crate::script_engine::Store::open()?
                    .day(index, rows.as_array().context("missing approved tasks")?)?;
                Ok(json!({"session":pin,"weekday":index+1,"tasks":items,"input_authorized":false}))
            } else {
                Ok(json!({"session":pin,"tasks":tasks}))
            }
        }
        Reply::Batch(batch) => {
            let mut result = serde_json::to_value(&batch)?;
            result["session"] = json!(pin);
            result["release"] = json!(if batch.released { "verified" } else { "held" });
            result["rewards_verified"] = json!(false);
            Ok(result)
        }
        Reply::Run {
            run_id,
            state,
            release,
        } => Ok(json!({"session":pin,"run_id":run_id,"state":state,"release":release})),
        _ => bail!("unexpected native script receipt"),
    }
}

pub(crate) fn execute(name: &str, args: &Value) -> Result<Value> {
    match args["provider"].as_str() {
        Some("builtin") => builtin(name, args),
        Some("yomori") if name == "script_tasks" && args["action"] == "inventory" => {
            fields(args, &["channel_id", "day", "rule", "expected_revision"])?;
            crate::bridges::yomori::inventory(args)
        }
        _ => bail!("unsupported or missing script provider"),
    }
}
