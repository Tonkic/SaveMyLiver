//! Bind the application ports here, not in interruption or editing policies.
use super::{author, takeover};
use crate::{
    bundle::Bundle, local_paths::access, modules, packs, plugins, queue, scripts,
    window::checkpoint,
};
use anyhow::{Result, ensure};
use serde_json::Value;
use std::{fs, path::PathBuf};

pub(super) struct Runtime;
mod queries;
mod routes;
pub(super) use queries::ControllerInventory;
pub(super) use routes::execute;

impl crate::exploration::Source for Runtime {
    fn target(&self, args: &Value) -> Result<(crate::frames::Target, Value)> {
        crate::window::exploration_target(args)
    }
    fn base(&self, id: &str) -> Result<Bundle> {
        plugins::get(id)
    }
}
impl crate::exploration::Trial for Runtime {
    fn execute(&self, name: &str, args: &Value, program: modules::Program) -> Result<Value> {
        crate::window::run_program(name, args, program)
    }
}

impl takeover::Handoff for Runtime {
    fn script(&self, request: &Value) -> Result<Value> {
        scripts::run(request)
    }
    fn patrol(&self, request: &Value) -> Result<Value> {
        scripts::patrol::run(request, scripts::run)
    }
    fn inspect(&self, binding: &Value) -> Result<Value> {
        checkpoint::inspect(binding)
    }
    fn resume(&self, binding: &Value) -> Result<Value> {
        crate::window::resume(binding)
    }
}

pub(super) struct LocalDrafts(pub(super) PathBuf);

impl author::DraftStore for LocalDrafts {
    fn put(&self, bytes: &[u8], persist: bool) -> Result<String> {
        let id = plugins::hash(bytes);
        if persist {
            let dir = self.0.join("local/script-drafts");
            fs::create_dir_all(&dir)?;
            ensure!(packs::plain(&dir)?.is_dir(), "invalid draft store");
            ensure!(!self.0.join("STOP").try_exists()?, "stopped");
            plugins::atomic(&dir.join(format!("{id}.json")), bytes)?;
        }
        Ok(id)
    }
    fn get(&self, id: &str) -> Result<Vec<u8>> {
        ensure!(queue::token(id) && id.len() == 64, "invalid draft id");
        let dir = self.0.join("local/script-drafts");
        ensure!(packs::plain(&dir)?.is_dir(), "invalid draft store");
        let path = dir.join(format!("{id}.json"));
        let m = packs::plain(&path)?;
        ensure!(m.is_file() && m.len() < 1_048_576, "invalid draft");
        let bytes = fs::read(path)?;
        ensure!(plugins::hash(&bytes) == id, "draft changed");
        Ok(bytes)
    }
}

impl author::Scripts for Runtime {
    fn read(&self, id: &str) -> Result<Bundle> {
        plugins::get(id)
    }
    type Store = LocalDrafts;
    fn drafts(&self, write: bool) -> Result<Self::Store> {
        let root = packs::home()?;
        if write {
            access::require_full_access()?;
            ensure!(!root.join("STOP").try_exists()?, "stopped");
        }
        Ok(LocalDrafts(root))
    }
    fn replay(&self, bundle: &Bundle, frames: &Value) -> Result<Value> {
        modules::simulate(&bundle.program()?, frames)
    }
    fn install(&self, bundle: Bundle, base: &str) -> Result<Value> {
        self.drafts(true)?;
        plugins::install_reviewed(bundle, base)
    }
    fn program(&self, a: &Value, reviewed: Option<(&str, &str)>) -> Result<Value> {
        #[cfg(not(windows))]
        {
            let _ = (a, reviewed);
            anyhow::bail!("local program registration requires Windows")
        }
        #[cfg(windows)]
        {
            let store = crate::script_engine::Store::open()?;
            store.configure_program(a, reviewed, access::require_full_access)
        }
    }
    fn config(&self, a: &Value, reviewed: Option<&str>) -> Result<Value> {
        let id = queue::id(&a["task_id"])?;
        let base = queue::id(&a["expected_base"])?;
        #[cfg(not(windows))]
        {
            let _ = (id, base, reviewed);
            anyhow::bail!("builtin configuration proposals require Windows")
        }
        #[cfg(windows)]
        {
            let task = crate::script_engine::Store::open()?.config_variant(
                id,
                base,
                &a["changes"],
                reviewed,
            )?;
            Ok(
                serde_json::json!({"task_id":task.task_id,"digest":task.digest,"version":task.version,
                "saved":reviewed.is_some(),"installed":false,"requires_local_review":true,"input_authorized":false}),
            )
        }
    }
}

// Compatibility RPCs are a transport adapter, never an application fallback.
pub(super) fn controller(name: &str, args: &Value) -> Result<Value> {
    use crate::{local_paths::access, yomori::Local};
    use anyhow::Context;
    use serde_json::json;
    match name {
        "yomori_launch" => {
            crate::yomori::launch_controller(args.get("timeout_secs").and_then(Value::as_u64))
        }
        "script_tasks" => scripts::list_tasks(&Local::new()?, args),
        "game_connect" => crate::channel::connect(&Local::new()?, args),
        "yomori_call" => {
            access::require_full_access()?;
            let api = Local::new()?;
            let tool = args["tool"].as_str().context("tool required")?;
            let tool_args = args.get("arguments").cloned().unwrap_or_else(|| json!({}));
            let raw_transfer = tool.eq_ignore_ascii_case("yomori_tasks")
                && tool_args["action"].as_str().is_some_and(|op| {
                    matches!(
                        op.trim().to_ascii_lowercase().as_str(),
                        "review" | "handoff" | "continue" | "restart" | "skip" | "resume"
                    )
                });
            ensure!(
                !tool.eq_ignore_ascii_case("yomori_input") && !raw_transfer,
                "use game_input or script_run for guarded operations"
            );
            if tool == "yomori_tasks" && tool_args["action"] == "start" {
                scripts::patrol::guard_raw(&packs::home()?, &api, &tool_args)?;
            }
            api.raw_call(
                tool,
                tool_args,
                args.get("timeout_secs").and_then(Value::as_u64),
            )
        }
        _ => anyhow::bail!("unknown controller operation"),
    }
}
