//! Human review never issues a control frame. Only the original child may answer.
use crate::{
    backend::SessionKey,
    session_agent::{Action, Failure, Target},
};
use std::{
    sync::mpsc::{Receiver, TryRecvError},
    time::{Duration, Instant},
};

pub(super) struct Step {
    pub id: String,
    pin: SessionKey,
    target: Target,
    action: Action,
    reply: Receiver<bool>,
    expires: Instant,
    approved: bool,
}
impl Step {
    pub fn new(pin: &SessionKey, target: Target, action: Action, reply: Receiver<bool>) -> Self {
        Self {
            id: uuid::Uuid::new_v4().simple().to_string(),
            pin: pin.clone(),
            target,
            action,
            reply,
            expires: Instant::now() + Duration::from_secs(45),
            approved: false,
        }
    }
    pub fn expired(&self) -> bool {
        Instant::now() >= self.expires
    }
    pub fn ready(&mut self, pin: &SessionKey, id: &str) -> Result<bool, Failure> {
        if self.expired() || &self.pin != pin || id != self.id {
            return Err(Failure::Stale);
        }
        if !self.approved {
            match self.reply.try_recv() {
                Ok(true) => {
                    self.approved = true;
                    self.expires = Instant::now() + Duration::from_secs(8);
                }
                Err(TryRecvError::Empty) => return Ok(false),
                _ => return Err(Failure::Denied),
            }
        }
        Ok(true)
    }
    pub fn permits_frame(&self, pin: &SessionKey, target: &Target) -> bool {
        self.approved && !self.expired() && &self.pin == pin && &self.target == target
    }
    pub fn consume(
        self,
        pin: &SessionKey,
        id: &str,
        target: &Target,
        action: &Action,
    ) -> Result<(), Failure> {
        if !self.approved
            || self.expired()
            || &self.pin != pin
            || self.id != id
            || &self.target != target
            || &self.action != action
        {
            return Err(Failure::Stale);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::Id;
    #[test]
    fn step_needs_a_fresh_local_answer_for_the_same_action() {
        let pin = SessionKey {
            backend: crate::backend::BackendKind::Native,
            session_id: Id::Number(7),
            session_generation: Id::Token("b".repeat(32)),
        };
        let target = Target {
            pid: 1,
            hwnd: 3,
            size: [32, 32],
        };
        let action = Action::Click { x: 1, y: 2 };
        for case in 0..7 {
            let (tx, rx) = std::sync::mpsc::channel();
            let mut s = Step::new(&pin, target.clone(), action.clone(), rx);
            let id = s.id.clone();
            assert_eq!(s.ready(&pin, &id), Ok(false));
            assert!(!s.permits_frame(&pin, &target));
            tx.send(case != 1).unwrap();
            if case == 1 {
                assert_eq!(s.ready(&pin, &id), Err(Failure::Denied));
                continue;
            }
            if case != 2 {
                assert_eq!(s.ready(&pin, &id), Ok(true));
                assert!(s.permits_frame(&pin, &target));
            }
            let mut key = pin.clone();
            let mut t = target.clone();
            let mut a = action.clone();
            match case {
                3 => key.session_generation = Id::Number(4),
                4 => t.pid += 1,
                5 => {
                    a = Action::Key {
                        vk: 87,
                        hold_ms: 60,
                    }
                }
                6 => s.expires = Instant::now(),
                _ => (),
            }
            assert_eq!(s.consume(&key, &id, &t, &a).is_ok(), case == 0);
        }
    }
}
