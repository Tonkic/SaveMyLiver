//! Capabilities used by the shared CLI/MCP application. No transport construction here.
use crate::bundle::Bundle;
use anyhow::Result;
use serde_json::Value;

pub(super) trait PackReader {
    fn list(&self) -> Result<Value>;
    fn installed(&self, id: &str) -> Result<Bundle>;
    fn candidate(&self, pin: &Value) -> Result<Bundle>;
    fn local_guide(&self, game: &str) -> Result<Value>;
}

pub(super) trait Knowledge {
    fn names(&self) -> Result<Vec<String>>;
    fn note(&self, game: &str) -> Result<Value>;
    fn save(&self, args: &Value) -> Result<Value>;
    fn search(&self, args: &Value) -> Result<Value>;
}

pub(super) trait Inventory {
    fn overview(&self) -> Result<Value>;
    fn windows(&self, args: &Value) -> Result<Value>;
    fn registered(&self) -> Result<Value>;
    fn tools(&self) -> Result<Value>;
}

pub(super) trait HandoffEvidence {
    fn resolve_alias(&self, args: &Value) -> Result<String>;
    fn latest(&self, alias: &str) -> Result<Value>;
    fn cached(&self, run: &Value, frame: &Value, annotate: bool) -> Result<Value>;
    fn live_image(&self, args: &Value) -> Result<Value>;
}
