//! Check one snapshot. Observation, patrol preflight and input are not interchangeable.
use crate::{
    frames,
    queue::{self, Access},
};
use anyhow::{Context, Result, ensure};
use serde_json::Value;

pub(super) fn check_channel(status: &Value, ch: &str, access: Access) -> Result<()> {
    frames::check_gpu_channel(status, ch)?;
    if access == Access::Observe {
        return Ok(());
    }
    let global = &status["queue"];
    let other_owner = global["channelId"]
        .as_str()
        .filter(|id| !id.is_empty() && *id != ch);
    if let Some(owner) = other_owner {
        let rows = status["channels"].as_array().context("missing channels")?;
        ensure!(
            queue::token(owner) && rows.iter().filter(|r| r["id"] == owner).count() == 1,
            "unknown queue owner"
        );
    }
    ensure!(
        access.permits(
            status["controlAllowed"] == true,
            queue::queue_state(global),
            queue::channel_queue(status, ch),
            other_owner.is_some()
        ),
        "queue busy or control unavailable"
    );
    Ok(())
}

#[test]
fn channel_input_never_guesses_ownership_from_a_task_name() {
    use serde_json::json;
    let access = Access::Input {
        allow_parallel: true,
    };
    let mut status = json!({"controlAllowed":true,"channels":[{"id":"one","state":"Connected","agentOnline":true,
        "mcpReady":true,"clientMode":"direct_gpu"},{"id":"two"}]});
    assert!(check_channel(&status, "one", Access::Observe).is_ok());
    assert!(check_channel(&status, "one", access).is_err());
    status["queue"] = json!({"isRunning":false,"hasAbnormal":false});
    assert!(check_channel(&status, "one", access).is_ok());
    status["queue"] =
        json!({"isRunning":true,"hasAbnormal":false,"currentTask":"demo","channelId":"two"});
    assert!(check_channel(&status, "one", access).is_err());
    status["channels"][0]["queue"] = json!({"isRunning":false,"hasAbnormal":false});
    assert!(check_channel(&status, "one", access).is_ok());
    assert!(
        check_channel(
            &status,
            "one",
            Access::Input {
                allow_parallel: false
            }
        )
        .is_err()
    );
    for id in ["one", "two"] {
        let mut duplicate = status.clone();
        duplicate["channels"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id":id}));
        assert!(check_channel(&duplicate, "one", access).is_err());
    }
    for owner in [
        json!("one"),
        json!("missing"),
        json!(""),
        Value::Null,
        json!(1),
    ] {
        status["queue"]["channelId"] = owner;
        assert!(check_channel(&status, "one", access).is_err());
    }
    status["queue"]["channelId"] = json!("two");
    status["channels"][0]["queue"]["isRunning"] = json!(true);
    assert!(check_channel(&status, "one", access).is_err());
    status["controlAllowed"] = json!(false);
    assert!(check_channel(&status, "one", Access::Observe).is_ok());
    assert!(check_channel(&status, "one", Access::PatrolPreflight).is_err());
}
