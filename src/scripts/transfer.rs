//! Yomori owns the batch. Do not reconstruct it from badges or resubmit on error.
use super::*;
use crate::yomori::{
    Protocol,
    runs::{self, Binding},
};

pub(super) fn route(
    root: &Path,
    api: &impl Backend,
    proto: &Protocol,
    a: &Value,
    full: bool,
) -> Result<Option<Value>> {
    let op = a["action"].as_str().unwrap_or("start");
    let read = matches!(op, "run" | "wait_events");
    let begin = matches!(op, "handoff" | "review");
    if !read && !begin && !matches!(op, "continue" | "skip" | "restart") {
        if a["patrol"] == true && op == "start" {
            return Ok(None);
        }
        ensure!(
            [
                "batch_id",
                "run_id",
                "after_seq",
                "detail",
                "timeout_ms",
                "confirm_restart",
                "confirm_released"
            ]
            .iter()
            .all(|k| a.get(*k).is_none()),
            "use explicit run, wait_events or transfer action"
        );
        return Ok(None);
    }
    ensure!(
        proto.run_status,
        "controller has no run evidence; do not infer from task names"
    );
    let ch = queue::id(&a["channel_id"])?;
    ensure!(
        ch != "local"
            && a.as_object()
                .context("invalid run request")?
                .keys()
                .all(|k| match k.as_str() {
                    "action" | "channel_id" | "batch_id" | "run_id" => true,
                    "after_seq" | "detail" => read,
                    "timeout_ms" => op == "wait_events",
                    "task" | "confirm_input" => !read,
                    "confirm_restart" => op == "restart",
                    "confirm_released" => !read && !begin,
                    "task_digest" => begin || op == "restart",
                    _ => false,
                }),
        "invalid fields for run action"
    );
    if read {
        ensure!(
            op != "wait_events" || proto.wait_events,
            "event wait not supported"
        );
        let mut r = runs::snapshot(api, ch, a, op == "wait_events")?;
        r["rewards_verified"] = json!(false);
        r["next"] = json!(if r["gap"] == true {
            "review_gap"
        } else if r["terminal"] == true {
            "verify_outcome"
        } else if r["state"] == "handoff" {
            "verify_release_and_window"
        } else {
            "wait_events"
        });
        return Ok(Some(r));
    }
    ensure!(
        full && proto.task_transfer && a["confirm_input"] == true,
        "transfer needs full, support and confirm_input"
    );
    ensure!(
        begin || a["confirm_released"] == true,
        "confirm script exit and release"
    );
    ensure!(
        op != "restart" || a["confirm_restart"] == true,
        "restart runs this task from the beginning"
    );
    let binding = Binding::parse(ch, a)?;
    let _guard = dispatch::dispatch_guard_for(root, Some(ch))?;
    daily_update::require_settled(root)?;
    if matches!(op, "restart" | "continue" | "skip") {
        super::claims::require_settled(root)?;
    }
    ensure!(
        !root.join("STOP").try_exists()? && !dispatch::patrol_path(root, ch).try_exists()?,
        "STOP or unresolved patrol; do not mix owners"
    );
    let status = api.call("yomori_status", json!({"log_lines":0}))?;
    runs::check_busy(&status, &binding)?;
    frames::check_gpu_channel(&status, ch)?;
    if begin || op == "restart" {
        ensure!(
            queue::digest(&a["task_digest"]),
            "require reviewed task_digest"
        );
        let list = api.call("yomori_tasks", json!({"action":"list"}))?;
        let row = assist::inventory(&list)?
            .iter()
            .find(|row| row["channelId"] == ch && row["taskId"] == binding.task)
            .context("task no longer on channel")?;
        ensure!(
            a["task_digest"] == assist::fingerprint(row),
            "reviewed task changed"
        );
    }
    binding.verify(api, begin)?;
    ensure!(!root.join("STOP").try_exists()?, "stopped");
    let id = uuid::Uuid::new_v4().simple().to_string();
    binding.reserve(begin)?;
    let reply=api.call("yomori_tasks",json!({"action":op,"channel":ch,"batch_id":binding.batch,"run_id":binding.run,"request_id":id}))
        .with_context(||format!("{op} unconfirmed ({id}); query run, do not replay"))?;
    ensure!(
        reply["request_id"] == id
            && reply["requested"] == true
            && reply["confirmed"] == false
            && reply["channelId"] == ch
            && reply["batchId"] == binding.batch
            && reply["runId"] == binding.run
            && reply["error"].is_null()
            && reply["ok"] != false
            && reply["success"] != false,
        "unconfirmed transfer; inspect run, do not replay"
    );
    if begin {
        binding.accept()?;
    }
    Ok(Some(
        json!({"requested":true,"confirmed":false,"channel_id":ch,"batch_id":binding.batch,"run_id":binding.run,"request_id":id,"next":"wait_events","rewards_verified":false,"checkpoint_resume":false}),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    const RUN: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const BATCH: &str = "012345abcdef";
    fn row() -> Value {
        json!({"channelId":"a","taskId":"daily","name":"demo","badge":"运行中"})
    }
    fn live() -> Value {
        json!({"channelId":"a","batchId":BATCH,"runId":RUN,"currentRunId":RUN,"currentTaskId":"daily","state":"running","taskState":"running","kind":"script","terminal":false,"inputOwner":"script","next_seq":2,"gap":false})
    }
    struct Fake {
        view: Value,
        sent: Cell<u8>,
    }
    impl Backend for Fake {
        fn call(&self, name: &str, args: Value) -> Result<Value> {
            if name == "yomori_status" {
                if args["view"] == "run" {
                    return Ok(self.view.clone());
                }
                return Ok(
                    json!({"controlAllowed":true,"queue":{"isRunning":true,"hasAbnormal":false},"channels":[{"id":"a","state":"Connected","clientMode":"direct_gpu","agentOnline":true,"mcpReady":true}]}),
                );
            }
            assert_eq!(name, "yomori_tasks");
            match args["action"].as_str() {
                Some("list") => Ok(json!({"tasks":[row()]})),
                Some("wait") => {
                    assert_eq!(args["after_seq"], 2);
                    Ok(self.view.clone())
                }
                Some("review" | "continue") => {
                    self.sent.set(self.sent.get() + 1);
                    Ok(
                        json!({"requested":true,"confirmed":false,"request_id":args["request_id"],"channelId":"a","batchId":BATCH,"runId":RUN}),
                    )
                }
                _ => panic!("unexpected mutation"),
            }
        }
    }
    #[test]
    fn review_requires_exact_instance_and_a_separate_release_observation() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let p = Protocol {
            run_status: true,
            task_transfer: true,
            wait_events: true,
            ..Default::default()
        };
        let mut f = Fake {
            view: live(),
            sent: Cell::new(0),
        };
        let review = json!({"action":"review","channel_id":"a","batch_id":BATCH,"run_id":RUN,"task":"daily","task_digest":assist::fingerprint(&row()),"confirm_input":true});
        let apply = |f: &Fake, a: &Value| route(tmp.path(), f, &p, a, true);
        for (k, v) in [
            ("channelId", json!("b")),
            ("currentRunId", json!("old")),
            ("currentTaskId", json!("other")),
            ("gap", json!(true)),
            ("terminal", json!(true)),
        ] {
            f.view = live();
            f.view[k] = v;
            assert!(apply(&f, &review).is_err());
        }
        assert_eq!(f.sent.get(), 0);
        f.view = live();
        assert_eq!(apply(&f, &review)?.unwrap()["confirmed"], false);
        assert!(apply(&f, &review).is_err());
        let next = json!({"action":"continue","channel_id":"a","batch_id":BATCH,"run_id":RUN,"task":"daily","confirm_input":true,"confirm_released":true});
        assert!(apply(&f, &next).is_err());
        for k in ["state", "taskState", "inputOwner"] {
            f.view[k] = json!("handoff");
        }
        f.view["scriptExited"] = json!(true);
        assert!(apply(&f, &next).is_err());
        f.view["inputReleased"] = json!(true);
        let wait = json!({"action":"wait_events","channel_id":"a","batch_id":BATCH,"after_seq":2});
        assert_eq!(apply(&f, &wait)?.unwrap()["rewards_verified"], false);
        assert!(apply(&f, &next)?.is_some());
        assert!(apply(&f, &next).is_err());
        assert_eq!(f.sent.get(), 2);
        Ok(())
    }
}
