//! Windows controller. All IPC uses the caller's original authenticated pin.
use super::{
    entry::{Selection, absent, approve, direct_action, dispatch_once, select},
    preview::observe,
};
use crate::{
    frames::native::{frame, targets},
    native_session::agent_request,
    session_agent::{Action, Failure, Reply, Request, Target},
};
use anyhow::{Context, Result, bail, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use image::{
    ImageFormat, RgbImage,
    io::{Limits, Reader as ImageReader},
};
use serde_json::{Value, json};
use std::{
    io::Cursor,
    path::Path,
    time::{Duration, Instant},
};

impl Selection<'_> {
    fn current(&self) -> Result<Target> {
        select(targets(&self.pin)?, self.exe)
    }

    fn read(&self, request: Request) -> Result<(u64, RgbImage)> {
        let Request::Frame { target } = request else {
            bail!("ordinary frame required")
        };
        let sample = frame(&self.pin, self.exe)?;
        let meta = &sample.meta;
        ensure!(
            meta["session"] == json!(self.pin)
                && meta["target"] == json!(target)
                && meta["transport"] == "d3d11"
                && meta["forInput"] == false
                && sample.pixels.dimensions() == target.size.into(),
            "native observation binding changed"
        );
        crate::frames::fresh(meta)?;
        let stamp = meta["sourceSeq"]
            .as_u64()
            .filter(|s| *s != 0)
            .context("missing native frame time")?;
        Ok((stamp, sample.pixels))
    }

    fn direct(&self, root: &Path, marker: &Path, target: &Target, action: Action) -> Result<Value> {
        let verify = || -> Result<()> {
            ensure!(self.current()? == *target, "native window changed");
            self.check(root)?;
            ensure!(
                crate::local_paths::access::is_full_access_in(root)?,
                "full access required"
            );
            Ok(())
        };
        let read = || {
            self.read(Request::Frame {
                target: target.clone(),
            })
        };
        let (before, pixels) = read()?;
        verify()?;
        let request = Request::ControlFrame {
            target: target.clone(),
        };
        let (seq, token) = match agent_request(&self.pin, request) {
            Ok(Reply::ControlFrame {
                target: found,
                sequence,
                png_base64,
                control_token,
            }) => {
                ensure!(
                    found == *target && sequence > before,
                    "stale native control frame"
                );
                confirm_pixels(&pixels, &png_base64)?;
                (sequence, control_token)
            }
            Err(Failure::Unsupported) => {
                bail!("请在桌面分身内授权画面和对应操作，并确认当前没有脚本运行")
            }
            Err(Failure::Unknown) | Ok(_) => {
                crate::dispatch::record_pending(
                    marker,
                    json!({"format":2,"kind":"native_control","channel_id":self.lane}),
                )?;
                bail!("native control frame unresolved; no input attempted, do not retry")
            }
            Err(other) => return Err(other.into()),
        };
        verify()?;
        let kind = match action {
            Action::InvokeButton { .. } => "invoke_button",
            Action::Click { .. } => "click",
            Action::Key { .. } => "key",
            Action::MoveRelative { .. } => bail!("unsupported native motion"),
        };
        let request = Request::Input {
            target: target.clone(),
            control_token: token,
            action,
        };
        let button = kind == "invoke_button";
        dispatch_once(marker, &self.lane, button, || {
            agent_request(&self.pin, request)
        })?;
        let mut out = json!({"action":kind,"input_dispatched":true,"physical_input":false,"progress_confirmed":false,"rewards_verified":false});
        if button {
            out["invoked"] = json!(true);
        } else {
            out["delivery"] = json!("window_messages");
            out["message_pair_confirmed"] = json!(true);
        }
        let post = verify().and_then(|()| read()).and_then(|(stamp, _)| {
            ensure!(stamp > seq, "stale post-input capture");
            verify()
        });
        if let Err(error) = post {
            crate::window::handoff::capture_handoff(&mut out, error);
        }
        Ok(out)
    }
}

// Direct input has no graph anchor. Fail closed unless the newer control
// capture agrees with the entire observed client, not just its dimensions.
fn confirm_pixels(previous: &RgbImage, encoded: &str) -> Result<()> {
    ensure!(
        encoded.len() <= 16 * 1024 * 1024 - 4096,
        "large native control image"
    );
    let mut reader =
        ImageReader::with_format(Cursor::new(STANDARD.decode(encoded)?), ImageFormat::Png);
    let mut limits = Limits::default();
    limits.max_image_width = Some(previous.width());
    limits.max_image_height = Some(previous.height());
    limits.max_alloc = Some(64 * 1024 * 1024);
    reader.limits(limits);
    ensure!(
        reader.decode()?.as_rgb8() == Some(previous),
        "native screen changed; no input"
    );
    Ok(())
}

pub(crate) fn execute(name: &str, args: &Value) -> Result<Value> {
    match name {
        "game_align" | "game_navigate" => {
            bail!("unsupported: native move_relative has no verified window-scoped release")
        }
        "game_input" | "event_watch" | "event_execute" => (),
        _ => bail!("unsupported native window operation"),
    }
    let selected = Selection::parse(name, args)?;
    ensure!(
        !crate::exploration_evidence::active(),
        "unsupported native trial"
    );
    let root = crate::packs::home()?;
    let (_lock, marker) = selected.lock(&root)?;
    let full = crate::local_paths::access::is_full_access_in(&root)?;
    ensure!(
        name == "event_watch" || full,
        "full access required for native control"
    );
    let mut out = if name == "game_input" {
        // Reject untyped or nested selectors before even enumerating windows.
        let action = direct_action(args, [8192; 2])?;
        let target = selected.current()?;
        super::control::check_action(&action, target.size)?;
        selected.direct(&root, &marker, &target, action)?
    } else {
        let live = name == "event_execute";
        let key = crate::queue::id(&args["pack"])?;
        let timeout = args
            .get("timeout_secs")
            .map_or(Some(if full { 300 } else { 60 }), Value::as_u64)
            .filter(|s| (1..=600).contains(s))
            .context("timeout_secs must be 1..=600")?;
        let adaptive = args
            .get("adaptive_contrast")
            .map_or(Some(false), Value::as_bool)
            .context("invalid adaptive_contrast")?;
        let program = crate::modules::activity::configure_overlays(
            crate::plugins::get(key)?.program()?,
            adaptive,
        );
        let size = program.graphs[key].size.context("visual pack required")?;
        approve(&program, args, size, full, live)?;
        let target = selected.current()?;
        ensure!(target.size == size, "native pack size mismatch");
        let mut monitor = crate::monitor::Run::begin(&selected.lane, name, key, &program.digest)?;
        let cancel = monitor.cancel_path()?;
        let deadline = Instant::now() + Duration::from_secs(timeout);
        let check = || -> Result<()> {
            absent(&cancel)?;
            selected.check(&root)?;
            ensure!(Instant::now() < deadline, "native event expired");
            Ok(())
        };
        let mut n = 0;
        let result = observe(
            &program,
            live,
            check,
            |req| {
                let sample = monitor.timed("capture", || selected.read(req))?;
                n += 1;
                monitor.frame_image(n, &sample.1)?;
                Ok(sample)
            },
            &target,
        )
        .and_then(|value| {
            ensure!(selected.current()? == target, "native event target changed");
            check()?;
            Ok(value)
        });
        let recorded = monitor.finish(&result);
        monitor.archive(&root);
        let _ = std::fs::remove_file(cancel);
        recorded?;
        let mut out = result?;
        monitor.attach_transition(&mut out);
        out
    };
    out["session"] = json!(selected.pin);
    out["process_exe"] = json!(selected.exe);
    out["transport"] = json!("d3d11");
    Ok(out)
}
