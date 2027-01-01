//! Inspect one channel's marker under its dispatch lock. Never infer release
//! from an idle queue, a missing ledger entry, or an empty legacy file.
use super::*;
use crate::{
    dispatch,
    queue::QueueState,
    yomori::receipts::{self, Delivery},
};

fn fingerprint(ch: &str, path: &Path) -> Result<(String, Vec<u8>)> {
    let meta = packs::plain(path)?;
    ensure!(meta.is_file() && meta.len() <= 4096, "invalid input marker");
    let bytes = fs::read(path)?;
    let stamp = format!(
        "{ch}:{:?}:{:?}:{}",
        meta.created().ok(),
        meta.modified()?,
        plugins::hash(&bytes)
    );
    Ok((plugins::hash(stamp.as_bytes()), bytes))
}

fn ready(root: &Path, api: &impl Backend, ch: &str) -> Result<()> {
    let status = api.call("yomori_status", json!({"log_lines":0}))?;
    let rows = status["channels"]
        .as_array()
        .context("missing channel list")?;
    ensure!(
        status["controlAllowed"] == true
            && queue::queue_state(&status["queue"]) == QueueState::Idle
            && status["queue"]["channelId"]
                .as_str()
                .is_none_or(str::is_empty)
            && queue::channel_queue(&status, ch).is_none_or(|q| q == QueueState::Idle)
            && rows.iter().all(|r| r["queue"].is_null()
                || queue::id(&r["id"])
                    .is_ok_and(|id| queue::channel_queue(&status, id) == Some(QueueState::Idle)))
            && rows.iter().any(|r| r["id"] == ch
                && r["state"] == "Connected"
                && r["agentOnline"] == true
                && r["mcpReady"] == true),
        "verify connected channel and idle queue first"
    );
    ensure!(
        !dispatch::patrol_path(root, ch).try_exists()?,
        "check unresolved patrol before resolving input"
    );
    dispatch::require_daily_settled(root)?;
    dispatch::require_update_settled(root)?;
    ensure!(
        !root.join("STOP").try_exists()?
            && !dispatch::input_pending_path(root, None).try_exists()?,
        "stop or global pending marker"
    );
    Ok(())
}

pub(super) fn run(root: &Path, api: &impl Backend, args: &Value) -> Result<Value> {
    let action = args["action"].as_str().context("missing recovery action")?;
    let resolve = action == "input_resolve";
    let lookup = action == "input_request";
    ensure!(
        resolve || lookup || action == "input_status",
        "invalid recovery action"
    );
    ensure!(
        args.as_object()
            .context("invalid input request")?
            .keys()
            .all(|k| match k.as_str() {
                "channel_id" | "action" => true,
                "request_id" => lookup,
                "digest" | "confirm_resolved" | "confirm_released" | "confirm_manual" => resolve,
                _ => false,
            }),
        "do not mix input recovery and other admin operations"
    );
    let ch = queue::id(&args["channel_id"])?;
    ensure!(ch.len() <= 64, "unsupported channel key");
    if lookup {
        let r = receipts::query(api, ch, queue::id(&args["request_id"])?)?;
        return Ok(
            json!({"channel_id":ch,"receipt":receipts::summary(&r),"dispatched_by_query":false}),
        );
    }
    if resolve {
        ensure!(
            access::is_full_access_in(root)?
                && args["confirm_resolved"] == true
                && args["confirm_released"] == true
                && queue::digest(&args["digest"]),
            "full mode, marker digest and explicit verification required"
        );
    }
    let _global = dispatch::dispatch_lock_for(root, None)?;
    let _lane = dispatch::dispatch_lock_for(root, Some(ch))?;
    let path = dispatch::input_pending_path(root, Some(ch));
    let global = dispatch::input_pending_path(root, None).try_exists()?;
    if !path.try_exists()? {
        ensure!(!resolve, "no matching channel marker");
        return Ok(
            json!({"channel_id":ch,"pending":false,"global_pending":global,"retry_safe":false}),
        );
    }
    let (digest, bytes) = fingerprint(ch, &path)?;
    ensure!(
        !resolve || args["digest"] == digest,
        "input marker changed; inspect again"
    );
    let mut out = json!({"channel_id":ch,"pending":true,"global_pending":global,"digest":digest,"retry_safe":false,"delivery":"unknown","release_verified":false,"next":"manual_review"});
    let mut manual = bytes.is_empty();
    let mut proven = false;
    if manual {
        out["legacy"] = json!(true);
    } else {
        let marker: Value =
            serde_json::from_slice(&bytes).context("invalid input record; leave it intact")?;
        if marker["format"] == 2 {
            ensure!(
                marker["channel_id"] == ch
                    && marker["created_at"].is_u64()
                    && marker["operation_id"]
                        .as_str()
                        .is_some_and(receipts::request_id)
                    && marker.get("request_id").is_none(),
                "invalid local input record; leave it intact"
            );
            match marker["kind"].as_str() {
                Some("script_start") => (),
                Some("daily_start") => {
                    let tasks = marker["task_ids"]
                        .as_array()
                        .context("missing daily task ids")?;
                    ensure!(
                        (1..=16).contains(&tasks.len())
                            && tasks.iter().all(|id| queue::id(id).is_ok()),
                        "invalid daily tasks"
                    );
                    out["task_ids"] = marker["task_ids"].clone();
                }
                Some("lease") => {
                    let generation = &marker["session_generation"];
                    if generation.is_u64() || generation.as_str().is_some_and(queue::token) {
                        out["session_generation"] = generation.clone();
                    }
                }
                Some("stateless" | "post_dispatch") => (),
                _ => bail!("unknown input record; leave it intact"),
            }
            for field in ["kind", "operation_id", "created_at"] {
                out[field] = marker[field].clone();
            }
            manual = true;
        } else {
            let cost = marker["cost"]
                .as_u64()
                .filter(|n| (1..=2).contains(n))
                .context("invalid input cost")?;
            ensure!(
                marker["format"] == 1 && marker["channel_id"] == ch,
                "marker scope mismatch"
            );
            let id = queue::id(&marker["request_id"])?;
            ensure!(receipts::request_id(id), "invalid stored request");
            out["request_id"] = json!(id);
            out["kind"] = json!("command");
            if marker["created_at"].is_u64() {
                out["created_at"] = marker["created_at"].clone();
            }
            match receipts::query(api, ch, id) {
                Ok(r) => {
                    let kind = receipts::classify(&r, id, cost, false);
                    proven = kind != Delivery::Unknown;
                    manual = r["state"] == "unknown"
                        && r["delivery"] == "unknown"
                        && r["release_verified"] == false;
                    out["receipt"] = receipts::summary(&r);
                    out["next"] = json!(if proven {
                        "verify_effect_then_resolve"
                    } else if manual {
                        "manual_review"
                    } else {
                        "keep_pending"
                    });
                    if proven {
                        out["release_verified"] = json!(true);
                        out["delivery"] = r["delivery"].clone();
                    }
                }
                Err(_) => {
                    out["next"] = json!("query_unavailable");
                }
            }
        }
    }
    if resolve {
        ensure!(
            proven || (manual && args["confirm_manual"] == true),
            "unresolved receipt; do not replay"
        );
        ready(root, api, ch)?;
        ensure!(fingerprint(ch, &path)?.0 == digest, "input marker changed");
        fs::remove_file(path)?;
        out["pending"] = json!(false);
        out["resolution"] = json!(if proven { "receipt" } else { "manual" });
        out["next"] = json!("recheck_window_and_queue");
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    const ID: &str = "1234567890abcdef1234567890abcdef";
    struct Mock(Value);
    impl Backend for Mock {
        fn call(&self, name: &str, args: Value) -> Result<Value> {
            assert_eq!(name, "yomori_status");
            if args["view"] == "input_request" {
                assert_eq!(args["request_id"], ID);
                assert_eq!(args["channel"], "a");
                return Ok(self.0.clone());
            }
            Ok(
                json!({"controlAllowed":true,"queue":{"isRunning":false,"hasAbnormal":false},"channels":[{"id":"a","state":"Connected","agentOnline":true,"mcpReady":true}]}),
            )
        }
    }
    #[test]
    fn daily_start_is_not_a_keyboard_request_or_a_success_receipt() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path();
        let path = dispatch::input_pending_path(root, Some("a"));
        fs::create_dir_all(path.parent().unwrap())?;
        let record = json!({"format":2,"kind":"daily_start","channel_id":"a","operation_id":ID,"created_at":123,"task_ids":["task1"]});
        fs::write(&path, record.to_string())?;
        let api = Mock(Value::Null);
        let read = json!({"action":"input_status","channel_id":"a"});
        let info = run(root, &api, &read)?;
        assert_eq!(info["kind"], "daily_start");
        assert_eq!(info["operation_id"], ID);
        assert_eq!(info["task_ids"], record["task_ids"]);
        assert!(info.get("request_id").is_none());
        assert_eq!(info["delivery"], "unknown");
        assert_eq!(info["release_verified"], false);
        assert_eq!(info["retry_safe"], false);
        assert_eq!(fs::read_to_string(&path)?, record.to_string());
        let script = json!({"format":2,"kind":"script_start","channel_id":"a","operation_id":ID,"created_at":123});
        fs::write(&path, script.to_string())?;
        let info = run(root, &api, &read)?;
        assert_eq!(info["kind"], "script_start");
        assert!(info.get("request_id").is_none());
        assert_eq!(info["retry_safe"], false);
        Ok(())
    }
    #[test]
    fn recovery_is_scoped_and_bound_to_current_record() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path();
        access::configure_access_mode_in(root, "full")?;
        let a = dispatch::input_pending_path(root, Some("a"));
        let b = dispatch::input_pending_path(root, Some("b"));
        fs::create_dir_all(a.parent().unwrap())?;
        fs::write(&a, [])?;
        fs::write(&b, [])?;
        let global = dispatch::input_pending_path(root, None);
        fs::write(&global, [])?;
        let after = state_in(root, &json!({"clear":["input_pending"]}), 23100)?;
        assert_eq!(after["markers"]["input_pending"], true);
        assert!(a.exists() && b.exists() && !global.exists());
        let read = json!({"action":"input_status","channel_id":"a"});
        let api = Mock(json!({"request_id":ID,"state":"pending"}));
        let old = run(root, &api, &read)?;
        let mut confirm = json!({"action":"input_resolve","channel_id":"a","digest":old["digest"],"confirm_resolved":true,"confirm_released":true});
        assert!(run(root, &api, &confirm).is_err());
        confirm["confirm_manual"] = json!(true);
        fs::write(
            &a,
            json!({"format":1,"channel_id":"a","request_id":ID,"cost":1}).to_string(),
        )?;
        assert!(run(root, &api, &confirm).is_err());
        confirm["digest"] = run(root, &api, &read)?["digest"].clone();
        assert!(run(root, &api, &confirm).is_err());
        let ok = Mock(
            json!({"request_id":ID,"delivery":"dispatched","success":true,"dispatch_attempted":true,"released":true,"release_verified":true,"retry_safe":false,"held":0,"dispatched":1,"results":[{"index":0,"status":"succeeded"}]}),
        );
        fs::write(root.join("STOP"), [])?;
        assert!(run(root, &ok, &confirm).is_err());
        fs::remove_file(root.join("STOP"))?;
        assert_eq!(run(root, &ok, &confirm)?["resolution"], "receipt");
        assert!(!a.exists() && b.exists());
        fs::write(&a, [])?;
        confirm["digest"] = run(root, &api, &read)?["digest"].clone();
        let manual = run(root, &api, &confirm)?;
        assert_eq!(manual["delivery"], "unknown");
        assert_eq!(manual["release_verified"], false);
        assert!(!a.exists() && b.exists());
        Ok(())
    }
}
