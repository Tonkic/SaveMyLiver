//! One action table for tool discovery, offline help and argument checks.
use crate::queue;
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};

struct Action {
    name: &'static str,
    required: &'static [&'static str],
    optional: &'static [&'static str],
    hint: &'static str,
}

const ACTIONS: &[Action] = &[
    Action {
        name: "status",
        required: &[],
        optional: &[],
        hint: "查询原操作，有未决记录时不重发。",
    },
    Action {
        name: "discover",
        required: &[],
        optional: &[],
        hint: "查看旧版任务、通道和预设。只复用已核实的 recipe，不按名称猜测。",
    },
    Action {
        name: "validate",
        required: &["recipe"],
        optional: &[],
        hint: "离线校验 recipe（format:1、project_id、preset_id），不验证安装或授权。",
    },
    Action {
        name: "preview",
        required: &["channel_id", "recipe"],
        optional: &["task_id", "update_from"],
        hint: "用已连接的 channel_id 和 recipe 预览。多候选须核实 task_id；仅明确升级时传当前版本 update_from。",
    },
    Action {
        name: "apply",
        required: &["channel_id", "recipe", "digest", "confirm_update"],
        optional: &["task_id", "update_from"],
        hint: "核对影响范围并取得用户确认后，已有 full 权限才可用原预览参数、预览 digest 和 confirm_update:true 应用一项。",
    },
    Action {
        name: "resolve",
        required: &["digest", "confirm_update", "confirm_resolved"],
        optional: &[],
        hint: "核实原操作已结束并处理后，已有 full 权限才可用本次 status 的 digest、confirm_update:true 和 confirm_resolved:true 关闭记录。",
    },
    Action {
        name: "help",
        required: &[],
        optional: &["topic"],
        hint: "离线查看动作列表；传 topic 查一个动作的参数，不执行该动作。",
    },
];

pub(crate) fn actions() -> Vec<&'static str> {
    ACTIONS.iter().map(|a| a.name).collect()
}

fn find(name: &str) -> Option<&'static Action> {
    ACTIONS.iter().find(|a| a.name == name)
}

pub(super) fn check(args: &Value) -> Result<()> {
    let name = args["action"].as_str().context("action required")?;
    let action = find(name).context("unknown daily_update action")?;
    for key in args.as_object().context("arguments required")?.keys() {
        ensure!(
            key == "action"
                || action.required.contains(&key.as_str())
                || action.optional.contains(&key.as_str()),
            "{name}: unexpected {key}; use help with topic={name}"
        );
    }
    for &key in action.required {
        ensure!(
            args.get(key).is_some(),
            "{name}: missing {key}; use help with topic={name}"
        );
    }
    if let Some(recipe) = args.get("recipe") {
        super::plan::validate(recipe)?;
    }
    for key in ["channel_id", "task_id"] {
        if let Some(id) = args.get(key) {
            queue::id(id).with_context(|| format!("{name}: invalid {key}"))?;
        }
    }
    if let Some(version) = args.get("update_from") {
        ensure!(
            version.as_str().is_some_and(|v| !v.trim().is_empty()),
            "invalid update_from"
        );
    }
    if let Some(digest) = args.get("digest") {
        ensure!(queue::digest(digest), "{name}: invalid digest");
    }
    Ok(())
}

pub(super) fn help(args: &Value) -> Result<Value> {
    let Some(topic) = args.get("topic") else {
        return Ok(guide(json!({"actions":actions(),"next":"status"})));
    };
    let action = topic
        .as_str()
        .and_then(find)
        .context("unknown help topic")?;
    Ok(
        json!({"topic":action.name,"required":action.required,"optional":action.optional,"hint":action.hint}),
    )
}

// Presentation only: never include guidance in a preview digest or a controller request.
pub(super) fn guide(mut result: Value) -> Value {
    let hint = match result["next"].as_str().unwrap_or_default() {
        "create_channel_in_yomori" => "请本人在 Yomori 创建并连接通道，再查 discover。",
        "connect_channel_in_yomori" => "请先在 Yomori 连接目标通道，再查 discover。",
        "review_in_yomori" if result["pending"] == true => {
            "回执不明，不重发。请本人在 Yomori 核实操作和结果，未确认结束前保留记录。"
        }
        "review_in_yomori" => {
            "绑定一致，不代表已启用或执行成功。请本人核对登录、脚本选项和资源预算。"
        }
        "preview" if result.get("verified").is_some() => {
            "去掉 update_from、摘要和确认参数，用原 channel_id 和 recipe 重新预览；原先指定的 task_id 保留。"
        }
        next => match find(next) {
            Some(action) => action.hint,
            None => return result,
        },
    };
    result["hint"] = json!(hint);
    result
}
