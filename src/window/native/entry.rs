//! Policy shared by the pinned MCP entry and offline boundary tests.
use super::control::check_action;
use crate::{
    backend::{BackendKind, Id, SessionKey},
    dispatch,
    modules::{Cursor, Program},
    session_agent::{Action, Failure, Reply, Request, Target, TargetInfo},
    window::{hit, matches_node},
};
use anyhow::{Context, Result, bail, ensure};
use image::RgbImage;
use serde_json::{Value, json};
use std::{
    fs::{self, File},
    path::{Path, PathBuf},
    time::{Duration, Instant},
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
                "confirm_input" => matches!(name, "game_input" | "event_execute"),
                "timeout_secs" => name == "event_execute",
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

fn key_code(raw: &str) -> Result<u8> {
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
        graph.size == Some(size) && graph.budget <= crate::repair::max_budget(full),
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
        ensure!(
            program
                .graphs
                .values()
                .flat_map(|g| &g.nodes)
                .all(|n| n.skill.is_none() || n.skill.as_deref() == Some("wait")),
            "unsupported: native event input has no verified release provider; use event_watch for a read-only preview"
        );
    }
    Ok(())
}

/// The only frame request reachable from a watch or a wait-only graph is Frame.
/// Reuse the dependency cursor and node matcher, including ambiguity checks.
pub(super) fn observe(
    program: &Program,
    live: bool,
    check: impl Fn() -> Result<()>,
    mut read: impl FnMut(Request) -> Result<(u64, RgbImage)>,
    target: &Target,
) -> Result<Value> {
    let start = Instant::now();
    let [width, height] = target.size;
    let area = [0, 0, width, height];
    let mut cursor = Cursor::new(program)?;
    let mut previous = None;
    let mut transition = None;
    let mut frames = 0u32;
    let mut seq = 0;
    let mut trace = Vec::new();
    let mut next = |deadline: Option<Instant>| -> Result<RgbImage> {
        let ready = || -> Result<()> {
            check()?;
            ensure!(
                deadline.is_none_or(|d| Instant::now() < d),
                "transition timeout; handoff"
            );
            Ok(())
        };
        ready()?;
        let (stamp, img) = read(Request::Frame {
            target: target.clone(),
        })?;
        ready()?;
        ensure!(
            stamp > seq && img.dimensions() == (width, height),
            "stale or resized native frame"
        );
        seq = stamp;
        Ok(img)
    };
    loop {
        let graph = cursor.graph();
        let a = next(transition)?;
        frames += 1;
        if let Some(last) = previous
            && matches_node(last, &a, area)?
        {
            for other in &graph.nodes {
                if other.call.is_none() && !std::ptr::eq(last, other) {
                    ensure!(
                        !matches_node(other, &a, area)?,
                        "ambiguous transition; handoff"
                    );
                }
            }
            continue;
        }
        let node = hit(graph, &a, area)?;
        ensure!(cursor.accepts(&node.id), "unexpected state; handoff");
        drop(a);
        let b = next(transition)?;
        frames += 1;
        if let Some(last) = previous {
            ensure!(
                !matches_node(last, &b, area)?,
                "previous screen returned; handoff"
            );
        }
        ensure!(
            hit(graph, &b, area)?.id == node.id,
            "unstable screen; handoff"
        );
        check()?;
        ensure!(
            transition.is_none_or(|d| Instant::now() < d),
            "transition timeout; handoff"
        );
        let label = cursor.label(node);
        cursor.visit(node);
        let reason = if node.skill.is_none() {
            if !cursor.finish()? {
                previous = None;
                transition = None;
                continue;
            }
            "confirmed"
        } else {
            ensure!(cursor.permits(node), "budget exhausted");
            match node.skill.as_deref() {
                Some("wait") => {
                    cursor.advance(node)?;
                    trace.push(label);
                    previous = Some(node);
                    transition = Some(
                        Instant::now() + Duration::from_millis(node.transition_ms.unwrap_or(15000)),
                    );
                    continue;
                }
                Some("click" | "click_handoff") if !live => "before_click",
                Some("key_handoff") if !live => "before_key",
                Some("sequence") if !live => "before_sequence",
                _ => bail!("unsupported native event action"),
            }
        };
        let mut out = json!({"mode":if live {"live"} else {"watch"}, "transport":"d3d11",
            "reason":reason,"node":label,"trace":trace,"frames":frames,"elapsed_us":start.elapsed().as_micros(),
            "pack":program.name,"digest":program.digest,"input_authorized":false,"input_dispatched":false,"rewards_verified":false});
        match reason {
            "before_click" => {
                out["click"] = json!(node.click);
                out["atomic_click"] = json!(node.atomic_click);
                out["preposition"] = json!(node.preposition);
            }
            "before_key" => out["key"] = json!(node.key),
            "before_sequence" => out["cost"] = json!(node.cost()),
            _ => out["graph_terminal"] = json!(node.id),
        }
        return Ok(out);
    }
}
