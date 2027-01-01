//! Only the pinned executor can surrender or regain control. No second queue.
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};

pub(super) trait Handoff {
    fn script(&self, request: &Value) -> Result<Value>;
    fn patrol(&self, request: &Value) -> Result<Value>;
    fn inspect(&self, binding: &Value) -> Result<Value>;
    fn resume(&self, binding: &Value) -> Result<Value>;
}

fn only(a: &Value, extra: &[&str]) -> Result<()> {
    ensure!(
        a.as_object()
            .context("expected request")?
            .keys()
            .all(|k| { matches!(k.as_str(), "kind" | "action") || extra.contains(&k.as_str()) }),
        "wrong fields for this handoff"
    );
    Ok(())
}

pub(super) fn run(port: &impl Handoff, mut a: Value) -> Result<Value> {
    let action = a["action"].as_str().context("action required")?.to_owned();
    if action == "help" {
        ensure!(
            a.as_object().is_some_and(|o| o.len() == 1),
            "help takes no options"
        );
        return Ok(json!({"offline":true,"input_authorized":false,
            "script":"Yomori: inspect(channel_id,batch_id,run_id); request or review also needs task, task_digest, confirm_input. Wait for handoff, verify exit, release and window. Return with continue or skip, never restart.",
            "event":"Use the returned binding (target,run_id,pack,digest) in this MCP process: inspect, verify outcome and new live frames, then continue once. Never supply a cursor or replay input.",
            "return":"continue/skip require confirm_resolved, confirm_released and confirm_input. Unknown receipt: inspect only. STOP: stop.",
            "patrol":"Existing observer: inspect or wait, request marks blocked only, resolve closes a verified interruption. No resubmission. Use script_patrol for setup and explicitly reviewed retries."}));
    }
    let returning = matches!(action.as_str(), "continue" | "skip" | "resolve");
    if returning {
        ensure!(
            a["confirm_resolved"] == true
                && a["confirm_released"] == true
                && a["confirm_input"] == true,
            "verify outcome, release and input authority before returning"
        );
    }
    let kind = a
        .as_object_mut()
        .context("expected request")?
        .remove("kind")
        .context("kind required")?;
    match (kind.as_str(), action.as_str()) {
        (Some("event"), "inspect" | "continue") => {
            if returning {
                only(
                    &a,
                    &[
                        "target",
                        "run_id",
                        "pack",
                        "digest",
                        "confirm_input",
                        "confirm_released",
                        "confirm_resolved",
                    ],
                )?;
                port.resume(&a)
            } else {
                only(&a, &["target", "run_id", "pack", "digest"])?;
                port.inspect(&a)
            }
        }
        (Some("script"), "inspect" | "wait" | "request" | "review" | "continue" | "skip") => {
            let op = match action.as_str() {
                "inspect" => "run",
                "wait" => "wait_events",
                "request" => "handoff",
                other => other,
            };
            for field in ["channel_id", "batch_id", "run_id"] {
                crate::queue::id(&a[field])?;
            }
            if returning {
                only(
                    &a,
                    &[
                        "channel_id",
                        "batch_id",
                        "run_id",
                        "task",
                        "confirm_input",
                        "confirm_released",
                        "confirm_resolved",
                    ],
                )?;
                a.as_object_mut().unwrap().remove("confirm_resolved");
            } else if matches!(op, "handoff" | "review") {
                only(
                    &a,
                    &[
                        "channel_id",
                        "batch_id",
                        "run_id",
                        "task",
                        "task_digest",
                        "confirm_input",
                    ],
                )?;
                ensure!(
                    a["confirm_input"] == true && crate::queue::digest(&a["task_digest"]),
                    "reviewed task required"
                );
            } else {
                only(
                    &a,
                    &[
                        "channel_id",
                        "batch_id",
                        "run_id",
                        "after_seq",
                        "detail",
                        "timeout_ms",
                    ],
                )?;
            }
            a["action"] = json!(op);
            port.script(&a)
        }
        (Some("patrol"), "inspect" | "wait" | "request" | "resolve") => {
            match action.as_str() {
                "inspect" => {
                    only(&a, &["channel_id"])?;
                    a["action"] = json!("status");
                }
                "wait" => only(&a, &["channel_id", "timeout_secs"])?,
                "request" => {
                    only(&a, &["channel_id", "task", "run_id", "confirm_input"])?;
                    a["action"] = json!("block");
                }
                _ => only(
                    &a,
                    &[
                        "channel_id",
                        "task",
                        "run_id",
                        "confirm_input",
                        "confirm_released",
                        "confirm_resolved",
                        "verified_success",
                    ],
                )?,
            }
            port.patrol(&a)
        }
        _ => bail!("unsupported handoff; never substitute another provider or restart"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Echo;
    impl Handoff for Echo {
        fn script(&self, a: &Value) -> Result<Value> {
            Ok(a.clone())
        }
        fn patrol(&self, a: &Value) -> Result<Value> {
            Ok(a.clone())
        }
        fn inspect(&self, a: &Value) -> Result<Value> {
            Ok(a.clone())
        }
        fn resume(&self, a: &Value) -> Result<Value> {
            Ok(a.clone())
        }
    }
    #[test]
    fn return_cannot_restart_change_owner_or_inject_a_cursor() -> Result<()> {
        let mut a = json!({"kind":"script","action":"continue","channel_id":"a","task":"t","batch_id":"b","run_id":"r","confirm_input":true,"confirm_released":true});
        assert!(run(&Echo, a.clone()).is_err());
        a["confirm_resolved"] = json!(true);
        let req = run(&Echo, a.clone())?;
        assert_eq!(req["action"], "continue");
        assert!(req.get("confirm_resolved").is_none());
        for op in ["restart", "start", "resume", "inspect"] {
            a["action"] = json!(op);
            assert!(run(&Echo, a.clone()).is_err());
        }
        a["action"] = json!("continue");
        a["kind"] = json!("event");
        assert!(run(&Echo, a).is_err());
        assert!(
            run(
                &Echo,
                json!({"action":"inspect","kind":"event","cursor":{}})
            )
            .is_err()
        );
        assert_eq!(
            run(&Echo, json!({"kind":"patrol","action":"inspect"}))?["action"],
            "status"
        );
        Ok(())
    }
}
