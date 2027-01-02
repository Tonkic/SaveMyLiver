use super::{
    Agent, Consent, Failure, Handler, Message, Receipt, Reply, Request, Runtime, SessionKey,
    Ticket, check_pair,
    identity::Process,
    native_pin,
    pipe::{MAX_REPLY, MAX_REQUEST, Pipe},
    valid_id,
};
use anyhow::{Result, ensure};
use std::{
    cell::Cell,
    time::{Duration, Instant},
};

const TIMEOUT: Duration = Duration::from_secs(5);

/// Blocking child worker, not a GUI event-loop callback. The local caller
/// verifies the native station and keeps revocation/expiry in `recheck`.
/// Hold the sole listener through shutdown, including uncertain release.
pub(crate) fn serve(
    child: u32,
    console: u32,
    consent: Consent,
    recheck: impl Fn() -> Result<()>,
    handler: &mut impl Handler,
) -> Result<()> {
    let mut agent = Agent::start(child, console, consent)?;
    let local = Process::local(child)?;
    // Even transient loss of local authority retires the generation.
    let retired = Cell::new(false);
    let live = || -> Result<()> {
        ensure!(!retired.get(), "分身代理已停止");
        local
            .verify(console)
            .and_then(|()| recheck())
            .inspect_err(|_| retired.set(true))
    };
    live()?;
    let pipe = Pipe::listen(child, &local)?;
    let worker = || -> Result<()> {
        let mut last_tick = Instant::now();
        loop {
            pipe.accept(&live, || {
                if !agent.locked {
                    handler.idle(&agent.session)?;
                    last_tick = Instant::now();
                }
                Ok(())
            })?;
            let was_locked = agent.locked;
            if let Ok(peer) = local.peer(pipe.raw(), console, true) {
                let check = || {
                    live()?;
                    peer.connected(pipe.raw(), console, true)
                };
                // Reject a bad connection without upgrading, retrying or
                // exposing diagnostic details to an unauthenticated peer.
                let _ = respond(&pipe, &mut agent, handler, &check);
            }
            pipe.disconnect()?;
            if agent.locked && !was_locked {
                handler.shutdown(&agent.session)?;
            }
            // A busy read-only client must not starve release checks. Never schedule
            // between a mutating request and its acknowledged receipt.
            if !agent.locked && last_tick.elapsed() >= Duration::from_millis(500) {
                live()?;
                handler.idle(&agent.session)?;
                last_tick = Instant::now();
            }
        }
    };
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(worker));
    handler.shutdown(&agent.session)?;
    match result {
        Ok(result) => result,
        Err(payload) => std::panic::resume_unwind(payload),
    }
}

pub(super) fn respond(
    pipe: &Pipe,
    agent: &mut Agent,
    handler: &mut impl Handler,
    check: &dyn Fn() -> Result<()>,
) -> Result<()> {
    let deadline = Instant::now() + TIMEOUT;
    let ticket = agent.issue();
    let bytes = serde_json::to_vec(&ticket)?;
    check()?;
    pipe.write(&bytes, MAX_REQUEST, deadline)?;
    let bytes = pipe.read(MAX_REQUEST, deadline)?;
    let mut effect = false;
    let result = match serde_json::from_slice::<Message>(&bytes) {
        Ok(message) => {
            effect = message.request.mutates();
            agent.dispatch(ticket.clone(), message, deadline, check, handler)
        }
        Err(_) => Err(Failure::Invalid),
    };
    let pending = effect && matches!(result, Ok(_) | Err(Failure::Unknown));
    let mut receipt = Receipt {
        ticket,
        result,
        ack: super::fresh_id(),
    };
    let sent = agent
        .encode_receipt(&mut receipt, pending, MAX_REPLY)
        .and_then(|payload| deliver(pipe, &payload, &receipt.ack, deadline, check));
    if let Err(error) = sent {
        agent.locked |= pending;
        return Err(error);
    }
    Ok(())
}

fn deliver(
    pipe: &Pipe,
    payload: &[u8],
    expected_ack: &str,
    deadline: Instant,
    check: &dyn Fn() -> Result<()>,
) -> Result<()> {
    check()?;
    pipe.write(payload, MAX_REPLY, deadline)?;
    let ack = pipe.read(MAX_REQUEST, deadline)?;
    ensure!(ack == expected_ack.as_bytes(), "缺少代理回执确认");
    Ok(())
}

/// Only discovery may proceed without an existing generation. No unverified
/// status fallback if the child is absent or has not granted access.
pub(crate) fn discover(
    child: u32,
    console: u32,
    recheck: impl Fn() -> Result<()>,
) -> Result<Runtime, Failure> {
    let (session, reply) = exchange(child, console, None, Request::Discover, recheck)?;
    let Reply::Capabilities(ops) = reply else {
        return Err(Failure::Invalid);
    };
    Runtime::new(session, true, ops).map_err(|_| Failure::Invalid)
}

/// Pin the exact original session (including for track/stop); do not discover
/// again to recover from a stale ticket or an unknown outcome.
pub(crate) fn request(
    child: u32,
    console: u32,
    pin: &SessionKey,
    request: Request,
    recheck: impl Fn() -> Result<()>,
) -> Result<Reply, Failure> {
    if !native_pin(pin, child) || matches!(request, Request::Discover) {
        return Err(Failure::Invalid);
    }
    exchange(child, console, Some(pin), request, recheck).map(|(_, reply)| reply)
}

fn exchange(
    child: u32,
    console: u32,
    pin: Option<&SessionKey>,
    request: Request,
    recheck: impl Fn() -> Result<()>,
) -> Result<(SessionKey, Reply), Failure> {
    let deadline = Instant::now() + TIMEOUT;
    check_pair(child, console).map_err(|_| Failure::Invalid)?;
    request.validate()?;
    let local = Process::local(console).map_err(|_| Failure::Denied)?;
    let live = || {
        local
            .verify(console)
            .and_then(|()| recheck())
            .map_err(|_| Failure::Stale)
    };
    live()?;
    let pipe = Pipe::open(child).map_err(|_| Failure::Unavailable)?;
    let peer = local
        .peer(pipe.raw(), child, false)
        .map_err(|_| Failure::Denied)?;
    let check = || {
        live()?;
        peer.connected(pipe.raw(), console, false)
            .map_err(|_| Failure::Stale)
    };
    check()?;
    let hello = pipe
        .read(MAX_REQUEST, deadline)
        .map_err(|_| Failure::Unavailable)?;
    let ticket: Ticket = serde_json::from_slice(&hello).map_err(|_| Failure::Invalid)?;
    if !native_pin(&ticket.session, child)
        || !valid_id(&ticket.request_id)
        || pin.is_some_and(|key| key != &ticket.session)
    {
        return Err(Failure::Stale);
    }
    let bytes = serde_json::to_vec(&Message {
        ticket: ticket.clone(),
        request: request.clone(),
    })
    .map_err(|_| Failure::Invalid)?;
    check()?;
    // Once writing begins, even a timeout may follow a completed effect.
    let lost = if request.mutates() {
        Failure::Unknown
    } else {
        Failure::Unavailable
    };
    pipe.write(&bytes, MAX_REQUEST, deadline)
        .map_err(|_| lost)?;
    let bytes = pipe.read(MAX_REPLY, deadline).map_err(|_| lost)?;
    let receipt: Receipt = serde_json::from_slice(&bytes).map_err(|_| lost)?;
    if receipt.ticket != ticket
        || !valid_id(&receipt.ack)
        || receipt
            .result
            .as_ref()
            .is_ok_and(|reply| !request.accepts(reply))
    {
        return Err(lost);
    }
    check().map_err(|_| lost)?;
    pipe.write(receipt.ack.as_bytes(), MAX_REQUEST, deadline)
        .map_err(|_| lost)?;
    Ok((ticket.session, receipt.result?))
}
