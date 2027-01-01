//! Query bindings. One lazy controller per request, never opened for the local registry.
use super::super::ports::{HandoffEvidence, Inventory, Knowledge, PackReader};
use super::Runtime;
use crate::{
    admin,
    bundle::Bundle,
    guides,
    local_paths::{self, access},
    monitor, plugins, repair, web, window,
    yomori::Local,
};
use anyhow::Result;
use serde_json::Value;
use std::cell::OnceCell;

impl PackReader for Runtime {
    fn list(&self) -> Result<Value> {
        plugins::list()
    }
    fn installed(&self, id: &str) -> Result<Bundle> {
        plugins::get(id)
    }
    fn candidate(&self, pin: &Value) -> Result<Bundle> {
        repair::candidate(pin)
    }
    fn local_guide(&self, game: &str) -> Result<Value> {
        guides::get(game)
    }
}
impl Knowledge for Runtime {
    fn names(&self) -> Result<Vec<String>> {
        guides::names()
    }
    fn note(&self, game: &str) -> Result<Value> {
        guides::get(game)
    }
    fn save(&self, args: &Value) -> Result<Value> {
        guides::save(args)
    }
    fn search(&self, args: &Value) -> Result<Value> {
        web::run(args)
    }
}
#[derive(Default)]
pub(in crate::service) struct ControllerInventory(OnceCell<Local>);
impl ControllerInventory {
    fn api(&self) -> Result<&Local> {
        if let Some(api) = self.0.get() {
            return Ok(api);
        }
        let api = Local::new()?;
        Ok(self.0.get_or_init(|| api))
    }
}
impl Inventory for ControllerInventory {
    fn overview(&self) -> Result<Value> {
        let api = self.api()?;
        access::is_full_access()?;
        api.targets_overview()
    }
    fn windows(&self, args: &Value) -> Result<Value> {
        window::list_windows(self.api()?, args, access::is_full_access()?)
    }
    fn registered(&self) -> Result<Value> {
        admin::targets_list()
    }
    fn tools(&self) -> Result<Value> {
        Ok(self.api()?.list_tools()?["tools"].clone())
    }
}
impl HandoffEvidence for Runtime {
    fn resolve_alias(&self, args: &Value) -> Result<String> {
        let root = local_paths::home()?;
        let full = access::is_full_access_in(&root)?;
        Ok(window::resolve_target(&root, &Local::new()?, args, full)?.alias)
    }
    fn latest(&self, alias: &str) -> Result<Value> {
        repair::latest(alias)
    }
    fn cached(&self, run: &Value, frame: &Value, annotate: bool) -> Result<Value> {
        monitor::cached(run, frame, annotate)
    }
    fn live_image(&self, args: &Value) -> Result<Value> {
        window::run("event_handoff", args)
    }
}
