//! Single-use local authorization, distinct from the ordinary frame stream.
use crate::{
    backend::SessionKey,
    session_agent::{Action, Failure, Target},
};
use std::time::{Duration, Instant};

pub(super) const TTL: Duration = Duration::from_secs(2);

// Never serialize, clone, log or reconstruct this record from the wire. For the
// live agent W is the original local Window, including process creation time,
// window class and thread. The caller retains the bound capture item as well.
pub(super) struct Permit<W> {
    session: SessionKey,
    target: Target,
    original: W,
    pub(super) token: String,
    expires: Instant,
}

impl<W> Permit<W> {
    pub(super) fn issue(pin: &SessionKey, target: &Target, original: W, start: Instant) -> Self {
        Self {
            session: pin.clone(),
            target: target.clone(),
            original,
            token: uuid::Uuid::new_v4().simple().to_string(),
            expires: start + TTL,
        }
    }
}

pub(super) fn consume<W>(
    slot: &mut Option<Permit<W>>,
    pin: &SessionKey,
    target: &Target,
    token: &str,
    now: Instant,
) -> Result<W, Failure> {
    let permit = slot.take().ok_or(Failure::Stale)?;
    if &permit.session != pin
        || &permit.target != target
        || permit.token != token
        || now >= permit.expires
    {
        return Err(Failure::Stale);
    }
    Ok(permit.original)
}

fn stroke(action: &Action, size: [u32; 2]) -> Option<crate::input_control::Stroke> {
    use crate::input_control::Stroke;
    match *action {
        Action::Click { x, y } => Stroke::click(x, y, size),
        Action::Key { vk, hold_ms } => Stroke::key(vk, hold_ms),
        _ => None,
    }
}

pub(super) fn check_action(action: &Action, [width, height]: [u32; 2]) -> Result<(), Failure> {
    match *action {
        Action::InvokeButton { x, y, ref name }
            if x < width && y < height && crate::session_agent::valid_button_name(name) =>
        {
            Ok(())
        }
        _ if stroke(action, [width, height]).is_some() => Ok(()),
        Action::MoveRelative { .. } => Err(Failure::Unsupported),
        _ => Err(Failure::Invalid),
    }
}

#[cfg(windows)]
mod buttons;

#[cfg(windows)]
pub(crate) use agent::Controls;

#[cfg(windows)]
mod agent {
    use super::*;
    use crate::{
        backend::Operation,
        frames::native::AgentFrames,
        native_capture::Window,
        session_agent::{Call, Reply, Request},
    };

    pub(crate) struct Controls {
        buttons: Option<buttons::Buttons>,
        messages: Option<crate::input_control::Prepare>,
        permit: Option<Permit<Window>>,
        uncertain: bool,
    }

    #[cfg(test)]
    #[test]
    fn windows_button_provider_probes_without_invoking_and_can_be_retired() -> anyhow::Result<()> {
        let mut controls = Controls::with_buttons();
        assert_eq!(
            controls.probe(),
            [Operation::WindowInput, Operation::InvokeButton]
        );
        assert!(!controls.busy());
        controls.shutdown()?;
        assert!(controls.probe().is_empty());
        Ok(())
    }

    impl Controls {
        pub(crate) fn new() -> Self {
            Self {
                buttons: None,
                messages: None,
                permit: None,
                uncertain: false,
            }
        }

        pub(crate) fn with_buttons() -> Self {
            Self {
                buttons: buttons::Buttons::open().ok(),
                ..Self::new()
            }
        }

        pub(crate) fn enable_messages(&mut self, prepare: crate::input_control::Prepare) {
            self.messages = Some(prepare);
        }

        pub(crate) fn probe(&self) -> Vec<Operation> {
            if self.uncertain || (self.buttons.is_none() && self.messages.is_none()) {
                return vec![];
            }
            let mut ops = vec![Operation::WindowInput];
            if self.buttons.is_some() {
                ops.push(Operation::InvokeButton);
            }
            if self.messages.is_some() {
                ops.push(Operation::WindowMessages);
            }
            ops
        }

        /// The serialized agent handler must check this before starting a task.
        /// An expired, unused permit has no presses to release.
        pub(crate) fn busy(&mut self) -> bool {
            if self
                .permit
                .as_ref()
                .is_some_and(|p| Instant::now() >= p.expires)
            {
                self.permit = None;
            }
            self.uncertain || self.permit.is_some()
        }

        /// The composition root checks competing owners and continuing consent.
        pub(crate) fn handle(
            &mut self,
            call: &Call<'_>,
            request: &Request,
            frames: &mut AgentFrames,
            check: impl Fn() -> Result<(), Failure>,
        ) -> Result<Reply, Failure> {
            if self.uncertain {
                return Err(Failure::Locked);
            }
            if self.buttons.is_none() && self.messages.is_none() {
                return Err(Failure::Unsupported);
            }
            match request {
                Request::ControlFrame { target } => {
                    if self.busy() {
                        return Err(Failure::Busy);
                    }
                    check()?;
                    let start = Instant::now();
                    // Only capture() returning a ReleasedFrame can mint a permit.
                    let (original, frame) = frames.capture(call, request)?;
                    original
                        .matches(target.pid, target.hwnd, target.size)
                        .map_err(|_| Failure::Stale)?;
                    check()?;
                    if frame.sequence == 0 || frame.png_base64.is_empty() || start.elapsed() >= TTL
                    {
                        return Err(Failure::Stale);
                    }
                    let permit = Permit::issue(call.session, target, original, start);
                    let control_token = permit.token.clone();
                    self.permit = Some(permit);
                    Ok(Reply::ControlFrame {
                        target: target.clone(),
                        sequence: frame.sequence,
                        png_base64: frame.png_base64,
                        control_token,
                    })
                }
                Request::Input {
                    target,
                    control_token,
                    action,
                } => {
                    let expires = self.permit.as_ref().ok_or(Failure::Stale)?.expires;
                    let original = consume(
                        &mut self.permit,
                        call.session,
                        target,
                        control_token,
                        Instant::now(),
                    )?;
                    check_action(action, target.size)?;
                    check()?;
                    if let Some(stroke) = stroke(action, target.size) {
                        use crate::input_control::{Binding, Outcome, deliver};
                        let prepare = self.messages.ok_or(Failure::Unsupported)?;
                        let binding = Binding {
                            hwnd: original.hwnd,
                            pid: original.pid,
                            thread: original.thread,
                            created: original.created,
                            class: original.class,
                            size: original.size,
                            closed: frames.closed_flag(original)?,
                        };
                        let mut pair = prepare(binding, stroke).ok_or(Failure::Unsupported)?;
                        let duration = Duration::from_millis(stroke.hold_ms().into());
                        self.uncertain = true;
                        let outcome = deliver(
                            pair.as_mut(),
                            || {
                                frames.verify(call, request) == Ok(original)
                                    && check().is_ok()
                                    && Instant::now() < expires
                                    && Instant::now() + duration + Duration::from_millis(750)
                                        < call.deadline
                            },
                            || {
                                let until = Instant::now() + duration;
                                while let Some(left) = until.checked_duration_since(Instant::now())
                                {
                                    std::thread::sleep(left.min(Duration::from_millis(25)));
                                    if check().is_err() {
                                        return false;
                                    }
                                }
                                true
                            },
                        );
                        return match outcome {
                            Outcome::Refused => {
                                self.uncertain = false;
                                Err(Failure::Stale)
                            }
                            Outcome::Paired
                                if check().is_ok()
                                    && frames.verify(call, request) == Ok(original) =>
                            {
                                self.uncertain = false;
                                Ok(Reply::WindowPair)
                            }
                            _ => Err(Failure::Unknown),
                        };
                    }
                    let Action::InvokeButton { x, y, name } = action else {
                        return Err(Failure::Unsupported);
                    };
                    let invoke = self
                        .buttons
                        .as_ref()
                        .ok_or(Failure::Unsupported)?
                        .prepare(original, *x, *y, name)?;
                    if frames.verify(call, request)? != original {
                        return Err(Failure::Stale);
                    }
                    check()?;
                    if Instant::now() >= expires {
                        return Err(Failure::Stale);
                    }
                    // No physical input is ever held. Fence only uncertain calls,
                    // not a definite mismatch before entering the provider.
                    self.uncertain = true;
                    match invoke() {
                        Ok(()) if check().is_ok() => {
                            self.uncertain = false;
                            Ok(Reply::ButtonInvoked)
                        }
                        Err(reason) if reason != Failure::Unknown => {
                            self.uncertain = false;
                            Err(reason)
                        }
                        _ => Err(Failure::Unknown),
                    }
                }
                _ => Err(Failure::Invalid),
            }
        }

        pub(crate) fn shutdown(&mut self) -> anyhow::Result<()> {
            self.buttons = None;
            self.messages = None;
            self.permit = None;
            anyhow::ensure!(!self.uncertain, "窗口操作结果不明，请勿重复操作");
            Ok(())
        }
    }
}
