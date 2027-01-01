//! Owned by one local consent window and one agent generation. Never persist a
//! pipe callback or a client-provided generation in a background worker.
use crate::{
    backend::{BackendKind, Id, Operation, ScriptProvider::Builtin, SessionKey},
    session_agent::Consent,
};
use anyhow::{Result, ensure};
use std::sync::{
    Arc, OnceLock,
    atomic::{AtomicBool, Ordering},
};

struct State {
    child: u32,
    consent: Consent,
    pin: OnceLock<SessionKey>,
    fenced: AtomicBool,
    retired: AtomicBool,
    inspect: Box<dyn Fn() -> Result<()> + Send + Sync>,
}

#[derive(Clone)]
pub(crate) struct AutomationGrant(Arc<State>);

pub(super) struct Revoke(AutomationGrant);
impl Drop for Revoke {
    fn drop(&mut self) {
        self.0.revoke();
    }
}

impl AutomationGrant {
    pub(super) fn new(
        child: u32,
        consent: Consent,
        inspect: impl Fn() -> Result<()> + Send + Sync + 'static,
    ) -> Self {
        Self(Arc::new(State {
            child,
            consent,
            pin: OnceLock::new(),
            fenced: AtomicBool::new(false),
            retired: AtomicBool::new(false),
            inspect: Box::new(inspect),
        }))
    }

    pub(super) fn revoke_on_drop(&self) -> Revoke {
        Revoke(self.clone())
    }

    // A3 may request shutdown on an uncertain receipt while the listener
    // remains available for same-generation tracking and cleanup.
    pub(super) fn fence(&self) {
        self.0.fenced.store(true, Ordering::Release);
    }

    pub(super) fn revoke(&self) {
        self.0.retired.store(true, Ordering::Release);
    }

    pub(super) fn live(&self) -> Result<()> {
        let active = || !self.0.retired.load(Ordering::Acquire);
        ensure!(active(), "分身授权已撤销");
        (self.0.inspect)().inspect_err(|_| self.revoke())?;
        ensure!(active(), "分身授权已撤销");
        Ok(())
    }

    // Called only from Checked::probe with A3's server-issued session key.
    pub(super) fn bind(&self, pin: &SessionKey) -> Result<()> {
        ensure!(
            pin.backend == BackendKind::Native
                && pin.session_id == Id::Number(u64::from(self.0.child))
                && matches!(&pin.session_generation, Id::Token(id) if id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit())),
            "分身代理身份无效"
        );
        self.live()?;
        ensure!(
            self.0.pin.get_or_init(|| pin.clone()) == pin,
            "代理代次已变化"
        );
        Ok(())
    }

    /// Local continuing authority only. The caller still owns queue/lease and
    /// task review checks, and must use Call::recheck during a live request.
    pub(crate) fn check(&self, pin: &SessionKey, operation: Operation) -> Result<()> {
        use Operation::*;
        ensure!(self.0.pin.get() == Some(pin), "分身代理代次不符");
        let consent = self.0.consent;
        let allowed = match operation {
            TaskList(Builtin) | Run(Builtin) | Stop(Builtin) | Track(Builtin) => consent.scripts,
            WindowList | D3d11 => consent.frames,
            WindowInput | MoveRelative => consent.frames && consent.input,
            Status => true,
            _ => false,
        };
        ensure!(allowed, "未授权分身操作");
        self.live()?;
        if matches!(operation, Run(_) | WindowInput | MoveRelative) {
            ensure!(!self.0.fenced.load(Ordering::Acquire), "分身仍有未决操作");
        }
        Ok(())
    }
}
