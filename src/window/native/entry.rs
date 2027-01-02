//! Policy shared by the pinned MCP entry and offline boundary tests.
use super::control::check_action;
use crate::{
    backend::{BackendKind, Id, SessionKey},
    dispatch,
    modules::Program,
    session_agent::{Action, Failure, Reply, Target, TargetInfo},
};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{
    fs::{self, File},
    path::{Path, PathBuf},
};

pub(super) struct Selection<'a> {
    pub pin: SessionKey,
    pub exe: &'a str,
    pub lane: String,
}

impl<'a> Selection<'a> {
    pub(super) fn parse(name: &str, args: &'a Value) -> Result<Self> {
        let fields = args.as_object().context("expected native arguments")?;
        ensure!(
            fields.keys().all(|key| match key.as_str() {
                "session" | "process_exe" => true,
                "action" => name == "game_input",
                "pack" | "digest" | "adaptive_contrast" =>
                    matches!(name, "event_watch" | "event_execute"),
                "confirm_input" => matches!(
                    name,
                    "game_input" | "event_execute" | "game_navigate" | "game_align"
                ),
                "review_steps" => matches!(name, "event_execute" | "game_navigate" | "game_align"),
                "timeout_secs" => matches!(name, "event_execute" | "game_navigate" | "game_align"),
                "mode" | "minimap" | "target_heading_deg" | "angle_deadzone_deg"
                | "arrive_radius_px" | "step_hold_ms" => name == "game_navigate",
                "max_iterations" => matches!(name, "game_navigate" | "game_align"),
                "color_blob" | "deadzone" => name == "game_align",
                _ => false,
            }),
            "unsupported native arguments; do not mix channels, aliases, controls or connection options"
        );
        let pin: SessionKey = serde_json::from_value(args["session"].clone())
            .context("exact native session required")?;
        let lane = lane(&pin)?;
        let exe = args["process_exe"]
            .as_str()
            .context("process_exe required")?;
        crate::targets::validate_exe_name(exe)?;
        ensure!(
            (5..=260).contains(&exe.len())
                && exe.trim() == exe
                && !exe.contains(['*', '?', '"', '<', '>', '|'])
                && !exe.chars().any(char::is_control)
                && !exe[..exe.len() - 4].trim_matches([' ', '.']).is_empty(),
            "invalid executable name"
        );
        Ok(Self { pin, exe, lane })
    }

    // Slot, not generation: a lost response cannot be bypassed by reconnecting.
    pub(super) fn lock(&self, root: &Path) -> Result<(File, PathBuf)> {
        dispatch::direct_guard(root, &self.lane, false, || self.check(root))
    }

    pub(super) fn check(&self, root: &Path) -> Result<()> {
        require_idle(root, &self.lane)?;
        absent(&dispatch::input_pending_path(root, None))?;
        absent(&dispatch::input_pending_path(root, Some(&self.lane)))?;
        Ok(())
    }
}

fn lane(pin: &SessionKey) -> Result<String> {
    let Id::Number(id) = pin.session_id else {
        bail!("native session ID must be numeric");
    };
    ensure!(
        pin.backend == BackendKind::Native
            && (1..u64::from(u32::MAX)).contains(&id)
            && matches!(&pin.session_generation, Id::Token(g) if g.len()==32 && g.bytes().all(|b|b.is_ascii_hexdigit())),
        "invalid native session"
    );
    Ok(format!("native-{id}"))
}

// Controller-side read only. Store::pending opens the child task store and
// may initialize it, so that check belongs to the authenticated worker.
fn require_idle(root: &Path, lane: &str) -> Result<()> {
    absent(&root.join("STOP"))?;
    dispatch::require_daily_settled(root)?;
    dispatch::require_update_settled(root)?;
    let store = root.join("local/builtin-v1");
    match fs::symlink_metadata(&store) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e.into()),
        Ok(_) => ensure!(
            crate::local_paths::plain(&store)?.is_dir(),
            "invalid native task store"
        ),
    }
    absent(&store.join(format!("{lane}.pending")))
}

pub(super) fn absent(path: &Path) -> Result<()> {
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        _ => bail!("stopped or unresolved native operation"),
    }
}

pub(super) fn select(rows: Vec<TargetInfo>, exe: &str) -> Result<Target> {
    let mut matching = rows
        .into_iter()
        .filter(|row| row.process_exe.eq_ignore_ascii_case(exe));
    let row = matching.next().context("missing native window")?;
    ensure!(
        matching.next().is_none() && row.foreground,
        "unique foreground window required"
    );
    Ok(row.target)
}

pub(super) fn key_code(raw: &str) -> Result<u8> {
    let key = raw.to_ascii_uppercase();
    Ok(match key.as_str() {
        "BACKSPACE" => 8,
        "TAB" => 9,
        "ENTER" => 13,
        "ESC" => 27,
        "SPACE" => 32,
        "LEFT" => 37,
        "UP" => 38,
        "RIGHT" => 39,
        "DOWN" => 40,
        s if s.len() == 1 && s.as_bytes()[0].is_ascii_alphanumeric() => s.as_bytes()[0],
        _ => bail!("unsupported native key"),
    })
}

pub(super) fn direct_action(args: &Value, size: [u32; 2]) -> Result<Action> {
    ensure!(
        args["confirm_input"] == true,
        "native action requires confirm_input:true"
    );
    let item = args["action"]
        .as_object()
        .context("one native action required")?;
    let point = |key: &str| {
        item.get(key)
            .and_then(Value::as_u64)
            .and_then(|n| u32::try_from(n).ok())
            .context("expected physical client pixel")
    };
    let action = match args["action"]["type"].as_str() {
        Some("invoke_button") if item.len() == 4 => Action::InvokeButton {
            x: point("x")?,
            y: point("y")?,
            name: args["action"]["name"]
                .as_str()
                .context("expected exact button name")?
                .to_owned(),
        },
        Some("click") if item.len() == 3 => Action::Click {
            x: point("x")?,
            y: point("y")?,
        },
        Some("key")
            if item
                .keys()
                .all(|key| matches!(key.as_str(), "type" | "key" | "hold_ms")) =>
        {
            Action::Key {
                vk: key_code(
                    args["action"]["key"]
                        .as_str()
                        .context("single key required")?,
                )?,
                hold_ms: u16::try_from(
                    item.get("hold_ms")
                        .map_or(Some(60), Value::as_u64)
                        .context("expected hold_ms as an integer")?,
                )?,
            }
        }
        _ => bail!("unsupported native action or fields"),
    };
    check_action(&action, size)?;
    Ok(action)
}

// A3: a definite Err means not dispatched; an unknown, malformed or missing
// release stays durable. Do not store actions, tokens, handles or credentials.
pub(super) fn dispatch_once(
    path: &Path,
    lane: &str,
    button: bool,
    send: impl FnOnce() -> Result<Reply, Failure>,
) -> Result<()> {
    dispatch::record_pending(path, json!({"format":2,"kind":"native","channel_id":lane}))?;
    match send() {
        Ok(ref reply)
            if matches!(
                (button, reply),
                (true, Reply::ButtonInvoked) | (false, Reply::WindowPair)
            ) =>
        {
            fs::remove_file(path).context("input dispatched; marker unresolved, do not replay")?;
            Ok(())
        }
        Err(Failure::Unknown) | Ok(_) => {
            bail!("native input delivery or release unknown; do not replay")
        }
        Err(Failure::Unsupported) => {
            fs::remove_file(path)?;
            bail!("未操作：请确认目标窗口支持该动作且已单独授权")
        }
        Err(error) => {
            fs::remove_file(path)?;
            Err(error.into())
        }
    }
}

pub(super) fn approve(
    program: &Program,
    args: &Value,
    size: [u32; 2],
    full: bool,
    live: bool,
) -> Result<()> {
    let graph = &program.graphs[&program.name];
    ensure!(
        graph.size == Some(size) && graph.budget <= crate::modules::activity::max_budget(full),
        "visual pack size or budget mismatch"
    );
    // Native pins have no registered Yomori approval. Never borrow one by name.
    ensure!(
        args["pack"] == program.name
            && args["digest"] == program.digest
            && (!live || (full && args["confirm_input"] == true)),
        "exact digest and local approval required"
    );
    if live {
        for n in program.graphs.values().flat_map(|g| &g.nodes) {
            if n.call.is_some() || matches!(n.skill.as_deref(), None | Some("wait")) {
                continue;
            }
            ensure!(
                args["review_steps"] == true
                    && !n.preposition
                    && !n.atomic_click
                    && n.sequence.is_empty(),
                "unsupported native graph: simple actions require review_steps:true and child approval; no sequences or preposition"
            );
            let action = match (n.skill.as_deref(), n.click, n.key.as_deref()) {
                (Some("click" | "click_handoff"), Some([x, y]), None) => Action::Click { x, y },
                (Some("key_handoff"), None, Some(key)) => Action::Key {
                    vk: key_code(key)?,
                    hold_ms: 60,
                },
                _ => bail!("unsupported native graph action"),
            };
            check_action(&action, size)?;
        }
    }
    Ok(())
}
