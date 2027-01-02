//! Explicit script providers shared by the native child agent and the host.
//!
//! This module is an adapter, not a second scheduler. Native runs are pinned to
//! the agent generation and the reviewed task digest. Unknown effects remain
//! unknown; only an explicit settle call may clear the local run ownership.

mod client;
#[cfg(any(windows, test))]
mod watch;
pub(crate) use client::execute;

#[cfg(windows)]
pub(crate) use agent::AgentScripts;
#[cfg(windows)]
mod agent {
    use crate::{
        backend::{Operation, ScriptProvider, SessionKey},
        native_session::AutomationGrant,
        script_engine::{Engine, Report, State, Task},
        session_agent::{Call, Consent, Failure, Release, Reply, Request, RunState},
    };
    use anyhow::{Context, Result, bail, ensure};

    /// Handler used inside the explicitly approved Windows native child session.
    ///
    /// `Engine` is deliberately created on the first request after the agent has
    /// bound the session generation. Dropping or fencing this handler never clears
    /// the engine's durable pending marker.
    pub(crate) struct AgentScripts {
        consent: Consent,
        grant: AutomationGrant,
        approved: Vec<Task>,
        engine: Option<Engine>,
        pin: Option<SessionKey>,
        active_run: Option<String>,
    }

    impl AgentScripts {
        pub(crate) fn new(consent: Consent, grant: AutomationGrant, approved: Vec<Task>) -> Self {
            Self {
                consent,
                grant,
                approved,
                engine: None,
                pin: None,
                active_run: None,
            }
        }

        fn ensure_engine(&mut self, pin: &SessionKey) -> Result<&mut Engine> {
            ensure!(self.consent.scripts, "未授权分身脚本");
            if self.pin.as_ref().is_some_and(|bound| bound != pin) {
                bail!("分身代理代次已变化");
            }
            if self.pin.is_none() {
                self.pin = Some(pin.clone());
            }
            if self.engine.is_none() {
                let grant = self.grant.clone();
                let approved = self.approved.clone();
                self.engine = Some(Engine::new(pin, approved, move |key, operation| {
                    grant.check(key, operation)
                })?);
            }
            self.engine.as_mut().context("分身脚本引擎不可用")
        }

        fn operations(&self) -> Vec<Operation> {
            if !self.consent.scripts {
                return Vec::new();
            }
            vec![
                Operation::TaskList(ScriptProvider::Builtin),
                Operation::Run(ScriptProvider::Builtin),
                Operation::Track(ScriptProvider::Builtin),
                Operation::Stop(ScriptProvider::Builtin),
            ]
        }

        fn run_reply(report: Report) -> Reply {
            let state = match report.state {
                State::Running => RunState::Running,
                State::Stopping => RunState::Stopping,
                State::Exited if report.exit_code != Some(0) => RunState::Failed,
                State::Exited | State::Stopped => RunState::Ended,
                State::Unknown => RunState::Unknown,
            };
            let release = if matches!(state, RunState::Unknown) {
                Release::Unknown
            } else {
                // A process-tree exit is not a release proof. The handler keeps the
                // run busy until settle() receives an independent release check.
                Release::Held
            };
            Reply::Run {
                run_id: report.run_id,
                state,
                release,
            }
        }

        pub(crate) fn probe(&mut self, pin: &SessionKey) -> Vec<Operation> {
            if self.pin.as_ref().is_some_and(|bound| bound != pin)
                || self
                    .grant
                    .check(pin, Operation::TaskList(ScriptProvider::Builtin))
                    .is_err()
            {
                return Vec::new();
            }
            if self.approved.is_empty() || self.ensure_engine(pin).is_err() {
                return Vec::new();
            }
            self.operations()
        }

        fn operation(request: &Request) -> Operation {
            match request {
                Request::TaskList => Operation::TaskList(ScriptProvider::Builtin),
                Request::Run { .. } => Operation::Run(ScriptProvider::Builtin),
                Request::Track { .. } => Operation::Track(ScriptProvider::Builtin),
                Request::Stop { .. } => Operation::Stop(ScriptProvider::Builtin),
                _ => Operation::Status,
            }
        }

        pub(crate) fn check_list(
            &mut self,
            pin: &SessionKey,
            tasks: &[crate::session_agent::Task],
        ) -> Result<()> {
            let approved = self.ensure_engine(pin)?.tasks(pin)?;
            ensure!(
                tasks.iter().all(|item| approved
                    .iter()
                    .any(|t| t.task_id == item.task_id && t.digest == item.digest)),
                "队列中有任务未核准或已变化"
            );
            Ok(())
        }

        pub(crate) fn start_task(
            &mut self,
            pin: &SessionKey,
            id: &str,
            digest: &str,
            check: impl Fn() -> Result<()>,
        ) -> Result<Report> {
            ensure!(!self.busy(), "分身仍有任务");
            let report = self.ensure_engine(pin)?.start(pin, id, digest, || {
                crate::local_paths::access::require_full_access()?;
                check()
            })?;
            self.active_run = Some(report.run_id.clone());
            Ok(report)
        }

        pub(crate) fn progress(&mut self, pin: &SessionKey, run: &str) -> Result<Report> {
            ensure!(self.active_run.as_deref() == Some(run), "运行实例已变化");
            self.ensure_engine(pin)?.track(pin, run)
        }

        pub(crate) fn handle(
            &mut self,
            call: &Call<'_>,
            request: Request,
        ) -> Result<Reply, Failure> {
            let operation = Self::operation(&request);
            self.grant
                .check(call.session, operation)
                .map_err(|_| Failure::Denied)?;
            call.recheck().map_err(|_| Failure::Stale)?;
            if let Request::Stop { run_id } | Request::Track { run_id } = &request
                && self.active_run.as_ref() != Some(run_id)
            {
                return Err(Failure::Stale);
            }
            let pin = call.session.clone();
            let reply = match request {
                Request::TaskList => {
                    let engine = self.ensure_engine(&pin).map_err(|_| Failure::Unavailable)?;
                    Reply::Tasks(
                        engine
                            .tasks(&pin)
                            .map_err(|_| Failure::Unavailable)?
                            .into_iter()
                            .map(|task| crate::session_agent::Task {
                                task_id: task.task_id,
                                digest: task.digest,
                            })
                            .collect(),
                    )
                }
                Request::Run { task_id, digest } => {
                    if self.busy() {
                        return Err(Failure::Busy);
                    }
                    let report = self
                        .start_task(&pin, &task_id, &digest, || call.recheck())
                        .map_err(|_| Failure::Unavailable)?;
                    Self::run_reply(report)
                }
                Request::Track { run_id } => {
                    let engine = self.ensure_engine(&pin).map_err(|_| Failure::Unavailable)?;
                    Self::run_reply(engine.track(&pin, &run_id).map_err(|_| Failure::Unknown)?)
                }
                Request::Stop { run_id } => {
                    let engine = self.ensure_engine(&pin).map_err(|_| Failure::Unknown)?;
                    Self::run_reply(
                        engine
                            .stop(&pin, &run_id, || call.recheck())
                            .map_err(|_| Failure::Unknown)?,
                    )
                }
                _ => return Err(Failure::Unsupported),
            };
            call.recheck().map_err(|_| Failure::Unknown)?;
            Ok(reply)
        }

        /// Clear a run only after the caller has independently proved the process
        /// tree, queue/input lease and resource ownership are released.
        pub(crate) fn settle(
            &mut self,
            pin: &SessionKey,
            run_id: &str,
            verify_release: impl FnOnce() -> Result<()>,
        ) -> Result<()> {
            ensure!(self.active_run.as_deref() == Some(run_id), "运行实例已变化");
            self.grant
                .check(pin, Operation::Track(ScriptProvider::Builtin))?;
            self.ensure_engine(pin)?
                .settle(pin, run_id, verify_release)?;
            self.active_run = None;
            Ok(())
        }

        pub(crate) fn busy(&self) -> bool {
            self.active_run.is_some()
        }

        pub(crate) fn shutdown(&mut self, pin: &SessionKey) -> Result<()> {
            let Some(run_id) = self.active_run.clone() else {
                return Ok(());
            };
            let grant = self.grant.clone();
            let engine = self.ensure_engine(pin)?;
            // A shutdown may request one stop, but it cannot convert that request
            // or a single empty-process observation into release. Leave busy and
            // the durable marker intact for the next explicit settlement.
            let _ = engine.stop(pin, &run_id, || {
                grant.check(pin, Operation::Stop(ScriptProvider::Builtin))
            });
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn adapter_never_guesses_a_legacy_route_or_trusts_full() {
        assert!(execute("script_run", &json!({"action":"help"})).is_err());
        let mut args = json!({"provider":"builtin","action":"start","task_id":"safe","digest":"a".repeat(64),
            "session":{"backend":"native","session_id":2,"session_generation":"a".repeat(32)}});
        assert!(
            execute("script_run", &args)
                .unwrap_err()
                .to_string()
                .contains("confirm_input")
        );
        args["full"] = json!(true);
        assert!(
            execute("script_run", &args)
                .unwrap_err()
                .to_string()
                .contains("unexpected")
        );
    }

    #[test]
    fn builtin_requires_explicit_session() {
        let error = execute(
            "script_tasks",
            &json!({"provider": "builtin", "action": "list"}),
        )
        .expect_err("missing session must reject");
        assert!(error.to_string().contains("native session"));
    }

    #[test]
    fn unsupported_provider_never_reaches_a_client() {
        for (name, args) in [
            (
                "script_tasks",
                json!({"provider":"automas","action":"scripts"}),
            ),
            (
                "script_run",
                json!({"provider":"automas","action":"start","channel_id":"a"}),
            ),
            ("script_patrol", json!({"provider":null,"action":"status"})),
        ] {
            let error = execute(name, &args).unwrap_err();
            assert!(error.to_string().contains("script provider"));
        }
    }

    #[test]
    fn builtin_rejects_other_backends_and_legacy_channel_selectors() {
        let mut args = json!({"provider":"builtin","action":"list",
            "session":{"backend":"native","session_id":2,"session_generation":"a".repeat(32)}});
        for backend in ["yomori", "multi"] {
            args["session"]["backend"] = json!(backend);
            let error = execute("script_tasks", &args).unwrap_err();
            assert!(error.to_string().contains("invalid native session"));
        }
        args["session"]["backend"] = json!("native");
        args["channel_id"] = json!("a");
        let error = execute("script_tasks", &args).unwrap_err();
        assert!(
            error
                .to_string()
                .contains("unexpected script provider field")
        );
    }
}
