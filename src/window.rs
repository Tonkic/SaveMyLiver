//! Composition boundary for a single, pinned controller request.
mod align;
pub(crate) mod checkpoint;
mod commands;
mod direct;
mod geometry;
mod handoff;
mod input;
mod lifecycle;
mod motion;
pub(crate) mod native;
mod navigate;
mod observe;
#[cfg(test)]
mod recognition_tests;
mod recording;
mod runtime;
mod screens;
mod sequence;
mod tracking;
mod trigger;
mod wait;

use crate::{
    binding,
    channel::{channel_ready, channel_snapshot},
    frames::{self, Target, Transport},
    modules::Program,
    queue::{self, Access},
    yomori::Local,
};
use anyhow::{Result, ensure};
use serde_json::Value;
#[cfg(test)]
pub(crate) use {commands::normalize_key_v2, input::click};

pub(crate) fn exploration_target(args: &Value) -> Result<(Target, Value)> {
    let root = crate::local_paths::home()?;
    let api = Local::new()?;
    let mut t = binding::observe(&root, &api, args, None)?;
    ensure!(
        t.process_exe.is_some() && t.window_ref.is_some() && t.window_identity.is_some(),
        "bound game window required"
    );
    channel_ready(&api, &t.channel_id, Access::Observe)?;
    lifecycle::verify_input_target(&api, &t, &api.protocol()?)?;
    t.transport = Transport::D3d11;
    let generation = frames::with_source(&api, &t, false, [0, 0, 8, 8], |src| {
        Ok(src.next()?.meta["sessionGeneration"].clone())
    })?;
    ensure!(
        generation.as_u64().is_some() || generation.as_str().is_some_and(|s| !s.is_empty()),
        "missing session generation"
    );
    Ok((t, generation))
}

pub(crate) fn run(name: &str, args: &Value) -> Result<Value> {
    route(name, args, None, None)
}

pub(crate) fn run_program(name: &str, args: &Value, trial: Program) -> Result<Value> {
    ensure!(
        matches!(name, "event_execute" | "event_watch")
            && args.get("alternatives").is_none()
            && args.get("candidate").is_none(),
        "unbound trial"
    );
    route(name, args, Some(trial), None)
}

pub(crate) fn resume(binding: &Value) -> Result<Value> {
    let (request, saved) = checkpoint::reviewed_request(binding)?;
    route("event_execute", &request, None, Some(saved))
}

fn route(
    name: &str,
    args: &Value,
    trial: Option<Program>,
    continuation: Option<checkpoint::Saved>,
) -> Result<Value> {
    let root = crate::local_paths::home()?;
    let full = crate::local_paths::access::is_full_access_in(&root)?;
    if args["adaptive_contrast"] == true {
        ensure!(
            args.get("digest").is_some()
                && (name != "event_execute" || (args["confirm_input"] == true && full)),
            "adaptive contrast requires a digest and explicit full-mode input confirmation"
        );
    }
    if name == "game_input" && args.get("handoff").is_some() {
        ensure!(
            full && args["auto_connect"] == false
                && args.get("channel").is_none()
                && args.get("target").is_none()
                && args["process_exe"].is_string()
                && args["force"] != true
                && args["allow_busy_queue"] != true
                && !crate::exploration_evidence::active(),
            "handoff requires full, exact channel_id, process_exe and auto_connect:false; no force or parallel input"
        );
        queue::id(&args["channel_id"])?;
    }
    let api = Local::new()?;
    let t = binding::resolve_target(&root, &api, args, full)?;
    if crate::exploration_evidence::active() {
        crate::exploration_evidence::verify(
            &t.channel_id,
            t.window_ref.as_deref(),
            t.size,
            t.client_origin,
        )?;
    }
    match name {
        "game_input" => direct::execute(&root, &api, &t, args),
        "game_align" => align::execute(&root, &api, &t, args),
        "game_navigate" => navigate::execute(&root, &api, &t, args),
        "event_watch" | "event_execute" => runtime::Bound {
            root: &root,
            api: &api,
            target: &t,
            full,
        }
        .execute(name, args, trial, continuation),
        "game_observe" => {
            let snapshot = channel_snapshot(&api, &t.channel_id, Access::Observe)?;
            screens::execute(&root, &api, &t, &snapshot, args)
        }
        "game_view" | "event_handoff" | "game_wait" | "event_record" => {
            channel_ready(&api, &t.channel_id, Access::Observe)?;
            match name {
                "game_wait" => wait::execute(&root, &api, &t, args),
                "event_record" => recording::sample(&api, &t, args),
                _ => crate::vision::capture(&api, &t, args),
            }
        }
        _ => anyhow::bail!("unsupported window operation"),
    }
}
