//! Composition root of the opt-in child service. A single pipe worker owns
//! every dispatch and the capture apartment. No UI or MCP client holds a lease.
use crate::{
    backend::SessionKey,
    session_agent::{Failure, Request},
};
use anyhow::{Result, ensure};
use std::sync::mpsc::{Receiver, TryRecvError};

mod batch;
mod step;
#[cfg(windows)]
mod worker;
#[cfg(windows)]
pub(crate) use worker::offer;
#[cfg(test)]
mod tests;

fn check_owner(request: &Request, scripts: bool, controls: bool) -> Result<(), Failure> {
    match request {
        Request::Run { .. } | Request::Queue { .. } if scripts || controls => Err(Failure::Busy),
        Request::ControlFrame { .. }
        | Request::Input { .. }
        | Request::ReviewStep { .. }
        | Request::ApplyStep { .. }
            if scripts =>
        {
            Err(Failure::Busy)
        }
        _ => Ok(()),
    }
}

// Only the local child UI holds the sender. Nothing from the request can
// manufacture an acknowledgement, including an exit code or a new agent pin.
struct Review {
    pin: SessionKey,
    run: String,
    answer: Receiver<bool>,
}

impl Review {
    fn new(pin: &SessionKey, run: &str, answer: Receiver<bool>) -> Self {
        Self {
            pin: pin.clone(),
            run: run.to_owned(),
            answer,
        }
    }

    fn ready(&mut self, pin: &SessionKey, run: &str) -> Result<bool> {
        ensure!(self.pin == *pin && self.run == run, "分身或运行实例已变化");
        match self.answer.try_recv() {
            Ok(true) => Ok(true),
            Err(TryRecvError::Empty) => Ok(false),
            Ok(false) | Err(TryRecvError::Disconnected) => anyhow::bail!("未在分身内确认释放"),
        }
    }
}
