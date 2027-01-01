//! Bind the application ports here, not in interruption or editing policies.
use super::{author, takeover};
use crate::{bundle::Bundle, modules, packs, plugins, queue, repair, scripts, window::checkpoint};
use anyhow::{Result, ensure};
use serde_json::Value;
use std::{fs, path::PathBuf};

pub(super) struct Runtime;

impl takeover::Handoff for Runtime {
    fn script(&self, request: &Value) -> Result<Value> {
        scripts::run(request)
    }
    fn patrol(&self, request: &Value) -> Result<Value> {
        scripts::patrol::run(request)
    }
    fn inspect(&self, binding: &Value) -> Result<Value> {
        checkpoint::inspect(binding)
    }
    fn resume(&self, binding: &Value) -> Result<Value> {
        checkpoint::resume(binding)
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
            repair::require_full_access()?;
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
