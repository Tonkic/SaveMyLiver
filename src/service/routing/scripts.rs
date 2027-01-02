//! Provider-only fields must not leak into the three legacy Yomori handlers.
use super::{BackendKind, Route, only, pin};
use anyhow::{Result, bail, ensure};
use serde_json::{Value, json};

pub(super) fn schema(name: &str, fields: &mut Value) {
    fields["provider"] = json!({"type":"string","enum":["yomori","builtin"],
        "description":"桌面分身用 builtin 和原生 session。单任务用 task 和 task_digest；本机队列用 queue 和 items，queue_status、queue_stop 用 batch_id。启停须 confirm_input:true。旧通道使用 yomori。"});
    if name == "script_tasks" {
        fields["action"] = json!({"type":"string","enum":["list","status","inventory"],
            "description":"builtin 默认 list。Yomori 原入口省略；显式 provider:yomori + inventory 查协议清单，须 channel_id，日历另传 day、rule。"});
        fields["day"] = json!({"type":"string","description":"builtin list 可选 today 或 mon 至 sun，仅读取已核准的本机周计划；旧通道日历另传 rule。"});
        fields["rule"] = json!({"type":"string"});
        fields["expected_revision"] = json!({"type":"integer","minimum":0});
        return;
    }
    let actions = fields["action"]["enum"].as_array_mut().unwrap();
    actions.push(json!("track"));
    if name == "script_patrol" {
        actions.push(json!("queue_watch"));
        fields["batch_id"] = json!({"type":"string","description":"本机 queue_watch 只读等待本代批次换项、等待释放或结束，超时不停止。"});
    } else if name == "script_run" {
        actions.extend([json!("queue"), json!("queue_status"), json!("queue_stop")]);
        fields["items"] = json!({"type":"array","minItems":1,"maxItems":16,
            "description":"仅 builtin queue。按确认顺序原样传回本次分身核准的任务 ID 和完整摘要。",
            "items":{"type":"object","additionalProperties":false,"required":["task_id","digest"],
            "properties":{"task_id":{"type":"string"},"digest":{"type":"string","pattern":"^[0-9a-f]{64}$"}}}});
        fields["task_id"] =
            json!({"type":"string","description":"仅 builtin，task 的兼容字段，不可同时传入"});
        fields["digest"] = json!({"type":"string","description":"仅 builtin，task_digest 的兼容字段，不可同时传入"});
    }
}

pub(super) fn select(name: &str, args: &mut Value) -> Result<Route> {
    // Bare discovery is local only. Installed tasks are not an automation grant.
    if name == "script_tasks" && only(args, &[]) {
        return Ok(Route::Installed);
    }
    ensure!(
        args.get("provider").is_none_or(Value::is_string),
        "invalid script provider"
    );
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
            if args.get("provider").is_none() {
                let scoped = ["channel_id", "channel", "batch_id", "run_id"]
                    .iter()
                    .any(|k| args[*k].as_str().is_some_and(|s| !s.trim().is_empty()));
                let offline = (name == "script_run" && args["action"] == "help")
                    || (name == "script_patrol" && args["action"] == "status");
                ensure!(
                    offline || scoped,
                    "specify a script provider or an existing channel"
                );
            }
            ensure!(
                ["day", "rule", "expected_revision", "items"]
                    .iter()
                    .all(|key| args.get(*key).is_none())
                    && args.get("session").is_none()
                    && args.get("task_id").is_none()
                    && args.get("digest").is_none()
                    && (name != "script_tasks" || args.get("action").is_none())
                    && !matches!(
                        args["action"].as_str(),
                        Some(
                            "track"
                                | "snapshot"
                                | "queue"
                                | "queue_status"
                                | "queue_stop"
                                | "queue_watch"
                        )
                    ),
                "unsupported Yomori script options"
            );
            args.as_object_mut().unwrap().remove("provider");
            return Ok(Route::Legacy);
        }
        Some("builtin") => builtin(name, args)?,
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
        ("script_tasks", Some("list")) if args.get("day").is_some() => {
            ensure!(
                only(args, &["provider", "session", "action", "day"])
                    && matches!(
                        args["day"].as_str(),
                        Some("today" | "mon" | "tue" | "wed" | "thu" | "fri" | "sat" | "sun")
                    ),
                "invalid native weekday"
            );
        }
        ("script_patrol", Some("queue_watch")) => {
            ensure!(
                only(
                    args,
                    &["provider", "session", "action", "batch_id", "timeout_secs"]
                ) && args
                    .get("timeout_secs")
                    .is_none_or(|t| t.as_u64().is_some_and(|s| (1..=120).contains(&s))),
                "invalid native patrol"
            );
            crate::queue::batch_id(&args["batch_id"])?;
        }
        ("script_tasks", Some("list" | "status")) => {
            ensure!(
                only(args, &["provider", "session", "action"]),
                "unsupported builtin task filters"
            );
        }
        ("script_run", Some("queue")) => {
            ensure!(
                only(
                    args,
                    &["provider", "session", "action", "items", "confirm_input"]
                ) && args["confirm_input"] == true,
                "confirm the reviewed native queue"
            );
            crate::queue::reviewed_items(&args["items"])?;
        }
        ("script_run", Some("queue_status" | "queue_stop")) => {
            ensure!(
                only(
                    args,
                    &["provider", "session", "action", "batch_id", "confirm_input"]
                ) && (args["action"] == "queue_stop") == (args["confirm_input"] == true),
                "invalid native queue operation"
            );
            crate::queue::batch_id(&args["batch_id"])?;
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
