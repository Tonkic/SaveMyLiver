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
        ("script_tasks", "list" | "status") => fields(args, &["session"])?,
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
    if matches!(action, "start" | "stop") {
        ensure!(
            args["confirm_input"] == true,
            "confirm_input: true required"
        );
        crate::repair::require_full_access()?;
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
        Request::TaskList => None,
        Request::Run { .. } => Some(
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
        Reply::Tasks(tasks) => Ok(json!({"session":pin,"tasks":tasks})),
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
        Some("automas") => {
            let action = args["action"].as_str().context("missing AUTO-MAS action")?;
            let run = match (name, action) {
                ("script_tasks", "capabilities" | "scripts" | "queues")
                | ("script_tasks" | "script_run" | "script_patrol", "snapshot") => {
                    fields(args, &[])?;
                    None
                }
                ("script_run" | "script_patrol", "status") => {
                    fields(args, &["run_id"])?;
                    Some(args["run_id"].as_str().context("missing run_id")?)
                }
                _ => bail!("unsupported AUTO-MAS action; read-only provider"),
            };
            let root = crate::local_paths::home()?;
            let port = crate::migration::automas_port(&root)?
                .context("AUTO-MAS is not explicitly configured")?;
            crate::bridges::automas::query(port, action, run)
        }
        _ => bail!("explicit script provider required"),
    }
}
