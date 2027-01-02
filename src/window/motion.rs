//! Keep acknowledged camera movements separate from failures in subsequent observation.
use super::{handoff::capture_handoff, lifecycle::after_input};
use crate::{frames::Target, yomori::Local};
use anyhow::Result;
use serde_json::{Value, json};

// A servo step is not reported until restart succeeds. Keep acknowledged
// inputs separately, including the action that preceded a failed restart.
#[derive(Default)]
pub(super) struct MotionLog {
    dispatched: Vec<Value>,
}

#[derive(Debug)]
struct MotionCapture(String);

impl std::fmt::Display for MotionCapture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

pub(super) fn motion_capture<T>(result: Result<T>) -> Result<T> {
    result.map_err(|error| {
        let detail = MotionCapture(error.to_string());
        error.context(detail)
    })
}

impl MotionLog {
    pub(super) fn after_dispatch(
        &mut self,
        action: Value,
        restart: impl FnOnce() -> Result<()>,
    ) -> Result<()> {
        self.dispatched.push(action);
        motion_capture(restart())
    }

    pub(super) fn finish(
        self,
        result: Result<Value>,
        mode: &str,
        image: impl FnOnce(bool) -> Result<Option<Value>>,
    ) -> Result<Value> {
        let mut out = match result {
            Ok(out) => out,
            Err(error) if !self.dispatched.is_empty() && error.is::<MotionCapture>() => {
                let mut out = json!({"mode":mode,"rewards_verified":false,"dispatched_actions":self.dispatched});
                capture_handoff(&mut out, error);
                return Ok(out);
            }
            Err(error) => return Err(error),
        };
        let sent = !self.dispatched.is_empty();
        let shot = match image(sent) {
            Ok(Some(shot)) => shot,
            Ok(None) => return Ok(out),
            Err(error) if sent => {
                out["motion_reason"] = out["reason"].clone();
                out["dispatched_actions"] = Value::Array(self.dispatched);
                capture_handoff(&mut out, error);
                return Ok(out);
            }
            Err(error) => return Err(error),
        };
        if let Some(image) = shot.get("image") {
            out["image"] = image.clone();
        }
        out["capture"] = json!({
            "transport": shot["transport"],
            "captured_at_ms": shot["captured_at_ms"],
            "image_size": shot["image_size"],
            "format": shot["format"],
            "mean_luma": shot["mean_luma"],
            "image_digest": shot["image_digest"]
        });
        Ok(out)
    }
}

pub(super) fn motion_image(
    api: &Local,
    target: &Target,
    args: &Value,
    sent: bool,
) -> Result<Option<Value>> {
    if args["include_image"] != true {
        return Ok(None);
    }
    let verified = sent.then(|| after_input(api, target)).transpose()?;
    crate::vision::capture(
        api,
        verified.as_ref().unwrap_or(target),
        &crate::vision::forward_image_args(args),
    )
    .map(Some)
}

#[test]
fn motion_restart_failure_preserves_dispatch_without_retrying_capture() {
    let mut log = MotionLog::default();
    let turn = json!({"action":"move_relative","dx":12,"dy":0});
    let walk = json!({"action":"key","key":"W","hold_ms":250});
    log.after_dispatch(turn.clone(), || Ok(())).unwrap();
    let error = log
        .after_dispatch(walk.clone(), || anyhow::bail!("unconfirmed close"))
        .unwrap_err();
    let out = log
        .finish(Err(error), "minimap_approach", |_| panic!("extra capture"))
        .unwrap();
    assert_eq!(out["dispatched_actions"], json!([turn, walk]));
    assert_eq!(out["reason"], "post_input_capture_failed");
    assert_eq!(out["input_dispatched"], true);
    assert_eq!(out["rewards_verified"], false);
}

#[test]
fn motion_read_failure_after_reopen_preserves_the_original_dispatch() {
    let read = || motion_capture(Err(anyhow::anyhow!("frame unavailable")));
    let no_retry = |_| panic!("no extra capture");
    assert!(
        MotionLog::default()
            .finish(read(), "align", no_retry)
            .is_err()
    );
    let mut log = MotionLog::default();
    log.after_dispatch(json!({"dx":3}), || Ok(())).unwrap();
    let out = log.finish(read(), "align", no_retry).unwrap();
    assert_eq!(out["reason"], "post_input_capture_failed");
    assert_eq!(out["dispatched_actions"], json!([{"dx":3}]));
    assert_eq!(out["capture_error"], "frame unavailable");
}

#[test]
fn motion_handoff_requires_dispatch_and_an_observation_failure() {
    let fail_image = |_| Err(anyhow::anyhow!("capture unavailable"));
    let report = json!({"reason":"aligned", "steps":[1], "rewards_verified":false});
    assert!(
        MotionLog::default()
            .finish(Ok(report.clone()), "align", fail_image)
            .is_err()
    );
    let mut log = MotionLog::default();
    log.after_dispatch(json!({"dx":1}), || Ok(())).unwrap();
    let out = log.finish(Ok(report), "align", fail_image).unwrap();
    assert_eq!(out["steps"], json!([1]));
    assert_eq!(out["motion_reason"], "aligned");
    assert_eq!(out["handoff"], true);
    let mut log = MotionLog::default();
    log.after_dispatch(json!({"dx":1}), || Ok(())).unwrap();
    let error = log
        .finish(Err(anyhow::anyhow!("dispatch failed")), "align", |_| {
            panic!("extra capture")
        })
        .unwrap_err();
    assert_eq!(error.to_string(), "dispatch failed");
}
