//! Only the controller adapter knows the registry location, protocol and connection command.
use super::{Connection, Inventory};
use crate::{
    channel,
    targets::{self, StoredTarget},
    yomori::{Backend, Local},
};
use anyhow::Result;
use serde_json::{Value, json};
use std::path::Path;

impl Inventory for Local {
    fn status(&self) -> Result<Value> {
        self.call("yomori_status", json!({"log_lines":0}))
    }
    fn registration(&self, root: &Path, alias: &str) -> Result<Option<StoredTarget>> {
        targets::registered(root, self.port, alias)
    }
    fn supports_windows(&self) -> Result<bool> {
        Ok(self.protocol()?.window_v2)
    }
    fn list(&self, ch: &str, exe: Option<&str>) -> Result<Value> {
        self.windows(ch, exe)
    }
}

impl Connection for Local {
    fn prepare(&self, ch: &str, full: bool) -> Result<()> {
        channel::prepare_mode(self, ch, full)
    }
}
