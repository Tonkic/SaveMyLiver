//! Route a pinned request against fresh, adapter-owned evidence. This is a
//! capability check, not a lease, task review, or permission to send input.
//! Keep the original pin and provider with the task/run ID. Recheck under the
//! dispatch lock; never retry on another provider, session or desktop.
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// The default is for initial discovery only. A pin has no implicit fields.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum BackendKind {
    #[default]
    Native,
    Multi,
    Yomori,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ScriptProvider {
    Builtin,
    Yomori,
}

/// Preserve the wire type: the generation "7" is not the number 7.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(untagged)]
pub(crate) enum Id {
    Number(u64),
    Token(String),
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SessionKey {
    pub backend: BackendKind,
    /// Native: Windows child ID. Multi/Yomori: stable channel ID, never a name.
    pub session_id: Id,
    /// Supplied by the backend, never synthesized from a reusable session ID.
    pub session_generation: Id,
}

impl SessionKey {
    fn validate(&self) -> Result<()> {
        let valid = match (&self.backend, &self.session_id) {
            (BackendKind::Native, Id::Number(n)) => (1..u64::from(u32::MAX)).contains(n),
            (BackendKind::Multi | BackendKind::Yomori, Id::Token(id)) => crate::queue::token(id),
            _ => false,
        };
        ensure!(valid, "invalid backend session ID");
        let generation = match &self.session_generation {
            Id::Number(n) => *n != 0,
            Id::Token(token) => crate::queue::token(token),
        };
        ensure!(generation, "invalid session generation");
        Ok(())
    }

    // Count collisions before comparing the exact ID and generation. A stale
    // duplicate in the live inventory is not proof of a unique destination.
    fn same_slot(&self, other: &Self) -> bool {
        self.backend == other.backend
            && match (&self.session_id, &other.session_id) {
                (Id::Token(a), Id::Token(b)) => a.eq_ignore_ascii_case(b),
                (a, b) => a == b,
            }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Operation {
    Status,
    WindowList,
    D3d11,
    WindowInput,
    InvokeButton,
    WindowMessages,
    MoveRelative,
    TaskList(ScriptProvider),
    Run(ScriptProvider),
    Stop(ScriptProvider),
    Track(ScriptProvider),
}

/// One row of the live session list. Never deserialize capabilities from a
/// request. Unbound discovery (no generation yet) stays outside this list.
#[derive(Debug, Serialize)]
pub(crate) struct Runtime {
    session: SessionKey,
    available: BTreeSet<Operation>,
}

impl Runtime {
    /// `agent_verified` means the session endpoint was verified for this exact
    /// pin. Report only capabilities probed on that endpoint, not installed tools.
    pub(crate) fn new(
        session: SessionKey,
        agent_verified: bool,
        advertised: impl IntoIterator<Item = Operation>,
    ) -> Result<Self> {
        use Operation::*;
        session.validate()?;
        let mut available = BTreeSet::from([Status]);
        if agent_verified {
            // An agent cannot advertise another backend's script authority.
            let ops: BTreeSet<_> = advertised
                .into_iter()
                .filter(|op| match *op {
                    TaskList(provider) | Run(provider) | Stop(provider) | Track(provider) => {
                        matches!(
                            (session.backend, provider),
                            (BackendKind::Native, ScriptProvider::Builtin)
                                | (BackendKind::Yomori, ScriptProvider::Yomori)
                        )
                    }
                    _ => true,
                })
                .collect();
            let input = ops.contains(&D3d11) && ops.contains(&WindowInput);
            available.extend(ops.iter().copied().filter(|op| match *op {
                WindowInput | MoveRelative => input,
                InvokeButton | WindowMessages => input && session.backend == BackendKind::Native,
                // Do not start an unmonitorable run. Stopping or tracking an
                // existing run remains possible even if starting is disabled.
                Run(provider) => ops.contains(&Stop(provider)) && ops.contains(&Track(provider)),
                Status | WindowList | D3d11 | TaskList(_) | Stop(_) | Track(_) => true,
            }));
        }
        Ok(Self { session, available })
    }

    pub(crate) fn session(&self) -> &SessionKey {
        &self.session
    }
}

/// Resolve one exact operation. No search by label, sole available backend or
/// matching capabilities. The caller still verifies window, queue and run ID.
pub(crate) fn route<'a>(
    live: &'a [Runtime],
    pin: &SessionKey,
    operation: Operation,
) -> Result<&'a Runtime> {
    pin.validate()?;
    let mut matches = live.iter().filter(|row| row.session().same_slot(pin));
    let row = matches.next().context("backend session unavailable")?;
    ensure!(matches.next().is_none(), "ambiguous backend session");
    ensure!(row.session() == pin, "backend session identity changed");
    ensure!(
        row.available.contains(&operation),
        "backend operation unavailable: {operation:?}"
    );
    Ok(row)
}

#[cfg(test)]
mod tests;
