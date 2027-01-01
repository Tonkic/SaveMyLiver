use crate::{local_paths::access, packs};
use serde_json::{Value, json};

const POLICY: &str = "双开关已开启：中断只交给当前 Agent，不请求用户审批。先查 admin_state 和新画面。普通对白不是未决输入。仅当脚本已释放且 dialogue_choice=goal_or_first 时，自选推进任务的对白，等价时选第一条可用项。只读错误可修正后重试。确认未派发、输入已释放且目标仍匹配后，可在原授权和预算内重试；已派发则核实结果，从未完成处继续。未决、释放不明或需新增授权时保留现场，跳过受阻项，仅继续不受影响的独立任务。STOP 立即停止，不清标记。";

fn interrupted(v: &Value) -> bool {
    v["route"] == "slow"
        || v["handoff"] == true
        || v["is_error"] == true
        || v["ok"] == false
        || v["status"] == "failed"
        || v["timeout"] == true
}

pub(super) fn annotate(mut v: Value) -> Value {
    if interrupted(&v) && v.is_object() && active() {
        v["agent_recovery"] = json!(POLICY);
    }
    v
}

fn active() -> bool {
    packs::home()
        .and_then(|root| access::agent_only_in(&root))
        .unwrap_or(false)
}

pub(super) fn failure(message: String) -> Value {
    error_content(message, active())
}

fn error_content(mut message: String, agent_only: bool) -> Value {
    if agent_only {
        message.push('\n');
        message.push_str(POLICY);
    }
    json!({"isError":true,"content":[{"type":"text","text":message}]})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switches_are_live_and_do_not_clear_stop_or_pending() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        for mode in ["standard", "full"] {
            access::configure_access_mode_in(root, mode)?;
            for on in [true, false] {
                std::fs::write(
                    root.join("local/compatibility.json"),
                    serde_json::to_vec(&on)?,
                )?;
                let expected = on && mode == "full";
                assert_eq!(access::agent_only_in(root)?, expected);
                let state = crate::admin::state_in(root, &json!({}), 23100)?;
                assert_eq!(state["agent_only"], expected);
                let choice = if expected { "goal_or_first" } else { "default" };
                assert_eq!(state["dialogue_choice"], choice);
            }
        }
        std::fs::remove_file(root.join("local/compatibility.json"))?;
        std::fs::write(root.join("STOP"), b"STOP")?;
        assert!(access::agent_only_in(root)?);
        let pending = crate::dispatch::input_pending_path(root, None);
        std::fs::create_dir_all(pending.parent().unwrap())?;
        std::fs::write(&pending, b"pending")?;
        let state = crate::admin::state_in(root, &json!({}), 23100)?;
        assert_eq!(state["markers"]["input_pending"], true);
        assert_eq!(state["dialogue_choice"], "stop");
        assert!(pending.exists());
        assert!(root.join("STOP").exists());
        std::fs::remove_file(root.join("STOP"))?;
        let state = crate::admin::state_in(root, &json!({}), 23100)?;
        assert_eq!(state["dialogue_choice"], "verify_delivery");
        assert!(pending.exists());
        std::fs::write(root.join("local/compatibility.json"), b"bad")?;
        assert!(access::agent_only_in(root).is_err());
        Ok(())
    }

    #[test]
    fn keep_error_evidence_and_distinguish_handoff_from_success() {
        let err = "completed=0; verify delivery and release: ambiguous or changed window";
        assert_eq!(error_content(err.into(), false)["content"][0]["text"], err);
        let response = error_content(err.into(), true);
        assert_eq!(response["isError"], true);
        let text = response["content"][0]["text"].as_str().unwrap();
        assert!(text.starts_with(err) && text.contains("不请求用户审批") && text.contains("STOP"));
        assert!(interrupted(&json!({"route":"slow"})));
        assert!(interrupted(&json!({"handoff":true,"input_released":null})));
        assert!(!interrupted(&json!({"handoff":false,"ok":true})));
    }
}
