//! Bind a previously validated route exactly once. Failure is not a request for another backend.
use super::super::routing::Route;
use crate::local_paths::access;
use anyhow::{Result, bail};
use serde_json::Value;

pub(in crate::service) fn execute(route: Route, name: &str, args: &Value) -> Result<Value> {
    match route {
        Route::Legacy => bail!("expected an explicit route"),
        Route::TrialReceipt => crate::exploration::trial::route(name, args)?
            .ok_or_else(|| anyhow::anyhow!("trial receipt unavailable; not dispatched")),
        Route::NativeStatus => crate::native_session::status(),
        Route::Installed => {
            #[cfg(windows)]
            let tasks: Vec<Value> = crate::script_engine::Store::open()?.list()?.into_iter()
                .map(|task| serde_json::json!({"task_id":task.task_id,"name":task.name,"version":task.version,"digest":task.digest}))
                .collect();
            #[cfg(not(windows))]
            let tasks: Vec<Value> = Vec::new();
            Ok(
                serde_json::json!({"provider":"builtin","inventory":"installed","supported":cfg!(windows),
                "tasks":tasks,"input_authorized":false,"session_verified":false}),
            )
        }
        Route::NativeWindows => crate::native_session::windows(args["process_exe"].as_str()),
        Route::Agent => {
            #[cfg(windows)]
            {
                let runtime = crate::native_session::discover_runtime()?;
                let mut result = serde_json::to_value(runtime)?;
                result["native_actions"] = super::super::routing::native_actions(
                    &result["available"],
                    access::is_full_access().unwrap_or(false),
                );
                result["input_authorized"] = Value::Bool(false);
                Ok(result)
            }
            #[cfg(not(windows))]
            bail!("unsupported: native agent requires Windows")
        }
        Route::Targets(pin) => {
            #[cfg(windows)]
            {
                let targets = crate::frames::native::targets(&pin)?;
                Ok(serde_json::json!({"session":pin,"targets":targets,"input_authorized":false}))
            }
            #[cfg(not(windows))]
            {
                let _ = pin;
                bail!("unsupported: native targets require Windows")
            }
        }
        Route::Multi => crate::multi_session::status(),
        Route::Plan(key) => {
            crate::multi_session::connection_plan(&key, args["confirm_connect"] == true)
        }
        Route::Frames => crate::frames::native::execute(name, args),
        Route::Window => {
            if name != "event_watch" {
                access::require_full_access()?;
            }
            crate::window::native::execute(name, args)
        }
        Route::Provider => crate::scripts::providers::execute(name, args),
    }
}
