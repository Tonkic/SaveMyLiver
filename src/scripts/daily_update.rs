//! One reviewed change at a time. Yomori owns the inventory, task settings and queue.
use super::patrol;
use crate::{
    dispatch,
    local_paths::access,
    packs, plugins, queue,
    yomori::{Backend, Local},
};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{fs, path::Path};

mod contract;
pub(crate) use contract::actions;
mod plan;
#[cfg(windows)]
pub(crate) use plan::GameSupport;
pub(super) use plan::{binding, installed_presets};
#[cfg(test)]
mod tests;

pub(super) fn scripts(api: &impl Backend, request: Value) -> Result<Value> {
    let inspect = request["action"] == "inspect";
    let reply = api.call("yomori_scripts", request).map_err(|_| {
        anyhow::anyhow!("Yomori script request failed; check daily_update status before retrying")
    })?;
    ensure!(
        reply.is_object()
            && ((inspect && operation_state(&reply) == "failed")
                || (reply["ok"] != false && reply["success"] != false && reply["error"].is_null())),
        "script request rejected; check daily_update status"
    );
    Ok(reply)
}

fn status(api: &impl Backend) -> Result<Value> {
    api.call("yomori_status", json!({"log_lines":0}))
        .map_err(|_| anyhow::anyhow!("controller unavailable"))
}

pub(super) fn channels(status: &Value, channel: &str) -> Result<Vec<String>> {
    let mut ids = vec![];
    for c in status["channels"]
        .as_array()
        .context("missing channel list")?
    {
        let id = queue::id(&c["id"])?;
        ensure!(!ids.iter().any(|i| i == id), "duplicate channel");
        if id == channel {
            ensure!(
                c["state"] == "Connected" && c["mcpReady"] == true && c["agentOnline"] == true,
                "connect the selected channel first"
            );
        }
        // A scoped idle report cannot stand in for another lane's missing evidence.
        if id == channel || c["queue"].is_null() {
            super::require_idle(status, Some(id))?;
        } else {
            ensure!(
                queue::channel_queue(status, id) == Some(queue::QueueState::Idle),
                "channel queue not confirmed idle"
            );
        }
        ids.push(id.to_owned());
    }
    ensure!(
        ids.iter().any(|id| id == channel),
        "unknown channel; use discover"
    );
    ids.sort();
    Ok(ids)
}

use crate::dispatch::UPDATE_PENDING as PENDING;
pub(super) use crate::dispatch::require_update_settled as require_settled;

fn safe(root: &Path) -> Result<()> {
    ensure!(
        !root.join("STOP").try_exists()?
            && !root.join("runs/rust-daily/pending.json").try_exists()?
            && !root.join("runs/daily/pending-scope.json").try_exists()?
            && patrol::summaries(root)?.is_empty(),
        "STOP, pending daily operation or unresolved patrol"
    );
    Ok(())
}

fn save(path: &Path, record: &Value) -> Result<()> {
    plugins::atomic(path, &serde_json::to_vec(record)?)
}

// Keep local task and installation details out of the game picker.
#[cfg(windows)]
pub(crate) fn catalog_games() -> Result<Vec<GameSupport>> {
    let api = Local::new()?;
    ensure!(
        api.protocol()?.scripts,
        "Yomori script management unavailable"
    );
    let catalog = scripts(&api, json!({"action":"catalog"}))?;
    let installed = scripts(&api, json!({"action":"installed"})).ok();
    plan::catalog_games(&catalog, installed.as_ref())
}

fn operation_status(reply: &Value) -> String {
    reply["status"]
        .as_str()
        .or_else(|| reply["state"].as_str())
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase()
}

fn operation_state(reply: &Value) -> &'static str {
    match operation_status(reply).as_str() {
        "succeeded" | "completed" | "success" | "done" | "installed" | "updated" | "up_to_date" => {
            "completed"
        }
        "failed"
        | "error"
        | "cancelled"
        | "canceled"
        | "manual_required"
        | "stale"
        | "download_failed"
        | "hash_mismatch"
        | "unsupported_package"
        | "invalid_package"
        | "invalid_directory"
        | "no_entry"
        | "incompatible_package"
        | "rollback_failed" => "failed",
        "running" | "pending" | "downloading" | "queued" | "installing" | "cancelling" => "running",
        _ => "unconfirmed",
    }
}

fn pending(api: &impl Backend, path: &Path, port: u16, args: &Value) -> Result<Value> {
    let resolve = args["action"] == "resolve";
    if !path.try_exists()? {
        ensure!(!resolve, "no pending update");
        return Ok(json!({"pending":false,"next":"discover"}));
    }
    let meta = packs::plain(path)?;
    ensure!(
        meta.is_file() && meta.len() <= 65536,
        "invalid pending update"
    );
    let record: Value = serde_json::from_slice(&fs::read(path)?)?;
    ensure!(
        record["port"] == port && queue::digest(&record["digest"]),
        "pending update belongs to another controller or is invalid"
    );
    let result = if let Some(id) = record.get("operation_id") {
        let result = scripts(
            api,
            json!({"action":"inspect","operationId":queue::id(id)?}),
        )?;
        ensure!(
            (result["operationId"].is_null() || result["operationId"] == *id)
                && (result["projectId"].is_null()
                    || result["projectId"] == record["recipe"]["project_id"]),
            "operation identity changed"
        );
        result
    } else {
        Value::Null
    };
    let state = operation_state(&result);
    if resolve {
        ensure!(
            args["confirm_resolved"] == true && args["digest"] == record["digest"],
            "confirm the exact pending update"
        );
        ensure!(
            state != "running" && (state != "unconfirmed" || record.get("operation_id").is_none()),
            "operation not terminal"
        );
        let inventory = scripts(api, json!({"action":"installed"}))?;
        if state == "completed" {
            plan::verify_install(&inventory, &record["recipe"])?;
        }
        fs::remove_file(path)?;
        return Ok(
            json!({"pending":false,"state":state,"next":"preview","verified":state=="completed"}),
        );
    }
    Ok(
        json!({"pending":true,"digest":record["digest"],"change":record["change"],"channel_id":record["channel_id"],
        "recipe":record["recipe"],"task_id":record["task_id"],"operation_id":record["operation_id"],
        "operation_status":(state != "unconfirmed").then(||operation_status(&result)),
        "download_percent":result["downloadPercent"].as_u64().filter(|&n| n <= 100),
        "state":state,"next":match state {"running"=>"status","unconfirmed"=>"review_in_yomori",_=>"resolve"}}),
    )
}

fn execute(api: &impl Backend, root: &Path, port: u16, args: &Value) -> Result<Value> {
    let action = args["action"].as_str().context("action required")?;
    let file = root.join(PENDING);
    if action == "discover" {
        let inventory = scripts(api, json!({"action":"installed"}))?;
        let catalog = scripts(api, json!({"action":"catalog"})).ok();
        let mut out = plan::discover(&status(api)?, &inventory, catalog.as_ref())?;
        if file.try_exists()? {
            out["next"] = json!("status");
        }
        return Ok(out);
    }
    let write = matches!(action, "apply" | "resolve");
    let _lock = if write {
        ensure!(
            args["confirm_update"] == true
                && queue::digest(&args["digest"])
                && access::is_full_access_in(root)?,
            "full access, confirm_update and digest required"
        );
        safe(root)?;
        super::claims::require_settled(root)?;
        Some(dispatch::dispatch_guard_for(root, None)?)
    } else {
        None
    };
    if matches!(action, "status" | "resolve") {
        return pending(api, &file, port, args);
    }
    ensure!(
        matches!(action, "preview" | "apply"),
        "unknown daily_update action"
    );
    require_settled(root)?;
    plan::validate(&args["recipe"])?;
    let ch = queue::id(&args["channel_id"])?;
    safe(root)?;
    let ids = channels(&status(api)?, ch)?;
    // Managed packages can be shared by more than one channel.
    let mut guards = vec![];
    if write {
        for id in &ids {
            // All active writers exclude installation, but a historical receipt
            // only concerns the lanes that this change can affect.
            guards.push(dispatch::dispatch_lock_for(root, Some(id))?);
        }
    }
    let inventory = scripts(api, json!({"action":"installed"}))?;
    let catalog = if plan::needs_catalog(args, &inventory)? {
        Some(scripts(api, json!({"action":"catalog"}))?)
    } else {
        None
    };
    let plan::Plan { mut view, request } = plan::build(args, port, &inventory, catalog.as_ref())?;
    if !write {
        return Ok(view);
    }
    ensure!(
        view["digest"] == args["digest"],
        "stale preview; review the new difference"
    );
    if view["change"] == "none" {
        return Ok(view);
    }
    ensure!(channels(&status(api)?, ch)? == ids, "channels changed");
    ensure!(
        scripts(api, json!({"action":"installed"}))? == inventory,
        "inventory changed during preflight; preview again"
    );
    safe(root)?;
    let binding = matches!(view["change"].as_str(), Some("task_create" | "task_update"));
    ensure!(
        if binding {
            !dispatch::input_pending_path(root, Some(ch)).try_exists()?
        } else {
            !dispatch::has_any_input_pending(root)?
        },
        "pending input on an affected channel"
    );
    // A repeated preview can have the same digest. A resolution must not be reusable.
    let receipt = plugins::hash(uuid::Uuid::new_v4().as_bytes());
    let mut record = json!({"port":port,"digest":receipt,"channel_id":ch,"recipe":args["recipe"],
        "change":view["change"],"task_id":view["task_id"]});
    save(&file, &record)?;
    let reply = scripts(api, request)?;
    if matches!(view["change"].as_str(), Some("download" | "update")) {
        if let Some(id) = reply.get("operationId").filter(|id| !id.is_null()) {
            record["operation_id"] = json!(queue::id(id)?);
            save(&file, &record)?;
            view["operation_id"] = record["operation_id"].clone();
            view["digest"] = record["digest"].clone();
            view["pending"] = json!(true);
            view["next"] = json!("status");
            return Ok(view);
        }
        ensure!(
            operation_state(&reply) == "completed",
            "download unconfirmed; use status"
        );
        plan::verify_install(
            &scripts(api, json!({"action":"installed"}))?,
            &args["recipe"],
        )?;
    } else {
        ensure!(
            operation_state(&reply) != "failed",
            "operation failed; review daily_update status"
        );
        let after = scripts(api, json!({"action":"installed"}))?;
        let seen = plan::build(args, port, &after, None)?.view;
        ensure!(
            seen["change"] == "none"
                && seen["enabled"] == view["enabled"]
                && (view["task_id"].is_null() || view["task_id"] == seen["task_id"])
                && (reply["taskId"].is_null() || reply["taskId"] == seen["task_id"]),
            "binding not verified; inspect daily_update status"
        );
        view["task_id"] = seen["task_id"].clone();
    }
    fs::remove_file(file)?;
    view["verified"] = json!(true);
    view["next"] = json!("preview");
    Ok(view)
}

pub(crate) fn run(args: &Value) -> Result<Value> {
    contract::check(args)?;
    if args["action"] == "help" {
        return contract::help(args);
    }
    if args["action"] == "validate" {
        return Ok(contract::guide(json!({"valid":true,"next":"status"})));
    }
    let api = Local::new()?;
    if !api.protocol()?.scripts {
        bail!("Yomori script management unavailable");
    }
    execute(&api, &packs::home()?, api.port, args).map(contract::guide)
}
