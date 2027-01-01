//! Read-only AUTO-MAS bridge. Protocol reference (not a runtime dependency):
//! github.com/AUTO-MAS-Project/AUTO-MAS @ b3b79d9382e91732f7c596815c23979299aa9de0
//! - app/api/mcp.py:41-76,179-251 (allowlist, server name, mount_http)
//! - app/models/schema.py:5496,6445,6533-6572,6708-6763 (inputs and replies)
//! - app/api/dispatch.py:35-126, app/core/task_manager.py:1209,1588-1647,1825-1849,
//!   1910,2027-2037. A new taskId is a run UUID, not the original config UUID.
//!   instanceIdx is ScriptConfig-only. desktop_guard.py protects display availability,
//!   not session isolation; even a missing handler can yield a successful stop.

use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::collections::HashSet;
use uuid::Uuid;

mod transport;
use transport::Endpoint;

const VERSION: &str = "2025-11-25";
const SCRIPTS: &str = "get_script_api_scripts_get_post";
const QUEUES: &str = "get_queues_api_queue_get_post";
const SNAPSHOT: &str = "get_task_runtime_snapshot_api_dispatch_runtime_snapshot_get";
const STATUS: &str = "get_task_status_api_dispatch_task__task_id__get";
const UNSUPPORTED: &str = "unsupported: AUTO-MAS cannot bind an isolated session without desktop fallback, reviewed configuration digest and owned run with confirmed release";

/// The caller must supply an explicitly configured local port. No discovery by scanning.
/// Only `status` takes a run ID. Results are observations, never input authorization.
pub(crate) fn query(port: u16, action: &str, run_id: Option<&str>) -> Result<Value> {
    validate(action, run_id)?;
    let mut local = transport::Local::new(port)?;
    read_with(action, run_id, |endpoint, body| local.post(endpoint, body))
}

fn valid_id(id: &str) -> bool {
    Uuid::parse_str(id).is_ok_and(|uuid| !uuid.is_nil() && uuid.to_string() == id)
}

fn validate(action: &str, run_id: Option<&str>) -> Result<()> {
    match action {
        "start" | "stop" => bail!(UNSUPPORTED),
        "status" => ensure!(run_id.is_some_and(valid_id), "invalid AUTO-MAS run ID"),
        "capabilities" | "scripts" | "queues" | "snapshot" => {
            ensure!(run_id.is_none(), "unexpected AUTO-MAS run ID")
        }
        _ => bail!("unsupported AUTO-MAS action"),
    }
    Ok(())
}

fn rpc(
    post: &mut impl FnMut(Endpoint, &Value) -> Result<Value>,
    method: &str,
    params: Value,
) -> Result<Value> {
    let id = Uuid::new_v4().to_string();
    let request = json!({"jsonrpc":"2.0","id":id,"method":method,"params":params});
    let mut reply = post(Endpoint::Mcp, &request)?;
    ensure!(
        reply["jsonrpc"] == "2.0"
            && reply["id"] == id
            && reply.get("error").is_none()
            && reply["result"].is_object(),
        "invalid or failed AUTO-MAS RPC reply"
    );
    Ok(reply["result"].take())
}

fn read_with(
    action: &str,
    run_id: Option<&str>,
    mut post: impl FnMut(Endpoint, &Value) -> Result<Value>,
) -> Result<Value> {
    let init = rpc(
        &mut post,
        "initialize",
        json!({"protocolVersion":VERSION,"capabilities":{},
        "clientInfo":{"name":"SaveMyLiver","version":env!("CARGO_PKG_VERSION")}}),
    )?;
    ensure!(
        init["protocolVersion"] == VERSION
            && init["serverInfo"]["name"] == "AUTO-MAS MCP"
            && init["capabilities"]["tools"].is_object(),
        "unexpected AUTO-MAS MCP server"
    );
    post(
        Endpoint::Mcp,
        &json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
    )?;
    let caps = capabilities(&rpc(&mut post, "tools/list", json!({}))?)?;
    if action == "capabilities" {
        return Ok(caps);
    }
    ensure!(caps[action] == true, "unsupported AUTO-MAS capability");
    let params = match action {
        "scripts" | "queues" => return inventory(action, post),
        "snapshot" => json!({"name":SNAPSHOT,"arguments":{}}),
        "status" => json!({"name":STATUS,"arguments":{"task_id":run_id}}),
        _ => bail!("unsupported AUTO-MAS action"),
    };
    let result = rpc(&mut post, "tools/call", params)?;
    let data = tool_data(&result)?;
    match run_id {
        Some(id) => status(&data, id),
        None => snapshot(&data),
    }
}

fn capabilities(list: &Value) -> Result<Value> {
    ensure!(list["nextCursor"].is_null(), "incomplete AUTO-MAS tools");
    let tools = list["tools"].as_array().context("missing AUTO-MAS tools")?;
    let mut seen = HashSet::new();
    let mut caps = json!({"scripts":false,"queues":false,"snapshot":false,"status":false,
        "start":false,"stop":false,"reason":UNSUPPORTED,"input_authorized":false});
    for tool in tools {
        let name = tool["name"].as_str().context("invalid AUTO-MAS tool")?;
        ensure!(seen.insert(name), "duplicate AUTO-MAS tool");
        let (action, param) = match name {
            SCRIPTS => ("scripts", Some("scriptId")),
            QUEUES => ("queues", Some("queueId")),
            SNAPSHOT => ("snapshot", None),
            STATUS => ("status", Some("task_id")),
            _ => continue,
        };
        let schema = &tool["inputSchema"];
        let required_ok = if name == STATUS {
            schema["required"] == json!(["task_id"])
        } else {
            schema
                .get("required")
                .is_none_or(|v| v.as_array().is_some_and(Vec::is_empty))
        };
        caps[action] = json!(
            schema["type"] == "object"
                && required_ok
                && param.is_none_or(|key| schema["properties"][key]["type"] == "string")
        );
    }
    Ok(caps)
}

fn tool_data(result: &Value) -> Result<Value> {
    // fastapi-mcp v0.4.0 server.py:548-566 emits one TextContent containing JSON.
    let item = &result["content"][0];
    ensure!(
        result.get("isError").is_none_or(|v| v == false)
            && result["structuredContent"].is_null()
            && result["content"]
                .as_array()
                .is_some_and(|items| items.len() == 1)
            && item["type"] == "text",
        "invalid or failed AUTO-MAS tool reply"
    );
    let text = item["text"]
        .as_str()
        .context("missing AUTO-MAS tool text")?;
    serde_json::from_str(text)
        .ok()
        .context("invalid AUTO-MAS tool JSON")
}

fn inventory(action: &str, post: impl FnOnce(Endpoint, &Value) -> Result<Value>) -> Result<Value> {
    // app/api/{scripts.py:262-295,queue.py:61-83} require a body. fastapi-mcp 0.4.0
    // server.py:540 drops {}, and openapi/{convert.py:247,utils.py:9} narrows nullable
    // filters to string. Use the two public read routes directly after tools/list,
    // never as a retry, with neither the MCP session header nor any caller arguments.
    let endpoint = match action {
        "scripts" => Endpoint::Scripts,
        "queues" => Endpoint::Queues,
        _ => bail!("invalid AUTO-MAS inventory"),
    };
    let reply = post(endpoint, &json!({}))?;
    ensure!(
        reply["code"] == 200 && reply["status"] == "success",
        "AUTO-MAS inventory failed"
    );
    let index = reply["index"]
        .as_array()
        .context("missing AUTO-MAS index")?;
    let data = reply["data"]
        .as_object()
        .context("missing AUTO-MAS config")?;
    ensure!(index.len() == data.len(), "incomplete AUTO-MAS inventory");
    let mut seen = HashSet::new();
    let mut rows = Vec::new();
    for item in index {
        let id = item["uid"]
            .as_str()
            .filter(|s| valid_id(s))
            .context("invalid AUTO-MAS config ID")?;
        let kind = item["type"]
            .as_str()
            .context("missing AUTO-MAS config type")?;
        ensure!(
            seen.insert(id)
                && kind.ends_with("Config")
                && (kind == "QueueConfig") == (endpoint == Endpoint::Queues),
            "conflicting AUTO-MAS inventory"
        );
        let config = data
            .get(id)
            .filter(|v| v.is_object())
            .context("missing AUTO-MAS config ID")?;
        let name = config["Info"]["Name"]
            .as_str()
            .filter(|s| !s.contains(['/', '\\']) && !s.contains(char::is_control))
            .map(|s| s.chars().take(128).collect::<String>());
        rows.push(json!({"id":id,"name":name}));
    }
    Ok(json!({(action):rows,"input_authorized":false}))
}

fn run_view(row: &Value) -> Result<Value> {
    let id = row["taskId"]
        .as_str()
        .filter(|s| valid_id(s))
        .context("invalid AUTO-MAS task ID")?;
    let script = &row["scriptId"];
    let queue = &row["queueId"];
    ensure!(
        script.is_null() != queue.is_null()
            && [script, queue]
                .iter()
                .any(|v| v.as_str().is_some_and(valid_id))
            && row["stopping"].is_boolean(),
        "ambiguous AUTO-MAS running task"
    );
    Ok(json!({"run_id":id,"script_id":script,"queue_id":queue,"stopping":row["stopping"]}))
}

fn snapshot(data: &Value) -> Result<Value> {
    // TaskRuntimeSnapshot is not OutBase. Absence from it does not prove release.
    ensure!(data.get("code").is_none(), "unexpected AUTO-MAS snapshot");
    let tasks = data["tasks"].as_array().context("missing AUTO-MAS tasks")?;
    let mut seen = HashSet::new();
    let mut runs = Vec::new();
    for row in tasks {
        let run = run_view(row)?;
        ensure!(
            seen.insert(row["taskId"].as_str()),
            "duplicate AUTO-MAS run ID"
        );
        runs.push(run);
    }
    let state = if runs.is_empty() {
        "unknown"
    } else {
        "running"
    };
    Ok(json!({"state":state,"runs":runs,"input_authorized":false}))
}

fn status(data: &Value, id: &str) -> Result<Value> {
    ensure!(data["taskId"] == id, "AUTO-MAS run ID mismatch");
    if data["code"] == 404 {
        return Ok(json!({"run_id":id,"status":"unknown","input_authorized":false}));
    }
    ensure!(data["code"] == 200, "AUTO-MAS run query failed");
    let mut run = run_view(data)?;
    run["status"] = match data["status"].as_str() {
        Some("running") => json!("running"),
        Some("success" | "error" | "cancelled") if data["stopping"] == false => {
            data["status"].clone()
        }
        _ => json!("unknown"),
    };
    run["input_authorized"] = json!(false);
    Ok(run)
}

#[cfg(test)]
mod tests;
