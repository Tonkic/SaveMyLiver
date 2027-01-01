//! Provider-only fields must not leak into the three legacy Yomori handlers.
use super::{BackendKind, Route, only, pin};
use anyhow::{Result, bail, ensure};
use serde_json::{Value, json};

pub(super) fn schema(name: &str, fields: &mut Value) {
    fields["provider"] = json!({"type":"string","enum":["yomori","builtin","automas"],
        "description":"省略沿用 Yomori。builtin 须原生 session；启动用 task 和 task_digest，启停须 confirm_input:true；按 run_id 查状态或停止。automas 仅读本机明确配置的服务，不支持启停。"});
    if name == "script_tasks" {
        fields["action"] = json!({"type":"string","enum":["list","status","capabilities","scripts","queues","snapshot","inventory"],
            "description":"builtin 默认 list；automas 默认 scripts。Yomori 原入口省略；显式 provider:yomori + inventory 查协议清单，须 channel_id，日历另传 day、rule。"});
        fields["day"] = json!({"type":"string"});
        fields["rule"] = json!({"type":"string"});
        fields["expected_revision"] = json!({"type":"integer","minimum":0});
        return;
    }
    let actions = fields["action"]["enum"].as_array_mut().unwrap();
    actions.extend([json!("track"), json!("snapshot")]);
    if name == "script_run" {
        fields["task_id"] =
            json!({"type":"string","description":"仅 builtin，task 的兼容字段，不可同时传入"});
        fields["digest"] = json!({"type":"string","description":"仅 builtin，task_digest 的兼容字段，不可同时传入"});
    }
}

pub(super) fn select(name: &str, args: &mut Value) -> Result<Route> {
    match args["provider"].as_str() {
        Some("yomori") if name == "script_tasks" && args["action"] == "inventory" => {
            ensure!(
                only(
                    args,
                    &[
                        "provider",
                        "action",
                        "channel_id",
                        "day",
                        "rule",
                        "expected_revision"
                    ]
                ),
                "unexpected inventory options"
            );
            crate::queue::id(&args["channel_id"])?;
            ensure!(
                args.get("day").is_some() == args.get("rule").is_some()
                    && args
                        .get("expected_revision")
                        .is_none_or(|r| r.is_u64() && args.get("day").is_some()),
                "invalid calendar selectors"
            );
        }
        None | Some("yomori") => {
            ensure!(
                ["day", "rule", "expected_revision"]
                    .iter()
                    .all(|key| args.get(*key).is_none())
                    && args.get("session").is_none()
                    && args.get("task_id").is_none()
                    && args.get("digest").is_none()
                    && (name != "script_tasks" || args.get("action").is_none())
                    && !matches!(args["action"].as_str(), Some("track" | "snapshot")),
                "unsupported Yomori script options"
            );
            args.as_object_mut().unwrap().remove("provider");
            return Ok(Route::Legacy);
        }
        Some("builtin") => builtin(name, args)?,
        Some("automas") => automas(name, args)?,
        Some(_) => bail!("unsupported script provider"),
    }
    Ok(Route::Provider)
}

fn builtin(name: &str, args: &mut Value) -> Result<()> {
    pin(args, BackendKind::Native)?;
    if args.get("action").is_none() {
        args["action"] = json!(if name == "script_tasks" {
            "list"
        } else {
            "start"
        });
    }
    match (name, args["action"].as_str()) {
        ("script_tasks", Some("list" | "status")) => {
            ensure!(
                only(args, &["provider", "session", "action"]),
                "unsupported builtin task filters"
            );
        }
        ("script_run", Some("start")) => {
            let fields = args.as_object_mut().unwrap();
            ensure!(
                fields.contains_key("task") == fields.contains_key("task_digest"),
                "use task/task_digest or task_id/digest as a pair"
            );
            for (field, alias) in [("task", "task_id"), ("task_digest", "digest")] {
                if let Some(value) = fields.remove(field) {
                    ensure!(
                        !fields.contains_key(alias),
                        "duplicate builtin task selector"
                    );
                    fields.insert(alias.to_owned(), value);
                }
            }
            ensure!(
                only(
                    args,
                    &[
                        "provider",
                        "session",
                        "action",
                        "task_id",
                        "digest",
                        "confirm_input"
                    ]
                ) && args["confirm_input"] == true
                    && crate::queue::digest(&args["digest"]),
                "builtin start requires a reviewed task, digest and confirm_input:true"
            );
            crate::queue::id(&args["task_id"])?;
        }
        ("script_run" | "script_patrol", Some("status" | "track"))
        | ("script_run", Some("stop")) => {
            ensure!(
                only(
                    args,
                    &["provider", "session", "action", "run_id", "confirm_input"]
                ) && (args["action"] == "stop") == (args["confirm_input"] == true),
                "unexpected builtin run options or missing stop confirmation"
            );
            crate::queue::id(&args["run_id"])?;
        }
        _ => bail!("unsupported builtin script action"),
    }
    Ok(())
}

fn automas(name: &str, args: &mut Value) -> Result<()> {
    if name == "script_tasks" && (args.get("action").is_none() || args["action"] == "list") {
        args["action"] = json!("scripts");
    }
    match (name, args["action"].as_str()) {
        ("script_tasks", Some("capabilities" | "scripts" | "queues")) | (_, Some("snapshot")) => {
            ensure!(
                only(args, &["provider", "action"]),
                "unexpected AUTO-MAS inventory options"
            );
        }
        ("script_run" | "script_patrol", Some("status")) => {
            ensure!(
                only(args, &["provider", "action", "run_id"]) && args["run_id"].is_string(),
                "AUTO-MAS status requires only run_id"
            );
        }
        _ => bail!("unsupported AUTO-MAS action; read-only provider"),
    }
    Ok(())
}
