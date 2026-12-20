use crate::repair;
use anyhow::{Context, Result, bail, ensure};
use reqwest::{blocking::Client, redirect, retry};
use serde_json::{Value, json};
use std::{env, io::Read, time::Duration};
use uuid::Uuid;

pub trait Backend {
    fn call(&self, name: &str, args: Value) -> Result<Value>;
}

pub struct Local {
    client: Client,
    pub port: u16,
}

fn compact_error(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        return "unavailable or refused".into();
    }
    trimmed.chars().take(512).collect()
}

impl Local {
    pub fn new() -> Result<Self> {
        let port = env::var("SML_YOMORI_PORT")
            .unwrap_or_else(|_| "23100".into())
            .parse()?;
        ensure!(port != 0, "invalid port");
        let client = Client::builder()
            .no_proxy()
            .redirect(redirect::Policy::none())
            .retry(retry::never())
            .timeout(Duration::from_secs(12))
            .build()?;
        Ok(Self { client, port })
    }
    fn rpc(&self, method: &str, params: Value) -> Result<Value> {
        self.rpc_with_timeout(method, params, None)
    }
    fn rpc_with_timeout(
        &self,
        method: &str,
        params: Value,
        timeout: Option<Duration>,
    ) -> Result<Value> {
        let id = Uuid::new_v4().to_string();
        let mut request = self
            .client
            .post(format!("http://127.0.0.1:{}/mcp/", self.port))
            .json(&json!({"jsonrpc":"2.0","id":id,"method":method,"params":params}));
        if let Some(limit) = timeout {
            request = request.timeout(limit);
        } else if params["name"] == "yomori_connect" {
            request = request.timeout(Duration::from_secs(25));
        }
        if let Ok(token) = env::var("YOMORI_MCP_TOKEN") {
            request = request.bearer_auth(token);
        }
        let response = request.send().context("Yomori loopback unavailable")?;
        ensure!(
            response.status().is_success(),
            "Yomori HTTP {}",
            response.status()
        );
        let mut bytes = Vec::new();
        let limit = if params["name"] == "yomori_window_screenshot" {
            32 * 1024 * 1024
        } else {
            8 * 1024 * 1024
        };
        response.take(limit + 1).read_to_end(&mut bytes)?;
        ensure!(bytes.len() as u64 <= limit, "oversized response");
        let v: Value = serde_json::from_slice(&bytes)?;
        if v["jsonrpc"] == "2.0"
            && v["id"] == id
            && let Some(code) = v["error"]["code"].as_i64()
        {
            let tool = params["name"].as_str().unwrap_or(method);
            let action = params["arguments"]["action"].as_str().unwrap_or("request");
            let detail = v["error"]["message"]
                .as_str()
                .map(compact_error)
                .unwrap_or_default();
            if detail.is_empty() {
                bail!("Yomori {tool}/{action}: RPC {code}");
            }
            bail!("Yomori {tool}/{action}: RPC {code} ({detail})");
        }
        ensure!(
            v["jsonrpc"] == "2.0"
                && v["id"] == id
                && v.get("error").is_none()
                && v["result"].is_object(),
            "invalid Yomori RPC reply"
        );
        Ok(v["result"].clone())
    }
    pub fn list_tools(&self) -> Result<Value> {
        let list = self.rpc("tools/list", json!({}))?;
        Ok(json!({
            "port": self.port,
            "access_mode": repair::access_mode().unwrap_or("standard"),
            "tools": list["tools"]
        }))
    }
    pub fn raw_call(&self, tool: &str, args: Value, timeout_secs: Option<u64>) -> Result<Value> {
        ensure!(
            !tool.is_empty()
                && tool.len() <= 128
                && tool
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.' | b'/')),
            "invalid Yomori tool name"
        );
        ensure!(args.is_object(), "arguments must be a JSON object");
        let timeout = Duration::from_secs(timeout_secs.unwrap_or(30).clamp(1, 120));
        let result = self.rpc_with_timeout(
            "tools/call",
            json!({"name":tool,"arguments":args}),
            Some(timeout),
        )?;
        let mut image = Value::Null;
        let mut text_items = vec![];
        if let Some(items) = result["content"].as_array() {
            for item in items {
                if item["type"] == "image" && image.is_null() {
                    image = item.clone();
                } else {
                    text_items.push(item.clone());
                }
            }
        }
        let mut out = json!({
            "tool": tool,
            "is_error": result.get("isError") == Some(&json!(true)),
            "structured": result.get("structuredContent").cloned().unwrap_or(Value::Null),
            "content": text_items
        });
        if !image.is_null() {
            out["image"] = image;
        }
        Ok(out)
    }
    pub fn capture(&self, args: Value) -> Result<Value> {
        let r = self.rpc(
            "tools/call",
            json!({"name":"yomori_window_screenshot","arguments":args}),
        )?;
        ensure!(
            r.get("isError").is_none_or(|v| v == false)
                && r["content"][0]["type"] == "image"
                && r["content"][0]["mimeType"] == "image/png",
            "window capture refused"
        );
        Ok(r)
    }
    pub fn targets(&self) -> Result<Value> {
        let list = self.rpc("tools/list", json!({}))?;
        let definitions = list["tools"].as_array().context("missing tools")?;
        let has = |name: &str| definitions.iter().any(|d| d["name"] == name);
        let schema = |name: &str, field: &str, key: &str| {
            definitions.iter().any(|d| {
                d["name"] == name
                    && d["inputSchema"]["properties"][field]["enum"]
                        .as_array()
                        .is_some_and(|items| items.iter().any(|v| v == key))
            })
        };
        let status = self.call("yomori_status", json!({"log_lines":0}))?;
        let channels: Vec<_> = status["channels"]
            .as_array()
            .context("missing channels")?
            .iter()
            .map(|c| {
                let mut row = json!({
                    "id": c["id"],
                    "state": c["state"],
                    "ready": c["mcpReady"],
                    "online": c["agentOnline"],
                    "width": c["width"],
                    "height": c["height"],
                    "mode": c["clientMode"]
                });
                for key in ["name", "game", "windowTitle", "processExe", "adapterLuid"] {
                    if let Some(v) = c.get(key).filter(|v| !v.is_null()) {
                        row[key] = v.clone();
                    }
                }
                row
            })
            .collect();
        Ok(json!({
            "access_mode": repair::access_mode().unwrap_or("standard"),
            "channels": channels,
            "control_allowed": status["controlAllowed"],
            "queue_running": status["queue"]["isRunning"],
            "capabilities": {
                "connect": has("yomori_connect"),
                "window_d3d11": cfg!(windows)
                    && has("yomori_window_frames_open")
                    && has("yomori_frames")
                    && status["frameProtocol"] == "direct_gpu_v1"
                    && status["frameFormats"]
                        .as_array()
                        .is_some_and(|a| a.iter().any(|v| v == "d3d11")),
                "conditional_queue": has("yomori_conditional_queue"),
                "group_snapshot": schema("yomori_conditional_queue", "action", "group_snapshot"),
                "tasks": has("yomori_tasks"),
                "scripts": has("yomori_scripts"),
                "window_input": has("yomori_window_input"),
                "settings_read": schema("yomori_config", "section", "script_settings"),
                "settings_edit": schema("yomori_config_edit", "action", "script_settings_update")
            },
            "login_verified": false
        }))
    }
}
impl Backend for Local {
    fn call(&self, name: &str, args: Value) -> Result<Value> {
        let result = self.rpc("tools/call", json!({"name":name,"arguments":args}))?;
        if result.get("isError").is_some_and(|v| v != false) {
            let detail = result["content"][0]["text"]
                .as_str()
                .map(compact_error)
                .unwrap_or_else(|| "unavailable or refused".into());
            bail!("Yomori {name}: {detail}");
        }
        if result["structuredContent"].is_object() {
            return Ok(result["structuredContent"].clone());
        }
        if let Some(text) = result["content"][0]["text"].as_str()
            && let Ok(parsed) = serde_json::from_str::<Value>(text)
            && parsed.is_object()
        {
            return Ok(parsed);
        }
        bail!("missing structuredContent")
    }
}
