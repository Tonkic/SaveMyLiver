//! Choose the requested inventory, not a backend. Registered-only queries stay offline.
use super::ports::Inventory;
use anyhow::Result;
use serde_json::Value;

pub(super) fn list(source: &impl Inventory, args: &Value) -> Result<Value> {
    let scope = args["scope"].as_str().unwrap_or("all");
    if scope == "registered" {
        return source.registered();
    }
    let filtered = scope == "windows"
        || ["channel", "channel_id", "process_exe"]
            .iter()
            .any(|k| args.get(*k).is_some());
    let mut out = if filtered {
        source.windows(args)?
    } else {
        source.overview()?
    };
    if let Ok(registered) = source.registered() {
        out["registered_targets"] = registered["targets"].clone();
        out["registered_count"] = registered["count"].clone();
    }
    if args["include_yomori_tools"] == true {
        out["yomori_tools"] = source.tools()?;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    struct Offline;
    impl Inventory for Offline {
        fn overview(&self) -> Result<Value> {
            panic!("no fallback")
        }
        fn windows(&self, _: &Value) -> Result<Value> {
            anyhow::bail!("not connected")
        }
        fn registered(&self) -> Result<Value> {
            Ok(json!({"count":0,"targets":[]}))
        }
        fn tools(&self) -> Result<Value> {
            panic!("no controller discovery")
        }
    }
    #[test]
    fn registered_and_failed_window_queries_never_open_other_sources() -> Result<()> {
        assert_eq!(
            list(
                &Offline,
                &json!({"scope":"registered","include_yomori_tools":true})
            )?["count"],
            0
        );
        assert!(list(&Offline, &json!({"channel_id":"demo"})).is_err());
        Ok(())
    }
}
