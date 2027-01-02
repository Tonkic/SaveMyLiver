//! A separate opt-in native child service. Never start this from windows.v1,
//! inventory consent, an incoming request, or an unverified command line.
//! The caller owns local confirmation, revocation/expiry, and the WTS station
//! check on both ends. Return Err from the repeated check to retire the agent.
//! Cross-account multi needs its own authenticated principal mapping and ACL;
//! it must not disable the same-user check or reinterpret a native pin.

use crate::backend::{self, BackendKind, Id, Operation, Runtime, ScriptProvider, SessionKey};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::time::Instant;

mod protocol;
pub(crate) use protocol::*;
#[cfg(windows)]
mod identity;
#[cfg(windows)]
mod pipe;
#[cfg(windows)]
mod transport;
#[cfg(windows)]
pub(crate) use transport::{discover, request, serve};

/// Construct only from explicit, local consent in the child. No wire codec.
#[derive(Clone, Copy, Default)]
pub(crate) struct Consent {
    pub scripts: bool,
    pub frames: bool,
    pub input: bool,
    pub messages: bool,
}

impl Consent {
    pub(crate) fn allows(self, operation: Operation, locked: bool) -> bool {
        use Operation::*;
        use ScriptProvider::Builtin;
        match operation {
            Status => true,
            TaskList(Builtin) | Track(Builtin) | Stop(Builtin) => self.scripts,
            Run(Builtin) => self.scripts && !locked,
            WindowList | D3d11 => self.frames,
            WindowInput => self.frames && (self.input || self.messages) && !locked,
            InvokeButton => self.frames && self.input && !locked,
            WindowMessages => self.frames && self.messages && !locked,
            _ => false,
        }
    }
}

/// Application callbacks must be bounded. Enqueue, don't wait for task exit.
/// Recheck *under* the application's dispatch lock just before any effect.
/// Background work needs its own continuing session/lease checks. A read-only
/// frame sequence is never an input permit. Do not persist the callback.
pub(crate) struct Call<'a> {
    pub session: &'a SessionKey,
    pub request_id: &'a str,
    pub deadline: Instant,
    check: &'a dyn Fn() -> Result<()>,
}

impl Call<'_> {
    pub(crate) fn recheck(&self) -> Result<()> {
        ensure!(Instant::now() < self.deadline, "代理请求已过期");
        (self.check)()?;
        ensure!(Instant::now() < self.deadline, "代理请求已过期");
        Ok(())
    }
}

/// The implementation owns local task review/digest and run ownership,
/// queue, window, control-frame and release checks, plus durable pending state.
/// A definite error means *not dispatched*. Return Unknown for any doubt.
pub(crate) trait Handler {
    fn probe(&mut self, session: &SessionKey) -> Vec<Operation>;
    /// Service already acknowledged work, never as a side effect of a read request.
    #[cfg(windows)]
    fn idle(&mut self, _session: &SessionKey) -> Result<()> {
        Ok(())
    }
    fn handle(&mut self, call: &Call<'_>, request: Request) -> Result<Reply, Failure>;
    /// Stop accepting effects, cancel owned work and verify release. Called on
    /// uncertainty and again at shutdown; must be idempotent. Never clear an
    /// unresolved marker merely because this generation is going away.
    fn shutdown(&mut self, session: &SessionKey) -> Result<()>;
}

// Only the controller may be elevated. The ordinary child never inherits
// the controller token; the client opens the pipe with SECURITY_ANONYMOUS.
fn endpoint_roles(controller: u32, child: u32) -> bool {
    matches!(controller, 0 | 1) && child == 0
}

fn check_pair(child: u32, console: u32) -> Result<()> {
    ensure!(
        child != console && [child, console].iter().all(|id| (1..u32::MAX).contains(id)),
        "代理仅支持已核验的独立原生分身"
    );
    Ok(())
}

fn fresh_id() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

fn native_pin(pin: &SessionKey, child: u32) -> bool {
    pin.backend == BackendKind::Native
        && pin.session_id == Id::Number(u64::from(child))
        && matches!(&pin.session_generation, Id::Token(s) if valid_id(s))
}

fn valid_id(value: &str) -> bool {
    value.len() == 32 && value.bytes().all(|b| b.is_ascii_hexdigit())
}

// The server issues exactly one random ticket per authenticated connection.
// No reconnect, retry, implicit generation change, or replay cache eviction.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
struct Ticket {
    session: SessionKey,
    request_id: String,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Message {
    ticket: Ticket,
    request: Request,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Receipt {
    ticket: Ticket,
    result: Result<Reply, Failure>,
    // Generated after dispatch so a client cannot pre-acknowledge a result.
    ack: String,
}

struct Agent {
    session: SessionKey,
    consent: Consent,
    locked: bool,
}

impl Agent {
    fn start(child: u32, console: u32, consent: Consent) -> Result<Self> {
        check_pair(child, console)?;
        ensure!(consent.scripts || consent.frames, "未在分身内授权代理");
        ensure!(
            !(consent.input || consent.messages) || consent.frames,
            "输入需要分身帧授权"
        );
        Ok(Self {
            session: SessionKey {
                backend: BackendKind::Native,
                session_id: Id::Number(u64::from(child)),
                session_generation: Id::Token(fresh_id()),
            },
            consent,
            locked: false,
        })
    }

    fn issue(&self) -> Ticket {
        Ticket {
            session: self.session.clone(),
            request_id: fresh_id(),
        }
    }

    // A permit may have been issued before its image was found too large.
    // Never turn an uncertain effect into a retryable read error.
    fn encode_receipt(
        &mut self,
        receipt: &mut Receipt,
        pending: bool,
        limit: usize,
    ) -> Result<Vec<u8>> {
        let payload = serde_json::to_vec(receipt)?;
        if payload.len() <= limit {
            return Ok(payload);
        }
        self.locked |= pending;
        receipt.result = Err(if pending {
            Failure::Unknown
        } else {
            Failure::Unavailable
        });
        Ok(serde_json::to_vec(receipt)?)
    }

    fn dispatch(
        &mut self,
        ticket: Ticket,
        message: Message,
        deadline: Instant,
        check: &dyn Fn() -> Result<()>,
        handler: &mut impl Handler,
    ) -> Result<Reply, Failure> {
        if ticket.session != self.session || message.ticket != ticket {
            return Err(Failure::Stale);
        }
        let request = message.request;
        request.validate()?;
        let op = request.operation();
        if !self.consent.allows(op, false) {
            return Err(Failure::Denied);
        }
        if !self.consent.allows(op, self.locked) {
            return Err(Failure::Locked);
        }
        let call = Call {
            session: &self.session,
            request_id: &ticket.request_id,
            deadline,
            check,
        };
        if !valid_id(call.request_id) {
            return Err(Failure::Invalid);
        }
        call.recheck().map_err(|_| Failure::Stale)?;
        let ops = handler
            .probe(call.session)
            .into_iter()
            .filter(|&op| self.consent.allows(op, self.locked))
            .collect::<std::collections::BTreeSet<_>>();
        let runtime = Runtime::new(self.session.clone(), true, ops.iter().copied())
            .map_err(|_| Failure::Stale)?;
        let supported = |operation| {
            backend::route(std::slice::from_ref(&runtime), &self.session, operation).is_ok()
        };
        call.recheck().map_err(|_| Failure::Stale)?;
        if matches!(request, Request::Discover) {
            return Ok(Reply::Capabilities(
                ops.into_iter().filter(|&op| supported(op)).collect(),
            ));
        }
        if !supported(op) {
            return Err(Failure::Unsupported);
        }
        let reply = handler.handle(&call, request.clone());
        let result = match reply {
            Ok(reply) if !request.accepts(&reply) => {
                // Even a misbehaving read handler cannot smuggle a permit
                // out through an ordinary frame or leave it silently live.
                self.locked |= matches!(reply, Reply::ControlFrame { .. });
                Err(Failure::Unknown)
            }
            result => result,
        };
        if matches!(
            &result,
            Ok(Reply::Run {
                release: Release::Unknown,
                ..
            } | Reply::Run {
                state: RunState::Unknown,
                ..
            })
        ) {
            self.locked = true;
        }
        if call.recheck().is_err() || matches!(result, Err(Failure::Unknown)) {
            self.locked |= request.mutates();
            return Err(Failure::Unknown);
        }
        result
    }
}

#[cfg(test)]
mod tests;
