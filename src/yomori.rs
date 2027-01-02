use crate::local_paths::access;
use anyhow::{Context, Result, bail, ensure};
use reqwest::{blocking::Client, redirect, retry};
use serde_json::{Value, json};
use std::{env, io::Read, sync::OnceLock, time::Duration};
#[cfg(windows)]
use std::{path::PathBuf, time::Instant};
use uuid::Uuid;

pub(crate) mod receipts;
pub(crate) mod runs;

// One private caller per long-lived MCP process. Never expose it in tool output,
// pending files or logs. A different caller must not inherit a handoff.
fn input_client() -> &'static str {
    static CLIENT: OnceLock<String> = OnceLock::new();
    CLIENT.get_or_init(|| Uuid::new_v4().simple().to_string())
}

pub trait Backend {
    fn call(&self, name: &str, args: Value) -> Result<Value>;
    fn can_check_lost_input(&self, _error: &anyhow::Error) -> bool {
        false
    }
}

#[derive(Debug, Clone, Default)]
pub struct Protocol {
    pub screenshot_v2: bool,
    pub screenshot_exclude_cursor: bool,
    pub window_screenshot_v1: bool,
    pub frames: bool,
    pub frames_open_v2: bool,
    pub frames_exclude_cursor: bool,
    pub window_frames_open_v1: bool,
    pub input_v2: bool,
    pub input_commands: bool,
    pub input_keys_v2: bool,
    pub move_relative_v2: bool,
    pub window_input_v1: bool,
    pub window_v2: bool,
    pub window_close_v2: bool,
    pub stop_v2: bool,
    pub conditional_queue: bool,
    pub tasks: bool,
    pub run_status: bool,
    pub input_request: bool,
    pub wait_events: bool,
    pub task_transfer: bool,
    pub tasks_stop_script_only: bool,
    pub scripts: bool,
    pub config: bool,
    pub connect: bool,
}

impl Protocol {
    pub fn from_definitions(definitions: &[Value]) -> Self {
        let has = |name: &str| definitions.iter().any(|d| d["name"] == name);
        let has_prop = |name: &str, field: &str| {
            definitions.iter().any(|d| {
                d["name"] == name
                    && d["inputSchema"]["properties"]
                        .as_object()
                        .is_some_and(|props| props.contains_key(field))
            })
        };
        let schema = |name: &str, field: &str, key: &str| {
            definitions.iter().any(|d| {
                d["name"] == name
                    && d["inputSchema"]["properties"][field]["enum"]
                        .as_array()
                        .is_some_and(|items| items.iter().any(|v| v == key))
            })
        };
        let command_schema = definitions
            .iter()
            .find(|d| d["name"] == "yomori_input")
            .map(|d| &d["inputSchema"]["properties"]);
        let declares_commands = command_schema
            .is_some_and(|p| p.get("commands").is_some() || p.get("request_id").is_some());
        let input_commands = command_schema.is_some_and(|p| {
            p["commands"]["type"] == "array"
                && ["target", "channel_id", "request_id"]
                    .iter()
                    .all(|k| p.get(*k).is_some())
        });
        let command_supports = |kind: &str, field: &str| {
            command_schema.is_some_and(|p| {
                p["commands"]["items"]["oneOf"]
                    .as_array()
                    .is_some_and(|variants| {
                        variants.iter().any(|v| {
                            v["properties"]["type"]["const"] == kind
                                && v["properties"].get(field).is_some()
                        })
                    })
            })
        };
        Self {
            screenshot_v2: has("yomori_screenshot"),
            screenshot_exclude_cursor: has_prop("yomori_screenshot", "exclude_cursor"),
            window_screenshot_v1: has("yomori_window_screenshot"),
            frames: has("yomori_frames"),
            frames_open_v2: schema("yomori_frames", "action", "open"),
            frames_exclude_cursor: has_prop("yomori_frames", "exclude_cursor"),
            window_frames_open_v1: has("yomori_window_frames_open"),
            input_v2: has("yomori_input") && (!declares_commands || input_commands),
            input_commands,
            input_keys_v2: if declares_commands {
                input_commands && command_supports("press", "keys")
            } else {
                has_prop("yomori_input", "keys")
            },
            move_relative_v2: if declares_commands {
                input_commands
                    && command_supports("move_relative", "dx")
                    && command_supports("move_relative", "dy")
            } else {
                schema("yomori_input", "action", "move_relative")
            },
            window_input_v1: has("yomori_window_input"),
            window_v2: has("yomori_window"),
            window_close_v2: schema("yomori_window", "action", "close"),
            stop_v2: has("yomori_stop"),
            conditional_queue: has("yomori_conditional_queue"),
            // This flag gates the legacy task-ID callers, not calendar discovery.
            tasks: definitions
                .iter()
                .filter(|d| d["name"] == "yomori_tasks")
                .count()
                == 1
                && schema("yomori_tasks", "action", "list")
                && schema("yomori_tasks", "action", "start")
                && !schema("yomori_tasks", "action", "preview")
                && ![
                    "day",
                    "rule",
                    "slot_id",
                    "expected_revision",
                    "step_indices",
                ]
                .iter()
                .any(|key| has_prop("yomori_tasks", key)),
            run_status: schema("yomori_status", "view", "run"),
            input_request: schema("yomori_status", "view", "input_request"),
            wait_events: schema("yomori_tasks", "action", "wait"),
            task_transfer: ["handoff", "review", "continue", "skip", "restart"]
                .iter()
                .all(|op| schema("yomori_tasks", "action", op)),
            tasks_stop_script_only: has_prop("yomori_tasks", "stop_script_only"),
            scripts: has("yomori_scripts"),
            config: has("yomori_config"),
            connect: has("yomori_connect"),
        }
    }
}

pub struct Local {
    client: Client,
    pub port: u16,
    protocol_cache: OnceLock<Protocol>,
}

// Match the controller's explicit pre-open refusal, never a transport timeout or
// arbitrary text returned by a tool. Keep the original diagnostic for callers.
const GPU_NOT_READY: &str = "直连显存源未就绪或连接方式已更换，拒绝降级截图";

#[derive(Debug)]
pub(crate) struct GpuSourceNotReady;

impl std::fmt::Display for GpuSourceNotReady {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Yomori yomori_frames/open: RPC -32603 ({GPU_NOT_READY})")
    }
}

impl std::error::Error for GpuSourceNotReady {}

fn gpu_open_refused(params: &Value, error: &Value) -> bool {
    params["name"] == "yomori_frames"
        && params["arguments"]["action"] == "open"
        && error["code"] == -32603
        && error["message"] == GPU_NOT_READY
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
    pub(crate) fn configured_port() -> Result<u16> {
        let port = env::var("SML_YOMORI_PORT")
            .unwrap_or_else(|_| "23100".into())
            .parse()?;
        ensure!(port != 0, "invalid port");
        Ok(port)
    }

    pub fn new() -> Result<Self> {
        let port = Self::configured_port()?;
        let client = Client::builder()
            .no_proxy()
            .redirect(redirect::Policy::none())
            .retry(retry::never())
            .timeout(Duration::from_secs(12))
            .build()?;
        Ok(Self {
            client,
            port,
            protocol_cache: OnceLock::new(),
        })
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
        if params["name"] == "yomori_input"
            || (params["name"] == "yomori_status" && params["arguments"]["view"] == "input_request")
            || (params["name"] == "yomori_tasks" && params["arguments"].get("request_id").is_some())
        {
            let mut client = reqwest::header::HeaderValue::from_str(input_client())?;
            client.set_sensitive(true);
            request = request.header("X-Yomori-Input-Client", client);
        }
        if let Some(limit) = timeout {
            request = request.timeout(limit);
        } else if params["name"] == "yomori_tasks" && params["arguments"]["action"] == "wait" {
            request = request.timeout(Duration::from_secs(20));
        } else if params["name"] == "yomori_input" {
            request = request.timeout(Duration::from_secs(32));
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
        let limit = if matches!(
            params["name"].as_str(),
            Some("yomori_window_screenshot" | "yomori_screenshot")
        ) {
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
            if method == "tools/call"
                && v.get("result").is_none()
                && gpu_open_refused(&params, &v["error"])
            {
                return Err(GpuSourceNotReady.into());
            }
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
            "access_mode": access::access_mode().unwrap_or("standard"),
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
    pub fn protocol(&self) -> Result<Protocol> {
        if let Some(cached) = self.protocol_cache.get() {
            return Ok(cached.clone());
        }
        let list = self.rpc("tools/list", json!({}))?;
        let definitions = list["tools"].as_array().context("missing tools")?;
        let parsed = Protocol::from_definitions(definitions);
        let _ = self.protocol_cache.set(parsed.clone());
        Ok(parsed)
    }
    pub fn screenshot(&self, args: Value) -> Result<(Value, String)> {
        let r = self.rpc(
            "tools/call",
            json!({"name":"yomori_screenshot","arguments":args}),
        )?;
        if r.get("isError").is_some_and(|v| v != false) {
            let detail = r["content"][0]["text"]
                .as_str()
                .map(compact_error)
                .unwrap_or_else(|| "screenshot refused".into());
            bail!("Yomori yomori_screenshot: {detail}");
        }
        let items = r["content"].as_array().context("missing content")?;
        let image = items
            .iter()
            .find(|item| item["type"] == "image" && item["mimeType"] == "image/png")
            .and_then(|item| item["data"].as_str())
            .context("missing png screenshot")?
            .to_owned();
        let meta = if r["structuredContent"].is_object() {
            r["structuredContent"].clone()
        } else {
            items
                .iter()
                .find_map(|item| item["text"].as_str())
                .and_then(|text| serde_json::from_str::<Value>(text).ok())
                .filter(Value::is_object)
                .unwrap_or_else(|| json!({}))
        };
        Ok((meta, image))
    }
    pub fn windows(&self, channel: &str, process_exe: Option<&str>) -> Result<Value> {
        let mut args = json!({"action":"list","channel":channel});
        if let Some(exe) = process_exe {
            args["process_exe"] = json!(exe);
        }
        self.call("yomori_window", args)
    }
    pub fn activate_window(
        &self,
        channel: &str,
        process_exe: &str,
        window_ref: Option<&str>,
    ) -> Result<Value> {
        let mut args = json!({"action":"activate","channel":channel,"process_exe":process_exe});
        if let Some(r) = window_ref {
            args["window_ref"] = json!(r);
        }
        self.call("yomori_window", args)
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
        self.target_snapshot(false).map(|(v, _)| v)
    }
    pub fn targets_overview(&self) -> Result<Value> {
        let (mut out, proto) = self.target_snapshot(true)?;
        let tasks = if proto.scripts {
            self.call("yomori_scripts", json!({"action":"installed"}))
                .ok()
                .filter(|v| v["hasMore"] != true && v["nextCursor"].is_null())
                .and_then(|v| v["tasks"].as_array().cloned())
                .unwrap_or_default()
        } else {
            vec![]
        };
        let mut windows_by_channel = std::collections::HashMap::new();
        if proto.window_v2
            && let Some(channels) = out["channels"].as_array()
        {
            for c in channels {
                if c["state"] == "Connected"
                    && c["ready"] == true
                    && c["online"] == true
                    && let Some(id) = c["id"].as_str()
                    && let Ok(reply) = self.windows(id, None)
                {
                    windows_by_channel.insert(id.to_owned(), reply);
                }
            }
        }
        enrich_overview(&mut out, &tasks, &windows_by_channel);
        Ok(out)
    }
    fn target_snapshot(&self, overview: bool) -> Result<(Value, Protocol)> {
        let list = self.rpc("tools/list", json!({}))?;
        let definitions = list["tools"].as_array().context("missing tools")?;
        let proto = Protocol::from_definitions(definitions);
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
                if let Some(locked) = c.get("inputLocked").and_then(Value::as_bool) {
                    row["input_locked"] = json!(locked);
                }
                if overview && !c["queue"].is_null() {
                    // Only the projected task is exposed by enrich_overview.
                    row["queue"] = c["queue"].clone();
                }
                row
            })
            .collect();
        let input_protocol = if proto.window_input_v1 {
            "v1_lease"
        } else if proto.input_commands {
            "commands"
        } else if proto.input_v2 {
            "v2_stateless"
        } else {
            "none"
        };
        let out = json!({
            "access_mode": access::access_mode().unwrap_or("standard"),
            "controller_version": status.get("controllerVersion").cloned().unwrap_or(Value::Null),
            "channels": channels,
            "control_allowed": status["controlAllowed"],
            "queue_running": status["queue"]["isRunning"],
            "queue": status.get("queue").cloned().unwrap_or(Value::Null),
            "capabilities": {
                "connect": proto.connect,
                "window_d3d11": cfg!(windows)
                    && (proto.window_frames_open_v1 || proto.frames_open_v2)
                    && proto.frames
                    && status["frameProtocol"] == "direct_gpu_v1"
                    && status["frameFormats"]
                        .as_array()
                        .is_some_and(|a| a.iter().any(|v| v == "d3d11")),
                "screenshot": proto.screenshot_v2 || proto.window_screenshot_v1,
                "conditional_queue": proto.conditional_queue,
                "group_snapshot": schema("yomori_conditional_queue", "action", "group_snapshot"),
                "tasks": proto.tasks,
                "scripts": proto.scripts,
                "config": proto.config,
                "window_manage": proto.window_v2,
                "window_close": proto.window_close_v2,
                "stop": proto.stop_v2,
                "stop_script_only": proto.tasks_stop_script_only,
                "exclude_cursor": proto.screenshot_exclude_cursor || proto.frames_exclude_cursor,
                "window_input": proto.window_input_v1 || proto.input_v2,
                "move_relative": proto.move_relative_v2,
                "native_chord": proto.input_keys_v2,
                "input_protocol": input_protocol,
                "input_request": proto.input_request,
                "run_status": proto.run_status,
                "wait_events": proto.wait_events,
                "task_transfer": proto.task_transfer,
                "settings_read": schema("yomori_config", "section", "script_settings")
                    || schema("yomori_config", "section", "settings"),
                "settings_edit": schema("yomori_config_edit", "action", "script_settings_update")
                    || schema("yomori_config", "action", "settings_update")
            },
            "login_verified": false
        });
        Ok((out, proto))
    }
}

fn is_shell_window(exe: &str, class_name: &str) -> bool {
    exe.eq_ignore_ascii_case("explorer.exe")
        || matches!(
            class_name,
            "Shell_TrayWnd" | "Progman" | "WorkerW" | "Microsoft.UI.Content.PopupWindowSiteBridge"
        )
}

fn window_pid(window: &Value) -> Option<u32> {
    let mut pid = None;
    for key in ["pid", "process_id", "processId"] {
        let v = &window[key];
        if v.is_null() {
            continue;
        }
        let n = match v.as_str() {
            Some(s) => s
                .strip_prefix("0x")
                .or_else(|| s.strip_prefix("0X"))
                .map_or_else(|| s.parse::<u32>(), |s| u32::from_str_radix(s, 16))
                .ok()?,
            None => u32::try_from(v.as_u64()?).ok()?,
        };
        if n == 0 || pid.is_some_and(|old| old != n) {
            return None;
        }
        pid = Some(n);
    }
    pid
}

fn summarize_windows(reply: &Value) -> (Vec<Value>, Vec<String>) {
    let Some(rows) = reply["windows"].as_array() else {
        return (vec![], vec![]);
    };
    let mut windows = vec![];
    let mut active_apps = vec![];
    for w in rows {
        if w["visible"] == false {
            continue;
        }
        let exe = w["process_exe"]
            .as_str()
            .or_else(|| w["processExe"].as_str())
            .unwrap_or_default();
        if exe.is_empty() {
            continue;
        }
        let class_name = w["class_name"].as_str().unwrap_or_default();
        let (width, height) = w["client_bounds"]
            .as_array()
            .or_else(|| w["bounds"].as_array())
            .and_then(|b| {
                if b.len() != 4 {
                    return None;
                }
                let width = b[2].as_i64()? - b[0].as_i64()?;
                let height = b[3].as_i64()? - b[1].as_i64()?;
                (width > 0 && height > 0).then_some((width as u64, height as u64))
            })
            .unwrap_or((0, 0));
        let shell = is_shell_window(exe, class_name);
        let foreground = w["foreground"] == true;
        if !shell && !active_apps.iter().any(|item| item == exe) {
            active_apps.push(exe.to_owned());
        }
        let mut row = json!({
            "process_exe": exe,
            "foreground": foreground,
            "width": width,
            "height": height,
            "shell": shell
        });
        if !shell && let Some(pid) = window_pid(w) {
            row["pid"] = json!(pid);
        }
        windows.push(row);
    }
    windows.sort_by_key(|w| (w["shell"] == true, w["foreground"] != true));
    windows.truncate(8);
    (windows, active_apps)
}

fn task_name(q: &Value) -> Option<&str> {
    q["currentTask"]
        .as_str()
        .map(str::trim)
        .filter(|s| !matches!(*s, "" | "-" | "－"))
}

fn match_task<'a>(tasks: &'a [Value], q: &Value, owner: Option<&str>) -> Option<&'a Value> {
    let id = &q["currentTaskId"];
    let mut candidates = tasks.iter().filter(|t| {
        owner.is_none_or(|ch| t["channelId"] == ch)
            && if id.is_null() || id == "" {
                task_name(q)
                    .is_some_and(|name| t["name"].as_str().is_some_and(|n| n.trim() == name))
            } else {
                id.is_string() && t["taskId"] == *id
            }
    });
    candidates.next().filter(|_| candidates.next().is_none())
}

fn task_view(q: &Value, matched: Option<&Value>) -> Value {
    json!({
        "name": matched.and_then(|t| t["name"].as_str()).filter(|s| !s.trim().is_empty()).or_else(|| task_name(q)).unwrap_or("队列任务"),
        "progress": q["progress"], "elapsed": q["elapsed"], "status": q["statusText"],
        "type": matched.and_then(|t| t["type"].as_str()),
        "task_id": matched.and_then(|t| t["taskId"].as_str())
    })
}

fn enrich_overview(
    out: &mut Value,
    tasks: &[Value],
    windows_by_channel: &std::collections::HashMap<String, Value>,
) {
    let queue = out["queue"].clone();
    let queue_running = queue["isRunning"] == true;

    // A selected task can be disabled in the saved list. Neither its order nor
    // a recent channel log identifies the owner of an ambiguous global label.
    let owner = &queue["channelId"];
    let unscoped = owner.is_null() || owner == "";
    let matched_task = match_task(tasks, &queue, owner.as_str().filter(|s| !s.is_empty()));
    let running_channel_id = if unscoped {
        matched_task.and_then(|t| t["channelId"].as_str())
    } else {
        owner.as_str()
    }
    .filter(|id| {
        queue_running
            && !id.is_empty()
            && out["channels"].as_array().is_some_and(|rows| {
                let mut channels = rows.iter().filter(|row| row["id"] == *id);
                channels.next().is_some_and(|c| {
                    c["state"] == "Connected" && c["ready"] == true && c["online"] == true
                }) && channels.next().is_none()
            })
    });
    if unscoped && let Some(id) = running_channel_id {
        out["queue"]["channelId"] = json!(id);
    }

    let Some(channels) = out["channels"].as_array_mut() else {
        return;
    };
    let mut ids = std::collections::HashSet::new();
    let mut duplicate = std::collections::HashSet::new();
    for id in channels.iter().filter_map(|c| c["id"].as_str()) {
        if !ids.insert(id.to_owned()) {
            duplicate.insert(id.to_owned());
        }
    }
    for c in channels.iter_mut() {
        let ch_id = c["id"].as_str().unwrap_or_default().to_owned();
        let ready = c["state"] == "Connected" && c["ready"] == true && c["online"] == true;

        let mut ch_tasks: Vec<&Value> = tasks
            .iter()
            .filter(|t| t["channelId"].as_str() == Some(ch_id.as_str()) && t["enabled"] == true)
            .collect();
        ch_tasks.sort_by_key(|t| t["order"].as_u64().unwrap_or(u64::MAX));
        let enabled_tasks: Vec<Value> = ch_tasks
            .into_iter()
            .map(|t| {
                json!({
                    "name": t["name"],
                    "task_id": t["taskId"],
                    "order": t["order"],
                    "type": t["type"],
                    "game": t["game"],
                    "script": t["script"]
                })
            })
            .collect();
        c["enabled_tasks"] = json!(enabled_tasks);

        let global_here = running_channel_id == Some(ch_id.as_str());
        let local = c.as_object_mut().and_then(|row| row.remove("queue"));
        if ready && let Some(mut q) = local {
            let owner = &q["channelId"];
            let id = &q["currentTaskId"];
            let global_id = &queue["currentTaskId"];
            let has_id = !id.is_null() && id != "";
            let has_global_id = !global_id.is_null() && global_id != "";
            let conflict = global_here
                && if has_id && has_global_id {
                    id != global_id
                } else {
                    task_name(&q)
                        .zip(task_name(&queue))
                        .is_some_and(|(a, b)| a != b)
                };
            if ch_id.is_empty()
                || duplicate.contains(&ch_id)
                || (!owner.is_null() && owner != "" && owner != ch_id.as_str())
                || !q["isRunning"].is_boolean()
                || q["hasAbnormal"] == true
                || (!id.is_null() && !id.is_string())
                || conflict
                || (global_here && q["isRunning"] == false)
            {
                c["task_uncertain"] = json!(true);
            } else if q["isRunning"] == true {
                // Only fill missing fields from a compatible queue with a known owner.
                let same_task = !has_id
                    || id == global_id
                    || (task_name(&q).is_some() && task_name(&q) == task_name(&queue));
                if global_here && same_task {
                    if task_name(&q).is_none() {
                        q["currentTask"] = queue["currentTask"].clone();
                    }
                    if !has_id {
                        q["currentTaskId"] = global_id.clone();
                    }
                    for key in ["progress", "elapsed", "statusText"] {
                        if q[key].is_null() {
                            q[key] = queue[key].clone();
                        }
                    }
                }
                c["running_task"] = task_view(&q, match_task(tasks, &q, Some(&ch_id)));
            }
        } else if global_here {
            c["running_task"] = task_view(&queue, matched_task);
        } else if ready && queue_running && running_channel_id.is_none() {
            c["task_uncertain"] = json!(true);
        }

        let (windows, active_apps) = windows_by_channel
            .get(&ch_id)
            .map(summarize_windows)
            .unwrap_or_default();
        c["windows"] = json!(windows);
        c["active_apps"] = json!(active_apps);

        let summary = if !ready {
            if c["state"] == "Connected" {
                "连接中".to_owned()
            } else {
                "未连接".to_owned()
            }
        } else if c["task_uncertain"] == true {
            if queue_running {
                "队列运行中（归属未确认）"
            } else {
                "任务待确认"
            }
            .to_owned()
        } else if let Some(task) = c.get("running_task") {
            let name = task["name"].as_str().unwrap_or("队列任务");
            let progress = task["progress"].as_str().unwrap_or_default();
            let elapsed = task["elapsed"].as_str().unwrap_or_default();
            match (progress.is_empty(), elapsed.is_empty()) {
                (false, false) => format!("队列任务：{name}（{progress} · 已耗时 {elapsed}）"),
                (true, false) => format!("队列任务：{name}（已耗时 {elapsed}）"),
                _ => format!("队列任务：{name}"),
            }
        } else if let Some(app) = active_apps.first() {
            format!("运行中窗口：{app}")
        } else {
            "当前空闲（桌面）".to_owned()
        };
        c["activity_summary"] = json!(summary);
    }
}

#[cfg(windows)]
pub fn discover_yomori_exe() -> Option<PathBuf> {
    if let Some(custom) = env::var_os("SML_YOMORI_EXE") {
        let path = PathBuf::from(custom);
        if path.is_file() {
            return Some(path);
        }
    }
    let mut candidates = vec![];
    for var in ["ProgramFiles", "LOCALAPPDATA", "ProgramFiles(x86)"] {
        if let Some(base) = env::var_os(var) {
            candidates.push(PathBuf::from(base).join("Yomori").join("Yomori.exe"));
        }
    }
    candidates.into_iter().find(|p| p.is_file())
}

pub fn launch_controller(timeout_secs: Option<u64>) -> Result<Value> {
    let api = Local::new()?;
    if let Ok(status) = api.call("yomori_status", json!({"log_lines":0})) {
        return Ok(json!({
            "running": true,
            "already_running": true,
            "launched": false,
            "port": api.port,
            "controller_version": status.get("controllerVersion").cloned().unwrap_or(Value::Null),
            "channels": status.get("channels").cloned().unwrap_or_else(|| json!([]))
        }));
    }
    #[cfg(not(windows))]
    {
        let _ = timeout_secs;
        Ok(json!({
            "running": false,
            "installed": false,
            "launched": false,
            "port": api.port,
            "hint": "Yomori controller requires Windows."
        }))
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        use std::process::{Command, Stdio};
        let Some(exe) = discover_yomori_exe() else {
            return Ok(json!({
                "running": false,
                "installed": false,
                "launched": false,
                "port": api.port,
                "hint": "Yomori.exe not found in standard directories (Program Files\\Yomori or %LOCALAPPDATA%\\Yomori). Install Yomori or set SML_YOMORI_EXE, then create channels in Yomori."
            }));
        };
        let work_dir = exe.parent().context("missing Yomori directory")?;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        const ERROR_ELEVATION_REQUIRED: i32 = 740;
        if let Err(err) = Command::new(&exe)
            .current_dir(work_dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NEW_PROCESS_GROUP)
            .spawn()
        {
            if err.raw_os_error() == Some(ERROR_ELEVATION_REQUIRED) {
                use windows::Win32::UI::Shell::ShellExecuteW;
                use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
                use windows::core::{HSTRING, w};

                let exe_h = HSTRING::from(exe.as_os_str());
                let dir_h = HSTRING::from(work_dir.as_os_str());
                // SAFETY: UTF-16 HSTRING values live for the duration of the synchronous ShellExecuteW call.
                let result = unsafe {
                    ShellExecuteW(None, w!("runas"), &exe_h, None, &dir_h, SW_SHOWNORMAL)
                };
                let code = result.0 as isize;
                anyhow::ensure!(
                    code > 32,
                    "failed to start {} with UAC elevation (ShellExecute: {code}); approve the UAC prompt or launch Yomori manually",
                    exe.display()
                );
            } else {
                return Err(err).with_context(|| format!("failed to start {}", exe.display()));
            }
        }
        let limit = Duration::from_secs(timeout_secs.unwrap_or(20).clamp(1, 60));
        let start = Instant::now();
        while start.elapsed() < limit {
            std::thread::sleep(Duration::from_millis(500));
            if let Ok(status) = api.call("yomori_status", json!({"log_lines":0})) {
                return Ok(json!({
                    "running": true,
                    "already_running": false,
                    "launched": true,
                    "exe": exe.display().to_string(),
                    "port": api.port,
                    "controller_version": status.get("controllerVersion").cloned().unwrap_or(Value::Null),
                    "channels": status.get("channels").cloned().unwrap_or_else(|| json!([]))
                }));
            }
        }
        Ok(json!({
            "running": false,
            "installed": true,
            "launched": true,
            "exe": exe.display().to_string(),
            "port": api.port,
            "hint": "Yomori.exe was launched but its MCP endpoint did not respond in time. Verify MCP is enabled in Yomori Settings -> Developer."
        }))
    }
}
impl Backend for Local {
    fn can_check_lost_input(&self, error: &anyhow::Error) -> bool {
        self.protocol_cache.get().is_some_and(|p| p.input_request)
            && (error.is::<reqwest::Error>() || error.is::<std::io::Error>())
    }

    fn call(&self, name: &str, args: Value) -> Result<Value> {
        if name == "yomori_tasks" && args["action"] == "start" {
            ensure!(
                self.protocol()?.tasks,
                "legacy task submission unavailable; inspect the current task protocol"
            );
        }
        let result = self.rpc("tools/call", json!({"name":name,"arguments":args}))?;
        if result.get("isError").is_some_and(|v| v != false) {
            if result["isError"] == true
                && (name == "yomori_input"
                    || (name == "yomori_status" && args["view"] == "input_request"))
                && result["structuredContent"].is_object()
                && result["structuredContent"]["success"] == false
                && result["structuredContent"]["request_id"] == args["request_id"]
                && args["request_id"].is_string()
            {
                return Err(receipts::Refusal(result["structuredContent"].clone()).into());
            }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gpu_refusal_requires_the_exact_open_error() {
        let detail = "直连显存源未就绪或连接方式已更换，拒绝降级截图";
        let open = json!({"name":"yomori_frames","arguments":{"action":"open"}});
        let error = json!({"code":-32603,"message":detail});
        assert!(gpu_open_refused(&open, &error));
        for action in ["acquire", "release", "close"] {
            let mut other = open.clone();
            other["arguments"]["action"] = json!(action);
            assert!(!gpu_open_refused(&other, &error));
        }
        assert!(!gpu_open_refused(
            &open,
            &json!({"code":-32603,"message":"other error"})
        ));
        assert!(!gpu_open_refused(
            &open,
            &json!({"code":-32602,"message":detail})
        ));
        assert!(!gpu_open_refused(
            &json!({"name":"yomori_input","arguments":{"action":"open"}}),
            &error
        ));
    }

    #[test]
    fn channel_queues_show_independent_tasks_and_reject_conflicts() {
        let mut state = json!({"queue":{"isRunning":true,"channelId":"a","currentTaskId":"x"},
        "channels":[
            {"id":"a","state":"Connected","online":true,"ready":true,
             "queue":{"isRunning":true,"currentTaskId":"x","elapsed":"00:01:02"}},
            {"id":"b","state":"Connected","online":true,"ready":true,
             "queue":{"isRunning":true,"currentTask":"second","progress":"2/3"}},
            {"id":"c","state":"Connected","online":true,"ready":true,
             "queue":{"isRunning":true,"channelId":"b","currentTask":"wrong"}}
        ]});
        let mut conflict = state.clone();
        let tasks = [json!({"taskId":"x","channelId":"a","name":"first"})];
        enrich_overview(&mut state, &tasks, &Default::default());
        let rows = &state["channels"];
        assert_eq!(rows[0]["running_task"]["name"], "first");
        assert_eq!(rows[0]["running_task"]["elapsed"], "00:01:02");
        assert_eq!(rows[1]["running_task"]["name"], "second");
        assert_eq!(rows[1]["running_task"]["progress"], "2/3");
        assert!(rows[1]["running_task"]["elapsed"].is_null());
        assert_eq!(rows[2]["task_uncertain"], true);
        assert!(rows[2]["running_task"].is_null());
        conflict["channels"][0]["queue"]["currentTaskId"] = json!("changed");
        enrich_overview(&mut conflict, &tasks, &Default::default());
        assert_eq!(conflict["channels"][0]["task_uncertain"], true);
        assert!(conflict["channels"][0]["running_task"].is_null());
    }

    #[test]
    fn overview_does_not_guess_a_lane_from_duplicate_names_or_idle_labels() {
        let tasks = [
            json!({"name":"daily", "taskId":"a", "channelId":"one", "enabled":false}),
            json!({"name":"daily", "taskId":"b", "channelId":"two", "enabled":true}),
        ];
        let overview = |queue: Value| {
            let mut out = json!({"queue":queue,"channels":[
                {"id":"one","state":"Disconnected"},
                {"id":"two","state":"Connected","online":true,"ready":true}]});
            enrich_overview(&mut out, &tasks, &Default::default());
            out
        };
        let running = json!({"isRunning":true,"currentTask":"daily"});
        let mut out = overview(running.clone());
        assert!(out["queue"].get("channelId").is_none());
        assert!(
            out["channels"]
                .as_array()
                .unwrap()
                .iter()
                .all(|c| c.get("running_task").is_none())
        );
        assert_eq!(
            out["channels"][1]["activity_summary"],
            "队列运行中（归属未确认）"
        );
        let mut explicit = running;
        explicit["channelId"] = json!("two");
        out = overview(explicit.clone());
        assert_eq!(out["channels"][1]["running_task"]["task_id"], "b");
        explicit["currentTaskId"] = json!("a");
        out = overview(explicit);
        assert_eq!(out["queue"]["channelId"], "two");
        assert!(out["channels"][1]["running_task"]["task_id"].is_null());
        out = overview(json!({"isRunning":true,"currentTaskId":"b","currentTask":"daily"}));
        assert_eq!(out["queue"]["channelId"], "two");
        out = overview(json!({"isRunning":false,"currentTaskId":"b","currentTask":"daily"}));
        assert!(out["queue"].get("channelId").is_none());
    }

    #[test]
    fn overview_only_keeps_unambiguous_app_pids() {
        let (rows, _) = summarize_windows(&json!({"windows": [
            {"process_exe":"a.exe","pid":"42"},
            {"process_exe":"b.exe","process_id":43},
            {"process_exe":"c.exe","pid":2,"process_id":3},
            {"process_exe":"d.exe","pid":0},
            {"process_exe":"e.exe","pid":4294967296_u64},
            {"process_exe":"explorer.exe","pid":44},
            {"process_exe":"hidden.exe","visible":false,"pid":45}
        ]}));
        assert_eq!(rows.len(), 6);
        assert_eq!(rows[0]["pid"], 42);
        assert_eq!(rows[1]["pid"], 43);
        assert!(rows[2..].iter().all(|w| w.get("pid").is_none()));
    }

    #[test]
    fn enrich_overview_maps_running_task_enabled_tasks_and_windows() {
        let mut out = json!({
            "queue": {
                "isRunning": true,
                "statusText": "运行中",
                "currentTask": "崩铁货币战争 cwagent",
                "progress": "1 / 2",
                "elapsed": "02:47:17"
            },
            "channels": [
                {"id": "ch1", "name": "Gamer", "state": "Connected", "ready": true, "online": true},
                {"id": "ch2", "name": "Gamer2", "state": "Connected", "ready": true, "online": true},
                {"id": "ch3", "name": "gamer3", "state": "Disconnected", "ready": false, "online": false}
            ]
        });
        let tasks = vec![
            json!({"taskId": "t1", "channelId": "ch1", "order": 1, "name": "终末地日常", "enabled": true, "type": "executable"}),
            json!({"taskId": "t2", "channelId": "ch2", "order": 2, "name": "崩铁每日", "enabled": true, "type": "executable"}),
            json!({"taskId": "t3", "channelId": "ch2", "order": 1, "name": "绝区零日常", "enabled": true, "type": "executable"}),
            json!({"taskId": "t4", "channelId": "ch2", "order": 10, "name": "崩铁货币战争 cwagent", "enabled": false, "type": "wrapper"}),
        ];
        let mut windows = std::collections::HashMap::new();
        windows.insert(
            "ch1".into(),
            json!({"windows": [{"process_exe": "explorer.exe", "class_name": "Progman", "visible": true, "foreground": true, "client_bounds": [0,0,1920,1080]}]}),
        );
        windows.insert(
            "ch2".into(),
            json!({"windows": [
                {"process_exe": "explorer.exe", "class_name": "Shell_TrayWnd", "visible": true, "foreground": false, "client_bounds": [0,1032,1920,1080]},
                {"process_exe": "StarRail.exe", "class_name": "UnityWndClass", "visible": true, "foreground": true, "client_bounds": [0,0,1920,1080]},
                {"process_exe": "cmd.exe", "class_name": "ConsoleWindowClass", "visible": true, "foreground": false, "client_bounds": [60,83,1020,563]}
            ]}),
        );

        enrich_overview(&mut out, &tasks, &windows);

        assert_eq!(out["queue"]["channelId"], "ch2");
        assert_eq!(out["channels"][0]["activity_summary"], "当前空闲（桌面）");
        assert_eq!(
            out["channels"][0]["enabled_tasks"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            out["channels"][1]["running_task"]["name"],
            "崩铁货币战争 cwagent"
        );
        assert_eq!(out["channels"][1]["running_task"]["type"], "wrapper");
        assert_eq!(
            out["channels"][1]["active_apps"],
            json!(["StarRail.exe", "cmd.exe"])
        );
        assert_eq!(out["channels"][1]["enabled_tasks"][0]["name"], "绝区零日常");
        assert_eq!(out["channels"][1]["enabled_tasks"][1]["name"], "崩铁每日");
        assert_eq!(out["channels"][2]["activity_summary"], "未连接");
    }

    #[test]
    fn protocol_detects_new_yomori_capabilities() {
        let defs = vec![
            json!({
                "name": "yomori_window",
                "inputSchema": {"properties": {"action": {"enum": ["list", "activate", "restore", "close"]}}}
            }),
            json!({
                "name": "yomori_tasks",
                "inputSchema": {"properties": {"action": {"enum": ["list", "start", "stop"]}, "stop_script_only": {"type": "boolean"}}}
            }),
            json!({
                "name": "yomori_screenshot",
                "inputSchema": {"properties": {"exclude_cursor": {"type": "boolean"}}}
            }),
            json!({
                "name": "yomori_frames",
                "inputSchema": {"properties": {"action": {"enum": ["open", "acquire", "release", "close"]}, "exclude_cursor": {"type": "boolean"}}}
            }),
            json!({
                "name": "yomori_input",
                "inputSchema": {"properties": {"action": {"enum": ["click", "key", "chord", "move_relative"]}, "keys": {"type": "array"}}}
            }),
        ];
        let proto = Protocol::from_definitions(&defs);
        let mut batch = json!({"name":"yomori_input","inputSchema":{"properties":{
            "channel_id":{},"target":{},"request_id":{},"commands":{"type":"array","items":{"oneOf":[
                {"properties":{"type":{"const":"press"},"keys":{}}},
                {"properties":{"type":{"const":"move_relative"},"dx":{},"dy":{}}}
            ]}}
        }}});
        let current = Protocol::from_definitions(std::slice::from_ref(&batch));
        assert!(
            current.input_v2
                && current.input_commands
                && current.input_keys_v2
                && current.move_relative_v2
        );
        batch["inputSchema"]["properties"]
            .as_object_mut()
            .unwrap()
            .remove("target");
        assert!(!Protocol::from_definitions(&[batch]).input_v2);
        assert!(!proto.input_commands);
        assert!(proto.window_close_v2);
        assert!(proto.tasks_stop_script_only);
        assert!(proto.screenshot_exclude_cursor);
        assert!(proto.frames_exclude_cursor);
        assert!(proto.input_keys_v2);
        assert!(proto.move_relative_v2);

        let older = Protocol::from_definitions(&[json!({
            "name": "yomori_window",
            "inputSchema": {"properties": {"action": {"enum": ["list", "activate", "restore"]}}}
        })]);
        assert!(!older.window_close_v2);
        assert!(!older.tasks_stop_script_only);
        assert!(!older.screenshot_exclude_cursor);
        assert!(!older.frames_exclude_cursor);
        assert!(!older.input_keys_v2);
    }
}
