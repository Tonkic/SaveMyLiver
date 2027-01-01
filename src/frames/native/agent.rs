//! The authenticated pipe worker owns the MTA and the original WGC item.
use super::capture_failure;
use crate::{
    backend::{Operation, SessionKey},
    native_capture::{NativeCapture, ReleasedFrame, Scope, Window},
    native_session::AutomationGrant,
    session_agent::{Call, Consent, Failure, Reply, Request, Target},
};
use windows_sys::Win32::System::RemoteDesktop::WTSGetActiveConsoleSessionId;

pub(crate) struct AgentFrames {
    consent: Consent,
    grant: AutomationGrant,
    source: Option<NativeCapture>,
    bound: Option<Window>,
    terminal: Option<Failure>,
}

impl AgentFrames {
    pub(crate) fn new(consent: Consent, grant: AutomationGrant) -> Self {
        Self {
            consent,
            grant,
            source: None,
            bound: None,
            terminal: None,
        }
    }

    fn retire(&mut self, failure: Failure) -> Failure {
        self.source = None;
        self.bound = None;
        *self.terminal.get_or_insert(failure)
    }

    pub(crate) fn probe(&mut self, pin: &SessionKey) -> bool {
        if self.terminal.is_some() || !self.consent.frames {
            return false;
        }
        if self.grant.check(pin, Operation::D3d11).is_err() {
            self.retire(Failure::Denied);
            return false;
        }
        let result = match &self.source {
            Some(source) => source.available(pin),
            None => {
                let console = unsafe { WTSGetActiveConsoleSessionId() };
                NativeCapture::probe(pin, console, self.consent.frames)
                    .map(|s| self.source = Some(s))
            }
        };
        if let Err(error) = result {
            self.retire(capture_failure(error));
            return false;
        }
        true
    }

    // Only capture may create the original binding. A permit check must find
    // an existing item and revalidate it, never bind from an input request.
    fn locate(
        &mut self,
        call: &Call<'_>,
        request: &Request,
        bind: bool,
    ) -> Result<Window, Failure> {
        if let Some(failure) = self.terminal {
            return Err(failure);
        }
        let target = match request {
            Request::Frame { target } => target,
            Request::Input { target, .. } | Request::ControlFrame { target }
                if self.consent.input || self.consent.messages =>
            {
                target
            }
            Request::Input { .. } | Request::ControlFrame { .. } => return Err(Failure::Denied),
            _ => return Err(Failure::Invalid),
        };
        let name = self.grant.target_exe(call, request)?;
        if let Some(bound) = self.bound {
            matches(bound, target)?;
        } else if !bind {
            return Err(Failure::Stale);
        }
        let scope = Scope {
            session: call.session,
            deadline: call.deadline,
            recheck: &|| call.recheck(),
        };
        let window = self
            .source
            .as_mut()
            .ok_or(Failure::Unavailable)?
            .locate(&scope, &name)
            .map_err(capture_failure)?;
        matches(window, target)?;
        if self.bound.is_some_and(|w| w != window) {
            return Err(Failure::Stale);
        }
        self.bound = Some(window);
        Ok(window)
    }

    pub(crate) fn closed_flag(
        &self,
        window: Window,
    ) -> Result<std::sync::Arc<std::sync::atomic::AtomicBool>, Failure> {
        self.source
            .as_ref()
            .and_then(|source| source.closed_flag(window))
            .ok_or(Failure::Stale)
    }

    pub(crate) fn verify(&mut self, call: &Call<'_>, request: &Request) -> Result<Window, Failure> {
        self.locate(call, request, false)
            .map_err(|failure| self.retire(failure))
    }

    pub(crate) fn capture(
        &mut self,
        call: &Call<'_>,
        request: &Request,
    ) -> Result<(Window, ReleasedFrame), Failure> {
        if !matches!(
            request,
            Request::Frame { .. } | Request::ControlFrame { .. }
        ) {
            return Err(Failure::Invalid);
        }
        let bound = self
            .locate(call, request, true)
            .map_err(|failure| self.retire(failure))?;
        let scope = Scope {
            session: call.session,
            deadline: call.deadline,
            recheck: &|| call.recheck(),
        };
        // NativeCapture verifies source QPC, process lifetime, physical client
        // area and closes frame/session/pool before returning ReleasedFrame.
        let result = self
            .source
            .as_mut()
            .ok_or(Failure::Unavailable)?
            .frame(&scope, bound.pid, bound.hwnd, bound.size);
        let frame = result.map_err(|error| self.retire(capture_failure(error)))?;
        let verified = self.verify(call, request)?;
        Ok((verified, frame))
    }

    pub(crate) fn handle(&mut self, call: &Call<'_>, request: &Request) -> Result<Reply, Failure> {
        let Request::Frame { target } = request else {
            return Err(Failure::Invalid);
        };
        let (_, frame) = self.capture(call, request)?;
        Ok(Reply::Frame {
            target: target.clone(),
            sequence: frame.sequence,
            png_base64: frame.png_base64,
        })
    }

    pub(crate) fn shutdown(&mut self) -> anyhow::Result<()> {
        if self.retire(Failure::Locked) == Failure::Unknown {
            return Err(Failure::Unknown.into());
        }
        Ok(())
    }
}

fn matches(window: Window, target: &Target) -> Result<(), Failure> {
    window
        .matches(target.pid, target.hwnd, target.size)
        .map_err(|_| Failure::Stale)
}
