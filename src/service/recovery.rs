use crate::{packs, repair};
use serde_json::{Value, json};

const POLICY: &str = "双开关已开启：中断只交给当前 Agent，不请求用户审批。先查状态和新画面。只读错误可修正后重试；do not retry 禁止重放原操作，不禁止重新规划。确认未送达、输入已释放且目标仍匹配后，才可在原授权和预算内有限重试；已送达从下一步继续。未决、释放不明或需新增授权时保留现场，跳过受阻项，仅继续不受影响的独立任务。STOP 立即停止，不清标记。";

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
        .and_then(|root| repair::agent_only_in(&root))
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
            repair::configure_access_mode_in(root, mode)?;
            for on in [true, false] {
                std::fs::write(
                    root.join("local/compatibility.json"),
                    serde_json::to_vec(&on)?,
                )?;
                let expected = on && mode == "full";
                assert_eq!(repair::agent_only_in(root)?, expected);
                let state = crate::admin::state_in(root, &json!({}), 23100)?;
                assert_eq!(state["agent_only"], expected);
            }
        }
        std::fs::remove_file(root.join("local/compatibility.json"))?;
        std::fs::write(root.join("STOP"), b"STOP")?;
        assert!(repair::agent_only_in(root)?);
        let pending = crate::dispatch::input_pending_path(root, None);
        std::fs::create_dir_all(pending.parent().unwrap())?;
        std::fs::write(&pending, b"pending")?;
        let state = crate::admin::state_in(root, &json!({}), 23100)?;
        assert_eq!(state["markers"]["input_pending"], true);
        assert!(pending.exists());
        assert!(root.join("STOP").exists());
        std::fs::write(root.join("local/compatibility.json"), b"bad")?;
        assert!(repair::agent_only_in(root).is_err());
        Ok(())
    }

    #[test]
    fn keep_error_evidence_and_distinguish_handoff_from_success() {
        let err = "completed=0; do not retry: ambiguous or changed window";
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
