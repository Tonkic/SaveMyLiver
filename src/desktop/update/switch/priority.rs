//! A manual update may offer to stop one identified lane. A stop request is
//! never itself permission to install. Recheck the original attempt and release.
use super::*;
use crate::yomori::{
    Backend,
    runs::{self, Binding},
};

#[derive(Debug, Clone)]
pub(super) struct Busy {
    binding: Binding,
    label: String,
}
impl std::fmt::Display for Busy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} 正在运行", self.label)
    }
}
impl std::error::Error for Busy {}

fn candidate(api: &impl Backend, status: &Value) -> Result<Busy> {
    let mut found = None;
    let rows = status["channels"].as_array().context("无法确认分身")?;
    for row in rows
        .iter()
        .filter(|r| r["state"] == "Connected" && r["agentOnline"] == true && r["mcpReady"] == true)
    {
        let ch = crate::queue::id(&row["id"])?;
        let r = runs::snapshot(api, ch, &json!({}), false)
            .context("分身运行状态不明，请在监控中核对")?;
        if r["terminal"] == true {
            continue;
        }
        ensure!(found.is_none(), "多个分身正在运行，请在监控中分别停止");
        let binding = Binding::parse(
            ch,
            &json!({"task":r["currentTaskId"],"run_id":r["currentRunId"],"batch_id":r["batchId"]}),
        )?;
        runs::check_busy(status, &binding)?;
        ensure!(
            r["state"] == "running"
                && r["taskState"] == "running"
                && r["kind"] == "script"
                && r["inputOwner"] == "script"
                && r["gap"] == false
                && r["runId"] == binding.run,
            "无法确认当前脚本"
        );
        let label = format!(
            "{} · {}",
            row["name"].as_str().unwrap_or(ch),
            r["currentTask"].as_str().unwrap_or(&binding.task)
        );
        found = Some(Busy {
            binding,
            label: label.chars().filter(|c| !c.is_control()).take(72).collect(),
        });
    }
    found.context("请在监控中核实正在运行的任务")
}

pub(super) fn offer(reply: &Value) -> Result<Busy> {
    ensure!(
        reply["is_error"] == false && reply["structured"]["queue"]["isRunning"] == true,
        "队列状态不明"
    );
    let api = Local::new()?;
    let p = api.protocol()?;
    ensure!(
        p.run_status && p.wait_events && p.tasks_stop_script_only,
        "请在监控中停止任务"
    );
    candidate(&api, &reply["structured"])
}

fn released(b: &Binding, r: &Value) -> bool {
    r["channelId"] == b.channel
        && r["batchId"] == b.batch
        && r["runId"] == b.run
        && r["currentRunId"] == b.run
        && r["currentTaskId"] == b.task
        && r["terminal"] == true
        && r["gap"] == false
        && r["scriptExited"] == true
        && r["inputReleased"] == true
}

impl Busy {
    pub(super) fn stop(self) -> Result<()> {
        let api = Local::new()?;
        let b = self.binding;
        let root = install_dir()?;
        crate::dispatch::require_update_settled(&root)?;
        let protocol = api.protocol()?;
        ensure!(
            protocol.run_status && protocol.wait_events && protocol.tasks_stop_script_only,
            "主控能力已变化，未停止"
        );
        let status = api.call("yomori_status", json!({"log_lines":0}))?;
        ensure!(
            candidate(&api, &status)?.binding == b,
            "任务已变化，未发送停止请求"
        );
        b.verify(&api, true).context("当前任务已变化，未停止")?;
        let reply = api
            .call(
                "yomori_tasks",
                json!({"action":"stop","channel":b.channel,"stop_script_only":true}),
            )
            .context("停止结果待核对，请查看监控")?;
        ensure!(
            reply["requested"] == true
                && reply["stopped"] == true
                && reply["confirmed"] == false
                && reply["ok"] != false
                && reply["success"] != false
                && reply["stopScriptOnly"] == true
                && reply["channelId"] == b.channel
                && reply["batchId"] == b.batch
                && reply["error"].is_null(),
            "停止回执不明，请查看监控"
        );
        let mut query = json!({"batch_id":b.batch,"run_id":b.run,"timeout_ms":1500});
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(18) {
            let r = runs::snapshot(&api, &b.channel, &query, true)
                .context("无法核实脚本退出，请查看监控")?;
            if released(&b, &r) {
                return Ok(());
            }
            ensure!(
                r["terminal"] == false
                    && r["gap"] == false
                    && r["currentRunId"] == b.run
                    && r["endedAt"].is_null(),
                "未确认原脚本退出和输入释放，请查看监控"
            );
            query["after_seq"] = r["next_seq"].clone();
        }
        anyhow::bail!("仍在等待脚本退出，请查看监控")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn offer_never_guesses_between_lanes() {
        struct Fake;
        impl Backend for Fake {
            fn call(&self, name: &str, args: Value) -> Result<Value> {
                assert_eq!(name, "yomori_status");
                assert_eq!(args["view"], "run");
                let id = "a".repeat(32);
                Ok(
                    json!({"channelId":args["channel"],"batchId":"012345abcdef","runId":id,"currentRunId":id,"currentTaskId":"task","terminal":false,"state":"running","taskState":"running","inputOwner":"script","kind":"script","next_seq":1,"gap":false}),
                )
            }
        }
        let mut status = json!({"queue":{"isRunning":true,"hasAbnormal":false},"controlAllowed":true,"channels":[{"id":"one","state":"Connected","agentOnline":true,"mcpReady":true}]});
        assert_eq!(candidate(&Fake, &status).unwrap().binding.channel, "one");
        status["channels"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id":"two","state":"Connected","agentOnline":true,"mcpReady":true}));
        assert!(candidate(&Fake, &status).is_err());
    }

    #[test]
    fn request_or_other_attempt_cannot_authorize_install() {
        let b = Binding {
            channel: "a".into(),
            batch: "012345abcdef".into(),
            run: "a".repeat(32),
            task: "task".into(),
        };
        let r = json!({"channelId":"a","batchId":b.batch,"runId":b.run,"currentRunId":b.run,"currentTaskId":"task","terminal":true,"scriptExited":true,"inputReleased":true,"gap":false});
        assert!(released(&b, &r));
        assert!(!released(&b, &json!({"requested":true,"confirmed":false})));
        for k in [
            "channelId",
            "batchId",
            "runId",
            "currentRunId",
            "currentTaskId",
            "terminal",
            "scriptExited",
            "inputReleased",
            "gap",
        ] {
            let mut bad = r.clone();
            bad[k] = Value::Null;
            assert!(!released(&b, &bad), "{k}");
        }
    }
}
