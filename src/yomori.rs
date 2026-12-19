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
        let id = Uuid::new_v4().to_string();
        let mut request = self
            .client
            .post(format!("http://127.0.0.1:{}/mcp/", self.port))
            .json(&json!({"jsonrpc":"2.0","id":id,"method":method,"params":params}));
        if params["name"] == "yomori_connect" {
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
            4 * 1024 * 1024
        };
        response.take(limit + 1).read_to_end(&mut bytes)?;
        ensure!(bytes.len() as u64 <= limit, "oversized response");
        let v: Value = serde_json::from_slice(&bytes)?;
        // Keep diagnostics useful without forwarding server text, window bindings or leases.
        if v["jsonrpc"] == "2.0"
            && v["id"] == id
            && let Some(code) = v["error"]["code"].as_i64()
        {
            let tool = params["name"].as_str().unwrap_or(method);
            let action = params["arguments"]["action"]
                .as_str()
                .filter(|a| {
                    matches!(
                        *a,
                        "acquire"
                            | "release"
                            | "close"
                            | "move"
                            | "capabilities"
                            | "click"
                            | "mouse_down"
                            | "mouse_up"
                            | "key_down"
                            | "key_up"
                    )
                })
                .unwrap_or("request");
            bail!("Yomori {tool}/{action}: RPC {code}");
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
        let channels: Vec<_>=status["channels"].as_array().context("missing channels")?.iter().map(|c|json!({"id":c["id"],"state":c["state"],"ready":c["mcpReady"],"online":c["agentOnline"],"width":c["width"],"height":c["height"],"mode":c["clientMode"]})).collect();
        Ok(
            json!({"channels":channels,"control_allowed":status["controlAllowed"],"queue_running":status["queue"]["isRunning"],"capabilities":{
                "connect":has("yomori_connect"),
                "window_d3d11":cfg!(windows) && has("yomori_window_frames_open") && has("yomori_frames") && status["frameProtocol"]=="direct_gpu_v1" && status["frameFormats"].as_array().is_some_and(|a|a.iter().any(|v|v=="d3d11")),
                "conditional_queue":has("yomori_conditional_queue"),"group_snapshot":schema("yomori_conditional_queue","action","group_snapshot"),"settings_read":schema("yomori_config","section","script_settings"),"settings_edit":schema("yomori_config_edit","action","script_settings_update")},"login_verified":false}),
        )
    }
}
impl Backend for Local {
    fn call(&self, name: &str, args: Value) -> Result<Value> {
        let result = self.rpc("tools/call", json!({"name":name,"arguments":args}))?;
        if result.get("isError").is_some_and(|v| v != false) {
            let code = result["content"][0]["text"]
                .as_str()
                .filter(|s| s.len() < 100 && s.bytes().all(|b| b.is_ascii_uppercase() || b == b'_'))
                .unwrap_or("unavailable or refused");
            bail!("Yomori {name}: {code}");
        }
        ensure!(
            result["structuredContent"].is_object(),
            "missing structuredContent"
        );
        Ok(result["structuredContent"].clone())
    }
}
