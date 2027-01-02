//! Finalize only after control and frame cleanup. No retry or implicit re-entry.
use super::checkpoint::{Progress, Saved};
use crate::{
    frames::Target,
    modules::{
        activity,
        execution::{Outcome, Report},
    },
    monitor::Run,
};
use anyhow::Result;
use serde_json::{Value, json};
use std::{fs, path::Path, time::Instant};

pub(super) fn response(
    report: Report<'_>,
    monitor: &Run,
    mode: &str,
    transport: &str,
    frames: u32,
    start: Instant,
) -> Value {
    let Report { trace, outcome } = report;
    match outcome {
        Outcome::Confirmed { terminal, coverage } => {
            json!({"mode":mode,"transport":transport,"reason":"confirmed","graph_terminal":terminal,"trace":trace,"frames":frames,"elapsed_us":start.elapsed().as_micros(),"rewards_verified":false,"verified_edges":coverage})
        }
        Outcome::Preview {
            label,
            node,
            reason,
        } => {
            let mut out = json!({"mode":mode,"transport":transport,"reason":reason,"node":label,"trace":trace,"frames":frames,"input_authorized":false,"rewards_verified":false});
            if reason == "before_sequence" {
                out["cost"] = json!(node.cost());
            } else {
                out["elapsed_us"] = json!(start.elapsed().as_micros());
                if let Some(point) = node.click {
                    out["click"] = json!(point);
                    out["preposition"] = json!(node.preposition);
                    out["atomic_click"] = json!(node.atomic_click);
                } else {
                    out["key"] = json!(node.key);
                }
            }
            out
        }
        Outcome::Handoff {
            key,
            visible,
            receipt,
            segment,
        } => json!({
            "mode":mode,"transport":transport,"reason":if key {"after_key_handoff"} else {"after_click_handoff"},
            "handoff":true,"input_dispatched":true,"screen_changed":post_action_changed(visible),"progress_confirmed":false,
            "atomic_receipt":receipt,"segments":segment,"source_matches":visible,"trace":trace,"frames":frames,
            "elapsed_us":start.elapsed().as_micros(),"rewards_verified":false
        }),
        Outcome::CaptureLost { preposition, error } => event_capture_failure(
            monitor.handoff("post_input_capture_failed".into()),
            &trace,
            frames,
            transport,
            preposition,
            error,
        ),
    }
}

pub(super) struct Completion<'a> {
    pub root: &'a Path,
    pub guard: &'a Path,
    pub stop: &'a Path,
    pub cancel: &'a Path,
    pub target: &'a Target,
    pub port: u16,
    pub deadline: Instant,
    pub candidate: Option<&'a Value>,
    pub fallback: bool,
    pub eligible: bool,
}

impl Completion<'_> {
    pub(super) fn finish(
        self,
        mut monitor: Run,
        result: Result<Value>,
        continuation: Option<Saved>,
        progress: Progress,
    ) -> Result<Value> {
        monitor.stop_transition();
        let clear = || -> Result<bool> {
            Ok(!self.guard.try_exists()?
                && !self.cancel.try_exists()?
                && !self.stop.try_exists()?)
        };
        let result = match result {
            Err(ref error) if self.fallback && activity::recoverable(error) && clear()? => {
                Ok(monitor.handoff(error.to_string()))
            }
            Ok(mut v) if self.fallback && v["handoff"] == true && clear()? => {
                let extra = monitor.handoff(v["reason"].as_str().unwrap_or_default().to_owned());
                for (k, value) in extra.as_object().unwrap() {
                    if v.get(k).is_none() {
                        v[k] = value.clone();
                    }
                }
                Ok(v)
            }
            other => other,
        };
        if let Some(pin) = self.candidate {
            monitor.mark_candidate(pin);
        }
        let recorded = monitor.finish(&result);
        monitor.archive(self.root);
        let cancelled = self.cancel.try_exists()?;
        let _ = fs::remove_file(self.cancel);
        if let Err(error) = recorded {
            let reason = result
                .as_ref()
                .err()
                .map(ToString::to_string)
                .unwrap_or_default();
            return Err(error.context(format!(
                "{reason}; monitor unavailable; verify current state"
            )));
        }
        let mut output = result?;
        monitor.attach_transition(&mut output);
        if let Some(saved) = continuation {
            output["parent_run_id"] = json!(saved.run);
            output["checkpoint_resume"] = json!(true);
        } else if self.eligible
            && output["handoff"] == true
            && !cancelled
            && !self.guard.try_exists()?
            && !self.stop.try_exists()?
            && !crate::dispatch::patrol_path(self.root, &self.target.channel_id).try_exists()?
        {
            progress.offer(&mut output, self.target, self.port, self.deadline);
        }
        Ok(output)
    }
}

fn post_action_changed(still_visible: [bool; 2]) -> bool {
    still_visible.iter().any(|visible| !visible)
}

pub(super) fn capture_handoff(out: &mut Value, error: anyhow::Error) {
    out["input_dispatched"] = json!(true);
    out["handoff"] = json!(true);
    out["reason"] = json!("post_input_capture_failed");
    out["capture_error"] = json!(error.to_string().chars().take(240).collect::<String>());
    out["instruction"] = json!("输入已派发，请用 game_view 核对操作后的画面。");
}

fn event_capture_failure(
    mut out: Value,
    trace: &[String],
    frames: u32,
    transport: &str,
    preposition: bool,
    error: anyhow::Error,
) -> Value {
    out["trace"] = json!(trace);
    out["frames"] = json!(frames);
    out["transport"] = json!(transport);
    capture_handoff(&mut out, error);
    if preposition {
        out["input_stage"] = json!("preposition");
        out["click_dispatched"] = json!(false);
        out["instruction"] = json!("本步只移动了指针，尚未点击。请重新观察目标位置。");
    }
    out
}

#[test]
fn click_handoff_never_marks_progress_confirmed() {
    assert!(!post_action_changed([true, true]));
    assert!(post_action_changed([true, false]));
}

#[test]
fn failed_post_capture_preserves_dispatch_and_trace() {
    let mut out = json!({"trace":["click"],"results":[{"ok":true}],"rewards_verified":false});
    capture_handoff(&mut out, anyhow::anyhow!("WINDOW_REF_INVALID"));
    assert_eq!(out["trace"], json!(["click"]));
    assert!(
        out["handoff"] == true
            && out["input_dispatched"] == true
            && out["results"][0]["ok"] == true
    );
    assert_eq!(out["reason"], "post_input_capture_failed");
    assert_eq!(out["rewards_verified"], false);
}

#[test]
fn failed_preposition_restart_does_not_claim_a_click() {
    let out = event_capture_failure(
        json!({"actions":[], "rewards_verified":false}),
        &["earlier".into()],
        4,
        "d3d11",
        true,
        anyhow::anyhow!("unconfirmed close"),
    );
    assert_eq!(out["trace"], json!(["earlier"]));
    assert_eq!(out["actions"], json!([]));
    assert_eq!(out["input_stage"], "preposition");
    assert_eq!(out["click_dispatched"], false);
    assert_eq!(out["input_dispatched"], true);
    assert_eq!(out["reason"], "post_input_capture_failed");
}
