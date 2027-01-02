//! Windows controller. All IPC uses the caller's original authenticated pin.
use super::{
    direction,
    entry::{Selection, absent, approve, direct_action, dispatch_once, select},
    guided::{self, Port},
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
        decode(previous, encoded)? == *previous,
        "native screen changed; no input"
    );
    Ok(())
}

fn decode(previous: &RgbImage, encoded: &str) -> Result<RgbImage> {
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
    let image::DynamicImage::ImageRgb8(pixels) = reader.decode()? else {
        bail!("expected RGB control image")
    };
    ensure!(
        pixels.dimensions() == previous.dimensions(),
        "native control resized"
    );
    Ok(pixels)
}

pub(crate) fn execute(name: &str, args: &Value) -> Result<Value> {
    match name {
        "game_align" | "game_navigate" => ensure!(
            args["review_steps"] == true && args["confirm_input"] == true,
            "native navigation requires explicit step review"
        ),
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
    let mut out = if matches!(name, "game_navigate" | "game_align") {
        let target = selected.current()?;
        let limit = args
            .get("timeout_secs")
            .map_or(Some(60), Value::as_u64)
            .filter(|v| (1..=if name == "game_align" { 60 } else { 120 }).contains(v))
            .context("invalid timeout")?;
        let until = Instant::now() + Duration::from_secs(limit);
        let check = || {
            selected.check(&root)?;
            ensure!(Instant::now() < until, "navigation expired");
            Ok(())
        };
        let mut io = Reviewed::new(&selected, &marker, &target, &check, None);
        let result = direction::run(name, args, &mut io);
        io.finish(result)?
    } else if name == "game_input" {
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
        let result = if live && args["review_steps"] == true {
            let mut io = Reviewed::new(&selected, &marker, &target, &check, Some(&mut monitor));
            let result = guided::execute(&program, size, &mut io);
            io.finish(result).map(|mut out| {
                out["pack"] = json!(program.name);
                out["digest"] = json!(program.digest);
                out
            })
        } else {
            let mut n = 0;
            observe(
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
            })
        };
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

struct Reviewed<'a> {
    selected: &'a Selection<'a>,
    marker: &'a Path,
    target: &'a Target,
    check: &'a dyn Fn() -> Result<()>,
    monitor: Option<&'a mut crate::monitor::Run>,
    seq: u64,
    frames: u32,
    sent: u32,
    start: Instant,
}
impl<'a> Reviewed<'a> {
    fn new(
        selected: &'a Selection<'a>,
        marker: &'a Path,
        target: &'a Target,
        check: &'a dyn Fn() -> Result<()>,
        monitor: Option<&'a mut crate::monitor::Run>,
    ) -> Self {
        Self {
            selected,
            marker,
            target,
            check,
            monitor,
            seq: 0,
            frames: 0,
            sent: 0,
            start: Instant::now(),
        }
    }
    fn verify(&self) -> Result<()> {
        (self.check)()?;
        ensure!(
            self.selected.current()? == *self.target,
            "native window changed"
        );
        crate::local_paths::access::require_full_access()?;
        (self.check)()
    }
    fn accept(&mut self, seq: u64, pixels: &RgbImage) -> Result<()> {
        ensure!(
            seq > self.seq && pixels.dimensions() == self.target.size.into(),
            "stale or resized native frame"
        );
        self.seq = seq;
        self.frames += 1;
        if let Some(m) = &mut self.monitor {
            m.frame_image(self.frames, pixels)?;
        }
        (self.check)()
    }
    fn review(&mut self, action: &Action) -> Result<String> {
        self.verify()?;
        let pin = &self.selected.pin;
        let Reply::StepReview { id, ready: false } = agent_request(
            pin,
            Request::ReviewStep {
                target: self.target.clone(),
                action: action.clone(),
            },
        )?
        else {
            bail!("missing child review")
        };
        let until = Instant::now() + Duration::from_secs(45);
        loop {
            (self.check)()?;
            ensure!(Instant::now() < until, "step review expired");
            match agent_request(pin, Request::StepStatus { id: id.clone() })? {
                Reply::StepReview { ready: true, .. } => {
                    self.verify()?;
                    return Ok(id);
                }
                Reply::StepReview { ready: false, .. } => {
                    if let Some(m) = &mut self.monitor {
                        m.review_heartbeat()?;
                    }
                    std::thread::sleep(Duration::from_millis(200));
                }
                _ => bail!("invalid step review"),
            }
        }
    }
    fn finish(&self, result: Result<Value>) -> Result<Value> {
        let checked = result.and_then(|value| {
            self.verify()?;
            Ok(value)
        });
        let mut out = match checked {
            Ok(value) => value,
            Err(e) if self.sent > 0 && !self.marker.try_exists()? => {
                json!({"reason":"native_step_interrupted","handoff":true,"detail":e.to_string().chars().take(200).collect::<String>(),"progress_confirmed":false})
            }
            Err(e) => {
                return Err(e.context(format!(
                    "{} confirmed message pairs; do not replay",
                    self.sent
                )));
            }
        };
        out["mode"] = json!("live");
        out["input_dispatched"] = json!(self.sent > 0);
        out["dispatched_actions"] = json!(self.sent);
        out["frames"] = json!(self.frames);
        out["elapsed_us"] = json!(self.start.elapsed().as_micros());
        out["rewards_verified"] = json!(false);
        out["physical_input"] = json!(false);
        Ok(out)
    }
}
impl Port for Reviewed<'_> {
    fn frame(&mut self) -> Result<RgbImage> {
        self.verify()?;
        let (seq, img) = self.selected.read(Request::Frame {
            target: self.target.clone(),
        })?;
        self.accept(seq, &img)?;
        Ok(img)
    }
    fn send(
        &mut self,
        action: Action,
        validate: impl FnOnce(&RgbImage, &RgbImage) -> Result<()>,
    ) -> Result<()> {
        super::control::check_action(&action, self.target.size)?;
        let id = self.review(&action)?;
        let ordinary = self.frame()?;
        let target = self.target.clone();
        let selected = self.selected;
        let pin = &selected.pin;
        let (seq, token, encoded) = match agent_request(
            pin,
            Request::ControlFrame {
                target: target.clone(),
            },
        ) {
            Ok(Reply::ControlFrame {
                target: found,
                sequence,
                control_token,
                png_base64,
            }) if found == target => (sequence, control_token, png_base64),
            Err(Failure::Unknown) | Ok(_) => {
                crate::dispatch::record_pending(
                    self.marker,
                    json!({"format":2,"kind":"native_control","channel_id":self.selected.lane}),
                )?;
                bail!("native control frame unknown; no input attempted")
            }
            Err(e) => return Err(e.into()),
        };
        let control = decode(&ordinary, &encoded)?;
        self.accept(seq, &control)?;
        validate(&ordinary, &control)?;
        self.verify()?;
        dispatch_once(self.marker, &self.selected.lane, false, || {
            agent_request(
                pin,
                Request::ApplyStep {
                    id,
                    target,
                    action,
                    control_token: token,
                },
            )
        })?;
        self.sent += 1;
        Ok(())
    }
    fn repeated(&mut self, label: &str, skill: Option<&str>) -> bool {
        self.monitor
            .as_mut()
            .is_some_and(|m| m.should_stop_for_loop(label, skill))
    }
    fn record(&mut self, label: &str, skill: &str) -> Result<()> {
        if let Some(m) = &mut self.monitor {
            m.node(label.into());
            if let Err(e) = m.action(Some(skill), self.frames, None) {
                if skill != "wait" {
                    crate::dispatch::record_pending(
                        self.marker,
                        json!({"format":2,"kind":"post_dispatch","channel_id":self.selected.lane}),
                    )?;
                }
                return Err(e);
            }
        }
        Ok(())
    }
}
