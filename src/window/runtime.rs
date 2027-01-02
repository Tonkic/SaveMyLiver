//! Compose one activity with one pinned target. No other route may open this control scope.
mod dispatch;
mod observation;
mod programs;

use super::{
    checkpoint, handoff,
    input::{Input, V2InputTarget, with_input_mode},
    lifecycle, sequence,
};
use crate::{
    channel::channel_ready,
    dispatch::{dispatch_guard_for, dispatch_lock_for, input_pending_path},
    frames::{self, Target},
    modules::{Cursor, Program, activity, execution},
    monitor::Run,
    queue::{self, Access},
    yomori::Local,
};
use anyhow::{Result, ensure};
use serde_json::Value;
use std::{
    path::Path,
    time::{Duration, Instant},
};

// One scoped borrow covers the observation and dispatch sides. Neither can replace the frame
// source or outlive the lane lock. STOP and cancellation are checked inside sequences as well.
struct Session<'a, 'stream, 'lease> {
    target: &'a Target,
    access: Access,
    monitor: &'a mut Run,
    progress: &'a mut checkpoint::Progress,
    saved: Option<&'a checkpoint::Saved>,
    source: &'a mut frames::Source<'stream>,
    input: &'a mut Input<'lease, Local>,
    check: &'a dyn Fn() -> Result<()>,
    eligible: bool,
    trial: bool,
    needs_hold: bool,
    frames: u32,
}

pub(super) struct Bound<'a> {
    pub root: &'a Path,
    pub api: &'a Local,
    pub target: &'a Target,
    pub full: bool,
}

impl Bound<'_> {
    fn lock(&self, live: bool) -> Result<(std::fs::File, std::path::PathBuf)> {
        let ch = &self.target.channel_id;
        if live {
            let permit = dispatch_guard_for(self.root, Some(ch))?;
            crate::dispatch::require_update_settled(self.root)?;
            return Ok(permit);
        }
        // A watch only owns a consistent lane snapshot, never the right to send input.
        let lock = dispatch_lock_for(self.root, Some(ch))?;
        if self.full {
            crate::channel::prepare_mode(self.api, ch, true)?;
            channel_ready(self.api, ch, Access::Observe)?;
        } else {
            channel_ready(self.api, ch, Access::WatchIdle)?;
        }
        Ok((lock, input_pending_path(self.root, Some(ch))))
    }

    pub(super) fn execute(
        self,
        name: &str,
        args: &Value,
        trial: Option<Program>,
        continuation: Option<checkpoint::Saved>,
    ) -> Result<Value> {
        let live = name == "event_execute";
        let experimental = trial.is_some();
        let adaptive = args["adaptive_contrast"] == true;
        let (_lock, guard) = self.lock(live)?;
        let Self {
            root,
            api,
            target: t,
            full,
        } = self;
        if !live && let Some(choices) = args["alternatives"].as_array() {
            ensure!(
                !experimental && continuation.is_none(),
                "alternatives require a regular watch"
            );
            return programs::alternatives(api, t, args, choices, adaptive);
        }
        let key = queue::id(&args["pack"])?;
        let program = programs::load(key, args, trial, live, full, adaptive)?;
        let limits = activity::authorize(
            &program,
            args,
            t.size,
            t.approved.get(key).map(String::as_str),
            full,
            live,
        )?;
        let access = Access::Input {
            allow_parallel: limits.allow_busy_queue,
        };
        let mut cursor = Cursor::tracking(&program, experimental && live)?;
        let previous = if let Some(saved) = &continuation {
            ensure!(
                live && full
                    && !experimental
                    && crate::local_paths::access::enabled()?
                    && !crate::exploration_evidence::active()
                    && !crate::dispatch::patrol_path(root, &t.channel_id).try_exists()?,
                "activity return not allowed"
            );
            saved.verify(t, api.port, &program)?;
            lifecycle::verify_return(api, t)?;
            checkpoint::restore_saved(&mut cursor, saved)?
        } else {
            None
        };
        let area = cursor.step_area(previous)?;
        let stop = root.join("STOP");
        ensure!(!stop.try_exists()?, "stopped");
        let fallback = !experimental
            && args.get("candidate").is_none()
            && crate::local_paths::access::enabled()?;
        if live {
            if continuation.is_none() {
                crate::channel::prepare_mode(api, &t.channel_id, full)?;
            }
            channel_ready(api, &t.channel_id, access)?;
        }
        let proto = api.protocol()?;
        if live {
            ensure!(
                continuation.is_none() || proto.window_input_v1,
                "original control binding required"
            );
            sequence::preflight(
                &program,
                proto.window_input_v1,
                args["confirm_input"] == true
                    && args["digest"] == program.digest
                    && !limits.ignore_loop
                    && t.process_exe.is_some(),
            )
            .map_err(|err| anyhow::anyhow!("SML_SEQUENCE_PREFLIGHT: {err}"))?;
            ensure!(
                !experimental || proto.window_input_v1,
                "trial requires control binding and separate release receipts"
            );
        }
        let v2_target = if live && !proto.window_input_v1 && proto.input_v2 {
            lifecycle::verify_input_target(api, t, &proto)?;
            Some(V2InputTarget::bound(t, &proto))
        } else {
            None
        };
        let monitor_key = if experimental {
            format!(
                "trial-{}",
                crate::exploration_evidence::hash(
                    format!("{}:{}", t.channel_id, program.digest).as_bytes()
                )
            )
        } else {
            t.alias.clone()
        };
        // Serialize the final decision with event_repair, not the entire run.
        let decision = continuation
            .as_ref()
            .map(checkpoint::Saved::claim)
            .transpose()?;
        let mut monitor = Run::begin(&monitor_key, name, key, &program.digest)?;
        drop(decision);
        if let Some(saved) = &continuation {
            saved.link(&mut monitor);
        }
        monitor.set_cache_frames(args["cache_frames"] == true);
        monitor.area(area);
        let cancel = monitor.cancel_path()?;
        let eligible = live
            && full
            && fallback
            && proto.window_input_v1
            && continuation.is_none()
            && limits.segments == 1
            && !adaptive
            && !limits.allow_busy_queue
            && !limits.ignore_loop
            && !crate::exploration_evidence::active();
        let mut progress = checkpoint::Progress::default();
        let deadline = continuation.as_ref().map_or_else(
            || Instant::now() + Duration::from_secs(limits.timeout_secs),
            |s| s.deadline,
        );
        let check = || -> Result<()> {
            crate::exploration_evidence::check()?;
            ensure!(!cancel.try_exists()?, "cancelled by user");
            ensure!(
                Instant::now() < deadline && !stop.try_exists()?,
                "stopped or expired"
            );
            Ok(())
        };
        let rules = execution::Rules {
            live,
            segments: limits.segments,
            root_budget: program.graphs[key].budget,
            ignore_loop: limits.ignore_loop,
            reviewed_entry: experimental.then_some(&args["reviewed_entry"]),
        };
        let result = frames::with_source(api, t, live, area, |source| {
            let transport = source.transport_name();
            let needs_hold = live
                && program
                    .graphs
                    .values()
                    .flat_map(|g| &g.nodes)
                    .flat_map(|n| &n.sequence)
                    .any(|a| a.release_when.is_some());
            let start = Instant::now();
            with_input_mode(
                api,
                &guard,
                v2_target,
                eligible || continuation.is_some(),
                |input| {
                    let mut session = Session {
                        target: t,
                        access,
                        monitor: &mut monitor,
                        progress: &mut progress,
                        saved: continuation.as_ref(),
                        source,
                        input,
                        check: &check,
                        eligible,
                        trial: experimental && live,
                        needs_hold,
                        frames: 0,
                    };
                    let report = execution::drive(cursor, previous, rules, &mut session)?;
                    Ok(handoff::response(
                        report,
                        session.monitor,
                        if live { "live" } else { "watch" },
                        transport,
                        session.frames,
                        start,
                    ))
                },
            )
        });
        // A continuation can only be offered after both scopes have closed successfully.
        handoff::Completion {
            root,
            guard: &guard,
            stop: &stop,
            cancel: &cancel,
            target: t,
            port: api.port,
            deadline,
            candidate: args.get("candidate"),
            fallback,
            eligible,
        }
        .finish(monitor, result, continuation, progress)
    }
}
