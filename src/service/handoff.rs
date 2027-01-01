//! Inspect an interrupted run. A request for cached evidence must never open a live frame.
use super::ports::HandoffEvidence;
use crate::queue;
use anyhow::{Result, ensure};
use serde_json::{Value, json};

pub(super) fn inspect(source: &impl HandoffEvidence, args: &Value) -> Result<Value> {
    if let Some(hash) = args.get("if_changed_since") {
        ensure!(queue::digest(hash), "invalid image digest");
    }
    let picture = args["include_image"] == true;
    let image_options = args.get("region").is_some() || args.get("if_changed_since").is_some();
    if args.get("frame").is_some() {
        ensure!(
            picture && !image_options,
            "historical frame requires include_image without crop or digest"
        );
    } else {
        ensure!(
            args.get("run_id").is_none() && args.get("auto_annotate").is_none(),
            "historical frame required"
        );
        ensure!(
            picture || !image_options,
            "include_image required for image parameters"
        );
    }
    let alias = if let Some(t) = args.get("target") {
        queue::id(t)?.to_owned()
    } else {
        source.resolve_alias(args)?
    };
    if let Some(frame) = args.get("frame") {
        let run = source.latest(&alias)?;
        ensure!(
            args["run_id"].is_string() && args["run_id"] == run["id"],
            "run changed"
        );
        return source.cached(&run, frame, args["auto_annotate"] == true);
    }
    let mut out = if picture {
        source.live_image(args)?
    } else {
        json!({"input_authorized":false})
    };
    out["run"] = source.latest(&alias)?;
    Ok(out)
}

#[test]
fn stale_or_unavailable_cache_never_captures_live() -> Result<()> {
    struct Historical;
    impl HandoffEvidence for Historical {
        fn resolve_alias(&self, _: &Value) -> Result<String> {
            panic!("explicit alias")
        }
        fn latest(&self, _: &str) -> Result<Value> {
            Ok(json!({"id":"current"}))
        }
        fn cached(&self, _: &Value, _: &Value, _: bool) -> Result<Value> {
            anyhow::bail!("expired")
        }
        fn live_image(&self, _: &Value) -> Result<Value> {
            panic!("no fallback")
        }
    }
    let mut args = json!({"frame":1,"target":"game","run_id":"old","include_image":true});
    assert_eq!(
        inspect(&Historical, &args).unwrap_err().to_string(),
        "run changed"
    );
    args["run_id"] = json!("current");
    assert_eq!(
        inspect(&Historical, &args).unwrap_err().to_string(),
        "expired"
    );
    assert_eq!(
        inspect(&Historical, &json!({"target":"game"}))?["input_authorized"],
        false
    );
    Ok(())
}
