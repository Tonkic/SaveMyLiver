//! Full-access local administration for targets, guard markers, and plugins.
use crate::{
    bundle::{Bundle, Manifest, valid},
    packs, plugins, queue, repair,
    targets::load_targets,
    yomori::{Backend, Local},
};
use anyhow::{Context, Result, bail, ensure};
use semver::Version;
use serde_json::{Map, Value, json};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

fn targets_path(root: &Path) -> Result<PathBuf> {
    let dir = root.join("local");
    fs::create_dir_all(&dir)?;
    ensure!(packs::plain(&dir)?.is_dir(), "invalid local directory");
    Ok(dir.join("targets.json"))
}

pub fn targets_list() -> Result<Value> {
    targets_list_in(&packs::home()?)
}

pub(crate) fn targets_list_in(root: &Path) -> Result<Value> {
    let targets = load_targets(root)?;
    Ok(json!({
        "access_mode": repair::access_mode_in(root)?,
        "count": targets.len(),
        "targets": targets
    }))
}

pub(crate) fn resolve_channel_id_from_status(
    status: &Value,
    requested: &str,
) -> Result<Option<String>> {
    let Some(rows) = status["channels"].as_array() else {
        return Ok(None);
    };
    if let Some(row) = rows.iter().find(|r| r["id"].as_str() == Some(requested)) {
        return Ok(row["id"].as_str().map(str::to_owned));
    }
    let matches: Vec<_> = rows
        .iter()
        .filter(|r| {
            r["name"]
                .as_str()
                .is_some_and(|n| n.eq_ignore_ascii_case(requested))
                || r["user"]
                    .as_str()
                    .is_some_and(|u| u.eq_ignore_ascii_case(requested))
        })
        .collect();
    if matches.len() == 1 {
        return Ok(matches[0]["id"].as_str().map(str::to_owned));
    }
    ensure!(
        matches.is_empty(),
        "ambiguous channel name; specify channel_id"
    );
    Ok(None)
}

pub fn target_manage(args: &Value) -> Result<Value> {
    let action = args["action"].as_str().context("action required")?;
    match action {
        "save" => target_save(args),
        "remove" => target_remove(args),
        _ => bail!("action must be save or remove"),
    }
}

pub fn target_save(args: &Value) -> Result<Value> {
    repair::require_full_access()?;
    let local = Local::new().ok();
    let default_port = local.as_ref().map(|l| l.port).unwrap_or(23100);
    let mut resolved = args.clone();
    if let Some(api) = &local
        && let Some(raw) = args
            .get("channel_id")
            .or_else(|| args.get("channel"))
            .and_then(Value::as_str)
        && let Ok(status) = api.call("yomori_status", json!({"log_lines":0}))
        && let Some(id) = resolve_channel_id_from_status(&status, raw)?
    {
        resolved["channel_id"] = json!(id);
    }
    target_save_in(&packs::home()?, &resolved, default_port)
}

pub(crate) fn target_save_in(root: &Path, args: &Value, default_port: u16) -> Result<Value> {
    ensure!(
        repair::is_full_access_in(root)?,
        "full access mode required; enable it in Settings or run `savemyliver access-mode full`"
    );
    let alias = queue::id(&args["target"])?;
    let channel_val = args
        .get("channel_id")
        .or_else(|| args.get("channel"))
        .context("channel_id or channel required")?;
    let channel_id = queue::id(channel_val)?;
    let process_exe = match args.get("process_exe").and_then(Value::as_str) {
        Some(exe) if !exe.is_empty() => {
            ensure!(
                exe.to_ascii_lowercase().ends_with(".exe") && !exe.contains(['/', ':', '\\']),
                "process_exe must be a plain .exe filename"
            );
            Some(exe.to_owned())
        }
        _ => None,
    };
    let adapter_luid = match args.get("adapter_luid").and_then(Value::as_str) {
        Some(luid) if !luid.is_empty() => {
            ensure!(
                luid.parse::<i64>().is_ok_and(|v| v != 0),
                "adapter_luid must be a non-zero decimal integer string"
            );
            Some(luid.to_owned())
        }
        _ => None,
    };
    let size: Option<[u32; 2]> = match args.get("size") {
        Some(v) if !v.is_null() => {
            let parsed: [u32; 2] = serde_json::from_value(v.clone())?;
            ensure!(
                parsed.iter().all(|n| (8..=8192).contains(n)),
                "size must be [width, height] within 8..=8192"
            );
            Some(parsed)
        }
        _ => None,
    };
    let port = match args.get("port") {
        Some(v) => {
            let p = v.as_u64().context("port must be an integer")?;
            ensure!((1..=65535).contains(&p), "port out of range");
            p as u16
        }
        None => default_port,
    };
    let transport = match args.get("transport").and_then(Value::as_str) {
        Some(t) => {
            ensure!(
                matches!(t, "auto" | "d3d11" | "png"),
                "transport must be auto, d3d11, or png"
            );
            t
        }
        None => "auto",
    };

    let mut map = load_targets(root)?;
    let approved = if let Some(raw) = args.get("approved") {
        let obj = raw.as_object().context("approved must be an object")?;
        let mut clean = Map::new();
        for (pack, digest) in obj {
            valid(pack)?;
            ensure!(queue::digest(digest), "invalid approved digest");
            clean.insert(pack.clone(), digest.clone());
        }
        Value::Object(clean)
    } else if let Some(existing) = map.get(alias).and_then(|t| t.get("approved")) {
        existing.clone()
    } else {
        json!({})
    };

    let mut entry = Map::new();
    entry.insert("port".into(), json!(port));
    entry.insert("channel_id".into(), json!(channel_id));
    if let Some(exe) = process_exe {
        entry.insert("process_exe".into(), json!(exe));
    }
    if let Some(luid) = adapter_luid {
        entry.insert("adapter_luid".into(), json!(luid));
    }
    if let Some(sz) = size {
        entry.insert("size".into(), json!(sz));
    }
    entry.insert("transport".into(), json!(transport));
    entry.insert("approved".into(), approved);
    let entry_val = Value::Object(entry);
    map.insert(alias.to_owned(), entry_val.clone());
    let path = targets_path(root)?;
    plugins::atomic(&path, &serde_json::to_vec_pretty(&map)?)?;
    Ok(json!({
        "saved": true,
        "target": alias,
        "config": entry_val
    }))
}

pub fn target_remove(args: &Value) -> Result<Value> {
    repair::require_full_access()?;
    target_remove_in(&packs::home()?, args)
}

pub(crate) fn target_remove_in(root: &Path, args: &Value) -> Result<Value> {
    ensure!(
        repair::is_full_access_in(root)?,
        "full access mode required; enable it in Settings or run `savemyliver access-mode full`"
    );
    let alias = queue::id(&args["target"])?;
    let mut map = load_targets(root)?;
    let existed = map.remove(alias).is_some();
    if existed {
        let path = targets_path(root)?;
        plugins::atomic(&path, &serde_json::to_vec_pretty(&map)?)?;
    }
    Ok(json!({
        "removed": existed,
        "target": alias
    }))
}

mod input;

pub fn state(args: &Value) -> Result<Value> {
    if args.get("action").is_some() {
        return input::run(&packs::home()?, &Local::new()?, args);
    }
    ensure!(
        [
            "channel_id",
            "request_id",
            "confirm_manual",
            "confirm_released",
            "confirm_resolved",
            "digest"
        ]
        .iter()
        .all(|k| args.get(*k).is_none()),
        "specify input_status, input_request or input_resolve"
    );
    let port = Local::new().map(|l| l.port).unwrap_or(23100);
    state_in(&packs::home()?, args, port)
}

pub(crate) fn state_in(root: &Path, args: &Value, port: u16) -> Result<Value> {
    let stop_path = root.join("STOP");
    let daily_pending = root.join("runs/rust-daily/pending.json");
    let legacy_pending = root.join("runs/daily/pending-scope.json");

    let mut cleared = vec![];
    if let Some(mode) = args.get("mode").and_then(Value::as_str) {
        repair::configure_access_mode_in(root, mode)?;
    }
    let mutating = args.get("clear").is_some() || args.get("set_stop").is_some();
    if mutating {
        ensure!(
            repair::is_full_access_in(root)?,
            "full access mode required; enable it in Settings or run `savemyliver access-mode full`"
        );
        if let Some(items) = args.get("clear") {
            let list = items.as_array().context("clear must be an array")?;
            let _global = if list.iter().any(|v| v == "all" || v == "input_pending") {
                Some(crate::dispatch::dispatch_lock_for(root, None)?)
            } else {
                None
            };
            for item in list {
                let name = item.as_str().context("clear items must be strings")?;
                let mut targets: Vec<(&str, std::path::PathBuf)> = Vec::new();
                match name {
                    "stop" => targets.push(("stop", stop_path.clone())),
                    "input_pending" => {
                        targets.push((
                            "input_pending",
                            crate::dispatch::input_pending_path(root, None),
                        ));
                    }
                    "daily_pending" => {
                        targets.push(("daily_pending", daily_pending.clone()));
                        targets.push(("legacy_daily_pending", legacy_pending.clone()));
                    }
                    "all" => {
                        targets.push(("stop", stop_path.clone()));
                        targets.push((
                            "input_pending",
                            crate::dispatch::input_pending_path(root, None),
                        ));
                        targets.push(("daily_pending", daily_pending.clone()));
                        targets.push(("legacy_daily_pending", legacy_pending.clone()));
                    }
                    _ => bail!("unknown marker: {name}"),
                }
                for (label, path) in targets {
                    if path.try_exists()? {
                        ensure!(packs::plain(&path)?.is_file(), "invalid marker file");
                        fs::remove_file(&path)?;
                        if !cleared.contains(&label.to_owned()) {
                            cleared.push(label.to_owned());
                        }
                    }
                }
            }
        }
        if let Some(on) = args.get("set_stop").and_then(Value::as_bool) {
            if on {
                fs::create_dir_all(root)?;
                ensure!(packs::plain(root)?.is_dir(), "invalid home directory");
                if stop_path.try_exists()? {
                    ensure!(packs::plain(&stop_path)?.is_file(), "invalid marker file");
                }
                plugins::atomic(&stop_path, b"STOP\n")?;
            } else if stop_path.try_exists()? {
                ensure!(packs::plain(&stop_path)?.is_file(), "invalid marker file");
                fs::remove_file(&stop_path)?;
                if !cleared.iter().any(|s| s == "stop") {
                    cleared.push("stop".into());
                }
            }
        }
    }

    let access_mode = repair::access_mode_in(root)?;
    let agent_only = access_mode == "full" && repair::agent_only_in(root).unwrap_or(false);
    let stop = stop_path.try_exists()?;
    let input_pending = crate::dispatch::has_any_input_pending(root)?;
    let dialogue_choice = match (stop, input_pending, agent_only) {
        (true, _, _) => "stop",
        (_, true, _) => "verify_delivery",
        (_, _, true) => "goal_or_first",
        _ => "default",
    };
    Ok(json!({
        "access_mode": access_mode,
        "full_access": access_mode == "full",
        "agent_only": agent_only,
        "dialogue_choice": dialogue_choice,
        "yomori_port": port,
        "home": root.display().to_string(),
        "markers": {
            "stop": stop,
            "input_pending": input_pending,
            "daily_pending": daily_pending.try_exists()?,
            "legacy_daily_pending": legacy_pending.try_exists()?
        },
        "cleared": cleared
    }))
}

pub fn plugin_save(args: &Value) -> Result<Value> {
    repair::require_full_access()?;
    let id_val = args
        .get("id")
        .or_else(|| args.get("pack"))
        .context("pack or id required")?;
    let id = queue::id(id_val)?;
    valid(id)?;
    let mut graphs = BTreeMap::new();
    if let Some(raw_graphs) = args.get("graphs").and_then(Value::as_object) {
        ensure!(
            raw_graphs.contains_key(id),
            "graphs must contain root pack id"
        );
        for (name, graph) in raw_graphs {
            valid(name)?;
            graphs.insert(name.clone(), graph.clone());
        }
    } else if let Some(single) = args.get("graph").filter(|v| v.is_object()) {
        graphs.insert(id.to_owned(), single.clone());
    } else {
        bail!("graphs or graph object required");
    }

    let existing = plugins::get(id).ok();
    let is_update = match args.get("update").and_then(Value::as_bool) {
        Some(v) => v,
        None => existing.is_some(),
    };
    let version: Version = if let Some(v) = args.get("version").and_then(Value::as_str) {
        v.parse()?
    } else if let Some(old) = &existing {
        let mut next = old.meta.version.clone();
        next.patch = next
            .patch
            .checked_add(1)
            .context("version patch overflow")?;
        next.pre = semver::Prerelease::EMPTY;
        next.build = semver::BuildMetadata::EMPTY;
        next
    } else {
        Version::new(1, 0, 0)
    };

    let bundle = Bundle {
        meta: Manifest {
            format: 1,
            id: id.to_owned(),
            version,
        },
        graphs,
    };
    bundle.program()?;
    plugins::install(bundle, is_update)
}

pub fn plugin_promote(args: &Value) -> Result<Value> {
    repair::require_full_access()?;
    let candidate = args["candidate"]
        .as_str()
        .context("candidate hash required")?;
    ensure!(queue::digest(&json!(candidate)), "invalid candidate hash");
    plugins::command(&["promote".into(), candidate.into()])
}

pub fn plugin_community_list(args: &Value) -> Result<Value> {
    let feed = args
        .get("feed")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(crate::community::OFFICIAL_FEED);
    let query = args
        .get("query")
        .and_then(Value::as_str)
        .map(|s| s.trim().to_lowercase())
        .unwrap_or_default();
    let game_filter = args
        .get("game_name")
        .and_then(Value::as_str)
        .map(|s| s.trim().to_lowercase())
        .unwrap_or_default();
    let raw = crate::community::list(feed)?;
    let packs: Vec<Value> = raw
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .filter(|item| {
            let game = item["game_name"]
                .as_str()
                .unwrap_or_default()
                .to_lowercase();
            let act = item["activity_name"]
                .as_str()
                .unwrap_or_default()
                .to_lowercase();
            let id = item["id"].as_str().unwrap_or_default().to_lowercase();
            let ok_game = game_filter.is_empty() || game.contains(&game_filter);
            let ok_q = query.is_empty()
                || act.contains(&query)
                || game.contains(&query)
                || id.contains(&query);
            ok_game && ok_q
        })
        .collect();
    Ok(json!({
        "feed": feed,
        "count": packs.len(),
        "packs": packs,
        "input_authorized": false
    }))
}

pub fn plugin_community_install(args: &Value) -> Result<Value> {
    repair::require_full_access()?;
    let feed = args
        .get("feed")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(crate::community::OFFICIAL_FEED);
    let pack_val = args
        .get("pack")
        .or_else(|| args.get("id"))
        .context("pack or id required")?;
    let id = queue::id(pack_val)?;
    let pin = if let Some(hash) = args.get("sha256").and_then(Value::as_str) {
        ensure!(queue::digest(&json!(hash)), "invalid sha256 digest");
        hash.to_owned()
    } else {
        let rows = crate::community::list(feed)?;
        rows.as_array()
            .and_then(|arr| arr.iter().find(|r| r["id"].as_str() == Some(id)))
            .and_then(|r| r["sha256"].as_str())
            .map(str::to_owned)
            .with_context(|| format!("pack `{id}` not found in community feed `{feed}`"))?
    };
    let mut installed = crate::community::fetch(feed, id, &pin)?;
    installed["feed"] = json!(feed);
    installed["sha256"] = json!(pin);
    Ok(installed)
}

pub fn plugin_manage(args: &Value) -> Result<Value> {
    let action = args["action"].as_str().context("action required")?;
    if action == "community_list" {
        return plugin_community_list(args);
    }
    repair::require_full_access()?;
    match action {
        "save" => plugin_save(args),
        "promote" => plugin_promote(args),
        "community_install" => plugin_community_install(args),
        "rollback" | "uninstall" => {
            let pack_val = args
                .get("pack")
                .or_else(|| args.get("id"))
                .context("pack required")?;
            let pack = queue::id(pack_val)?;
            plugins::command(&[action.into(), pack.into()])
        }
        _ => bail!(
            "action must be save, promote, rollback, uninstall, community_list, or community_install"
        ),
    }
}
