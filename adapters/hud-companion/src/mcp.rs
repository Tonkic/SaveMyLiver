use crate::state::{execute_prepared_launch, SharedState, UiNotifier};
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

const MAX_HEADER_BYTES: usize = 16 * 1024;
const MAX_LINE_BYTES: usize = 4 * 1024;
const MAX_BODY_BYTES: usize = 256 * 1024;
const MAX_BATCH_LEN: usize = 32;
const MAX_RESPONSE_BYTES: usize = 512 * 1024;
const MAX_DRAIN_BYTES: usize = 16 * 1024;
const MAX_DRAIN_DURATION: Duration = Duration::from_millis(100);
const MAX_CONCURRENT_CONNECTIONS: usize = 32;
const PROTOCOL_VERSIONS: [&str; 3] = ["2025-11-25", "2025-06-18", "2025-03-26"];

struct ActiveConnGuard(Arc<AtomicUsize>);

impl Drop for ActiveConnGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

pub struct McpServerHandle {
    pub listen_addr: String,
    stop: Arc<AtomicBool>,
}

impl McpServerHandle {
    pub fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
        let _ = TcpStream::connect(&self.listen_addr);
    }
}

pub fn start_mcp_server(
    port: u16,
    state: SharedState,
    notify_ui: UiNotifier,
) -> Result<McpServerHandle, String> {
    let bind_addr = format!("127.0.0.1:{port}");
    let listener = TcpListener::bind(&bind_addr)
        .map_err(|err| format!("failed to bind loopback MCP server on {bind_addr}: {err}"))?;
    let actual_addr = listener
        .local_addr()
        .map(|a| a.to_string())
        .unwrap_or(bind_addr);

    if let Ok(mut guard) = state.lock() {
        guard.listen_url = format!("http://{actual_addr}/mcp/");
    }

    let stop = Arc::new(AtomicBool::new(false));
    let stop_flag = Arc::clone(&stop);
    let active_conns = Arc::new(AtomicUsize::new(0));

    thread::spawn(move || {
        for incoming in listener.incoming() {
            if stop_flag.load(Ordering::SeqCst) {
                break;
            }
            let Ok(mut stream) = incoming else {
                continue;
            };
            let prev = active_conns.fetch_add(1, Ordering::SeqCst);
            if prev >= MAX_CONCURRENT_CONNECTIONS {
                active_conns.fetch_sub(1, Ordering::SeqCst);
                let _ = stream.set_write_timeout(Some(Duration::from_millis(50)));
                let _ = write_json_response(
                    &mut stream,
                    "503 Service Unavailable",
                    &json!({ "error": "too many concurrent local MCP connections" }),
                    &[],
                );
                let _ = stream.shutdown(Shutdown::Write);
                continue;
            }
            let guard = ActiveConnGuard(Arc::clone(&active_conns));
            let state_clone = Arc::clone(&state);
            let notify_clone = Arc::clone(&notify_ui);
            thread::spawn(move || {
                let _guard = guard;
                handle_connection(stream, state_clone, notify_clone);
            });
        }
    });

    Ok(McpServerHandle {
        listen_addr: actual_addr,
        stop,
    })
}

fn handle_connection(stream: TcpStream, state: SharedState, notify_ui: UiNotifier) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));

    let Ok(mut writer) = stream.try_clone() else {
        return;
    };
    let mut reader = BufReader::new(stream);

    let req = match read_http_request(&mut reader) {
        Ok(Some(req)) => req,
        Ok(None) => return,
        Err((status, msg)) => {
            let _ = write_json_response(&mut writer, status, &json!({ "error": msg }), &[]);
            graceful_close(reader.get_mut());
            return;
        }
    };

    let path = req.path.split('?').next().unwrap_or(&req.path);

    if path == "/health" && req.method == "GET" {
        let snap = match state.lock() {
            Ok(guard) => guard.snapshot(),
            Err(_) => {
                let _ = write_json_response(
                    &mut writer,
                    "500 Internal Server Error",
                    &json!({ "error": "state lock poisoned" }),
                    &[],
                );
                graceful_close(reader.get_mut());
                return;
            }
        };
        let _ = write_json_response(
            &mut writer,
            "200 OK",
            &json!({
                "status": "ok",
                "service": "savemyliver-hud",
                "version": env!("CARGO_PKG_VERSION"),
                "listen_url": snap.listen_url,
                "active_cards": snap.cards.len(),
                "visible": snap.visible,
                "dialog_open": snap.dialog_open,
                "pet": snap.pet,
                "capture_excluded": snap.capture_excluded,
            }),
            &[],
        );
        graceful_close(reader.get_mut());
        return;
    }

    if path != "/mcp" && path != "/mcp/" {
        let _ = write_json_response(
            &mut writer,
            "404 Not Found",
            &json!({ "error": format!("unknown path: {path}; use /mcp/ or /health") }),
            &[],
        );
        graceful_close(reader.get_mut());
        return;
    }

    match req.method.as_str() {
        "OPTIONS" | "DELETE" => {
            let _ = write_empty_response(
                &mut writer,
                "204 No Content",
                &[("Allow", "POST, OPTIONS, DELETE")],
            );
        }
        "GET" => {
            let _ = write_json_response(
                &mut writer,
                "405 Method Not Allowed",
                &json!({ "error": "GET SSE stream is not enabled; send JSON-RPC over POST /mcp/" }),
                &[("Allow", "POST, OPTIONS, DELETE")],
            );
        }
        "POST" => {
            handle_mcp_post(&req.body, &mut writer, &state, &notify_ui);
        }
        _ => {
            let _ = write_json_response(
                &mut writer,
                "405 Method Not Allowed",
                &json!({ "error": "unsupported HTTP method" }),
                &[("Allow", "POST, OPTIONS, DELETE")],
            );
        }
    }

    graceful_close(reader.get_mut());
}

/// Half-close write side and briefly drain unread request bytes (RFC 7230 §6.6) on a
/// worker thread with a strict total deadline so Windows Winsock sends a clean TCP FIN
/// instead of RST on early-rejected POST errors (for unread bodies within `MAX_DRAIN_BYTES`).
fn graceful_close(stream: &mut TcpStream) {
    let _ = stream.shutdown(Shutdown::Write);
    let deadline = Instant::now() + MAX_DRAIN_DURATION;
    let mut scratch = [0u8; 1024];
    let mut drained = 0usize;
    while drained < MAX_DRAIN_BYTES {
        let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
            break;
        };
        if remaining.is_zero() {
            break;
        }
        let _ = stream.set_read_timeout(Some(remaining));
        match stream.read(&mut scratch) {
            Ok(0) | Err(_) => break,
            Ok(n) => drained += n,
        }
    }
}

fn handle_mcp_post(
    body: &[u8],
    writer: &mut TcpStream,
    state: &SharedState,
    notify_ui: &UiNotifier,
) {
    let payload: Value = match serde_json::from_slice(body) {
        Ok(val) => val,
        Err(err) => {
            let resp = jsonrpc_error(Value::Null, -32700, format!("Parse error: {err}"));
            let _ = write_json_response(writer, "400 Bad Request", &resp, &[]);
            return;
        }
    };

    if let Some(batch) = payload.as_array() {
        if batch.is_empty() {
            let resp = jsonrpc_error(Value::Null, -32600, "Empty batch".to_string());
            let _ = write_json_response(writer, "400 Bad Request", &resp, &[]);
            return;
        }
        if batch.len() > MAX_BATCH_LEN {
            let resp = jsonrpc_error(
                Value::Null,
                -32600,
                format!("Batch exceeds maximum allowed size of {MAX_BATCH_LEN} requests"),
            );
            let _ = write_json_response(writer, "400 Bad Request", &resp, &[]);
            return;
        }
        let mut responses = Vec::with_capacity(batch.len());
        let mut approx_bytes: usize = 2;
        for item in batch {
            if let Some(resp) = dispatch_jsonrpc(item, state, notify_ui) {
                let item_len = serde_json::to_vec(&resp).map(|b| b.len()).unwrap_or(0);
                approx_bytes = approx_bytes.saturating_add(item_len + 1);
                if approx_bytes > MAX_RESPONSE_BYTES {
                    let err = jsonrpc_error(
                        Value::Null,
                        -32603,
                        format!("Batch response exceeds maximum size of {MAX_RESPONSE_BYTES} bytes"),
                    );
                    let _ = write_json_response(writer, "413 Payload Too Large", &err, &[]);
                    return;
                }
                responses.push(resp);
            }
        }
        if responses.is_empty() {
            let _ = write_empty_response(writer, "202 Accepted", &[]);
        } else {
            let _ = write_json_response(writer, "200 OK", &Value::Array(responses), &[]);
        }
        return;
    }

    match dispatch_jsonrpc(&payload, state, notify_ui) {
        Some(resp) => {
            let _ = write_json_response(writer, "200 OK", &resp, &[]);
        }
        None => {
            let _ = write_empty_response(writer, "202 Accepted", &[]);
        }
    }
}

fn dispatch_jsonrpc(
    req: &Value,
    state: &SharedState,
    notify_ui: &UiNotifier,
) -> Option<Value> {
    let Some(obj) = req.as_object() else {
        return Some(jsonrpc_error(
            Value::Null,
            -32600,
            "Invalid JSON-RPC request object".to_string(),
        ));
    };

    if obj.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
        let resp_id = match obj.get("id") {
            Some(v) if v.is_string() || v.is_number() || v.is_null() => v.clone(),
            _ => Value::Null,
        };
        return Some(jsonrpc_error(
            resp_id,
            -32600,
            "Invalid Request: 'jsonrpc' must be \"2.0\"".to_string(),
        ));
    }

    let id = match obj.get("id") {
        None => None,
        Some(v) if v.is_string() || v.is_number() || v.is_null() => Some(v.clone()),
        Some(_) => {
            return Some(jsonrpc_error(
                Value::Null,
                -32600,
                "Invalid Request: 'id' must be a string, number, or null".to_string(),
            ));
        }
    };

    let Some(method) = obj.get("method").and_then(Value::as_str) else {
        return Some(jsonrpc_error(
            id.unwrap_or(Value::Null),
            -32600,
            "Invalid Request: missing string 'method'".to_string(),
        ));
    };

    // Notifications carry no id and expect HTTP 202 with no JSON-RPC response body.
    let Some(req_id) = id else {
        return None;
    };

    let params = obj.get("params").cloned().unwrap_or_else(|| json!({}));

    let resp = match method {
        "initialize" => {
            let requested = params
                .get("protocolVersion")
                .and_then(Value::as_str)
                .unwrap_or(PROTOCOL_VERSIONS[0]);
            let negotiated = if PROTOCOL_VERSIONS.contains(&requested) {
                requested
            } else {
                PROTOCOL_VERSIONS[0]
            };
            jsonrpc_result(
                req_id,
                json!({
                    "protocolVersion": negotiated,
                    "capabilities": {
                        "tools": { "listChanged": false }
                    },
                    "serverInfo": {
                        "name": "savemyliver-hud",
                        "version": env!("CARGO_PKG_VERSION")
                    },
                    "instructions": "Transparent click-through desktop HUD & local allowlisted app launcher. Call hud_update to display live agent reasoning/next actions without blocking user clicks or polluting screenshots."
                }),
            )
        }
        "ping" => jsonrpc_result(req_id, json!({})),
        "tools/list" => jsonrpc_result(req_id, json!({ "tools": tool_definitions() })),
        "tools/call" => handle_tool_call(req_id, &params, state, notify_ui),
        "resources/list" => jsonrpc_result(req_id, json!({ "resources": [] })),
        "prompts/list" => jsonrpc_result(req_id, json!({ "prompts": [] })),
        other => jsonrpc_error(req_id, -32601, format!("Method not found: {other}")),
    };

    Some(resp)
}

fn opt_str_arg<'a>(args: &'a Map<String, Value>, key: &str) -> Result<Option<&'a str>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.as_str())),
        Some(_) => Err(format!("argument '{key}' must be a string")),
    }
}

fn opt_bool_arg(args: &Map<String, Value>, key: &str) -> Result<Option<bool>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(b)) => Ok(Some(*b)),
        Some(_) => Err(format!("argument '{key}' must be a boolean")),
    }
}

fn opt_i64_arg(args: &Map<String, Value>, key: &str) -> Result<Option<i64>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_i64()
            .map(Some)
            .ok_or_else(|| format!("argument '{key}' must be an integer")),
    }
}

fn handle_tool_call(
    req_id: Value,
    params: &Value,
    state: &SharedState,
    notify_ui: &UiNotifier,
) -> Value {
    let Some(name) = params.get("name").and_then(Value::as_str) else {
        return jsonrpc_error(req_id, -32602, "tools/call requires string 'name'".into());
    };
    let args = match params.get("arguments") {
        None | Some(Value::Null) => Map::new(),
        Some(Value::Object(map)) => map.clone(),
        Some(_) => {
            return jsonrpc_error(req_id, -32602, "tools/call 'arguments' must be an object".into())
        }
    };

    match name {
        "hud_update" => {
            let agent = match opt_str_arg(&args, "agent") {
                Ok(v) => v,
                Err(e) => return tool_err(req_id, e),
            };
            let title = match opt_str_arg(&args, "title") {
                Ok(v) => v,
                Err(e) => return tool_err(req_id, e),
            };
            let thought = match opt_str_arg(&args, "thought") {
                Ok(v) => v,
                Err(e) => return tool_err(req_id, e),
            };
            let next_action = match opt_str_arg(&args, "next_action") {
                Ok(v) => v,
                Err(e) => return tool_err(req_id, e),
            };
            let status = match opt_str_arg(&args, "status") {
                Ok(v) => v,
                Err(e) => return tool_err(req_id, e),
            };
            let progress = match args.get("progress") {
                None => None,
                Some(Value::Null) => Some(None),
                Some(v) => match v.as_i64() {
                    Some(n) => Some(Some(n)),
                    None => {
                        return tool_err(
                            req_id,
                            "argument 'progress' must be an integer (0..100) or null".to_string(),
                        )
                    }
                },
            };

            let result = match state.lock() {
                Ok(mut guard) => guard.upsert_card(agent, title, thought, next_action, status, progress),
                Err(_) => Err("state lock poisoned".to_string()),
            };

            match result {
                Ok(card) => {
                    notify_ui();
                    tool_ok(
                        req_id,
                        format!(
                            "Updated HUD card '{}' [{}]: {}",
                            card.agent,
                            card.status.as_str(),
                            card.title
                        ),
                        json!({ "ok": true, "card": card }),
                    )
                }
                Err(err) => tool_err(req_id, err),
            }
        }
        "hud_clear" => {
            let agent = match args.get("agent") {
                None => None,
                Some(Value::String(s)) => Some(s.as_str()),
                Some(_) => {
                    return tool_err(
                        req_id,
                        "argument 'agent' must be a string (omit or pass empty string to clear all)".to_string(),
                    )
                }
            };
            let result = match state.lock() {
                Ok(mut guard) => guard.clear_cards(agent),
                Err(_) => Err("state lock poisoned".to_string()),
            };
            match result {
                Ok(removed) => {
                    notify_ui();
                    tool_ok(
                        req_id,
                        format!("Cleared {removed} HUD card(s)."),
                        json!({ "ok": true, "removed": removed }),
                    )
                }
                Err(err) => tool_err(req_id, err),
            }
        }
        "hud_visibility" => {
            let visible = match opt_bool_arg(&args, "visible") {
                Ok(v) => v,
                Err(e) => return tool_err(req_id, e),
            };
            let click_through = match opt_bool_arg(&args, "click_through") {
                Ok(v) => v,
                Err(e) => return tool_err(req_id, e),
            };
            let collapsed = match opt_bool_arg(&args, "collapsed") {
                Ok(v) => v,
                Err(e) => return tool_err(req_id, e),
            };
            let corner = match opt_str_arg(&args, "corner") {
                Ok(v) => v,
                Err(e) => return tool_err(req_id, e),
            };
            let opacity = match opt_i64_arg(&args, "opacity") {
                Ok(v) => v,
                Err(e) => return tool_err(req_id, e),
            };
            let theme = match opt_str_arg(&args, "theme") {
                Ok(v) => v,
                Err(e) => return tool_err(req_id, e),
            };
            let pet = match opt_str_arg(&args, "pet") {
                Ok(v) => v,
                Err(e) => return tool_err(req_id, e),
            };
            let dialog_open = match opt_bool_arg(&args, "dialog_open") {
                Ok(v) => v,
                Err(e) => return tool_err(req_id, e),
            };
            let speech_enabled = match opt_bool_arg(&args, "speech_enabled") {
                Ok(v) => v,
                Err(e) => return tool_err(req_id, e),
            };

            let snapshot = match state.lock() {
                Ok(mut guard) => match guard.update_visibility(
                    visible,
                    click_through,
                    collapsed,
                    corner,
                    opacity,
                    theme,
                    pet,
                    dialog_open,
                    speech_enabled,
                ) {
                    Ok(()) => Ok(guard.snapshot()),
                    Err(err) => Err(err),
                },
                Err(_) => Err("state lock poisoned".to_string()),
            };

            match snapshot {
                Ok(snap) => {
                    notify_ui();
                    tool_ok(
                        req_id,
                        format!(
                            "HUD visibility={}, dialog_open={}, speech_enabled={}, click_through={}, collapsed={}, corner={}, opacity={}, theme={}, pet={}",
                            snap.visible,
                            snap.dialog_open,
                            snap.speech_enabled,
                            snap.click_through,
                            snap.collapsed,
                            snap.corner.as_str(),
                            snap.opacity,
                            snap.theme.as_str(),
                            snap.pet
                        ),
                        json!({
                            "ok": true,
                            "visible": snap.visible,
                            "dialog_open": snap.dialog_open,
                            "speech_enabled": snap.speech_enabled,
                            "click_through": snap.click_through,
                            "collapsed": snap.collapsed,
                            "corner": snap.corner,
                            "opacity": snap.opacity,
                            "theme": snap.theme,
                            "auto_theme": snap.auto_theme,
                            "active_accent_hex": snap.active_accent_hex,
                            "pet": snap.pet
                        }),
                    )
                }
                Err(err) => tool_err(req_id, err),
            }
        }
        "hud_status" => {
            let snapshot = match state.lock() {
                Ok(mut guard) => {
                    guard.reload_presets();
                    guard.refresh_service_metrics(1500);
                    guard.snapshot()
                }
                Err(_) => return tool_err(req_id, "state lock poisoned".to_string()),
            };
            let summary = serde_json::to_string_pretty(&snapshot).unwrap_or_else(|_| "{}".into());
            tool_ok(req_id, summary, json!(snapshot))
        }
        "companion_launch" => {
            let preset_name = match args.get("name") {
                Some(Value::String(s)) => s.as_str(),
                _ => {
                    return tool_err(
                        req_id,
                        "companion_launch requires string argument 'name'".to_string(),
                    )
                }
            };
            let force = match opt_bool_arg(&args, "force") {
                Ok(v) => v.unwrap_or(false),
                Err(e) => return tool_err(req_id, e),
            };

            // Prepare and canonicalize preset under lock, then probe & spawn outside the lock
            // so the HUD/tray UI thread never blocks on network probes or process creation.
            let prepared = match state.lock() {
                Ok(mut guard) => guard.prepare_launch(preset_name),
                Err(_) => Err("state lock poisoned".to_string()),
            };

            let outcome = prepared.and_then(|prep| execute_prepared_launch(prep, force));
            match outcome {
                Ok(res) => {
                    if let Ok(mut guard) = state.lock() {
                        guard.push_log(
                            "启动",
                            &res.message,
                            if res.launched {
                                crate::state::LogTone::Success
                            } else {
                                crate::state::LogTone::Primary
                            },
                        );
                    }
                    notify_ui();
                    tool_ok(req_id, res.message.clone(), json!(res))
                }
                Err(err) => tool_err(req_id, err),
            }
        }
        unknown => tool_err(req_id, format!("unknown tool '{unknown}'")),
    }
}

fn tool_definitions() -> Value {
    json!([
        {
            "name": "hud_update",
            "description": "Create or update a live status card on the transparent desktop HUD overlay (draggable without stealing focus by default; optional click-through keeps a tiny floating control pill clickable; best-effort display affinity exclusion from screenshots). Supports multiple concurrent agents via distinct 'agent' names.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "agent": {
                        "type": "string",
                        "description": "Agent slot identifier (default: 'default'), e.g. 'antigravity', 'codex', 'hsr-daily'."
                    },
                    "title": {
                        "type": "string",
                        "description": "Short task heading shown at the top of the card."
                    },
                    "thought": {
                        "type": "string",
                        "description": "Current reasoning, observation, or progress note."
                    },
                    "next_action": {
                        "type": "string",
                        "description": "Planned next step to show under the reasoning."
                    },
                    "status": {
                        "type": "string",
                        "enum": ["idle", "thinking", "running", "waiting", "done", "error"],
                        "description": "Card status badge and accent color."
                    },
                    "progress": {
                        "type": ["integer", "null"],
                        "minimum": 0,
                        "maximum": 100,
                        "description": "Optional completion percentage (0-100); pass null to clear an existing progress bar."
                    }
                },
                "additionalProperties": false
            }
        },
        {
            "name": "hud_clear",
            "description": "Remove one agent card or clear all cards from the transparent desktop HUD.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "agent": {
                        "type": "string",
                        "description": "Optional agent slot name to clear; omit or pass empty string to clear all cards."
                    }
                },
                "additionalProperties": false
            }
        },
        {
            "name": "hud_visibility",
            "description": "Adjust HUD overlay visibility, click-through mode, collapsed mode, corner, opacity, theme palette, or anime pet mascot.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "visible": {
                        "type": "boolean",
                        "description": "Show (true) or hide (false) the HUD overlay."
                    },
                    "click_through": {
                        "type": "boolean",
                        "description": "When false (default), the user can drag the HUD and click its controls without stealing focus; when true, card area passes clicks through while keeping a clickable top-right control pill."
                    },
                    "collapsed": {
                        "type": "boolean",
                        "description": "When true, collapse the HUD into a compact header bar."
                    },
                    "corner": {
                        "type": "string",
                        "enum": ["top_right", "bottom_right", "top_left", "bottom_left"],
                        "description": "Screen work-area corner where the HUD docks."
                    },
                    "opacity": {
                        "type": "integer",
                        "minimum": 76,
                        "maximum": 255,
                        "description": "Glass panel opacity alpha (76..255, default 185 ~72% translucent)."
                    },
                    "theme": {
                        "type": "string",
                        "enum": ["auto", "amber", "jade", "frost", "crimson"],
                        "description": "Visual theme preset ('auto' dynamically matches the active character's signature color)."
                    },
                    "pet": {
                        "type": "string",
                        "description": "Desktop anime mascot id ('custom:<folder>' under local/pets/ supporting Coopanion model.json, WindowPet sheets, or GIF/PNG; or 'none' for panel-only mode)."
                    },
                    "dialog_open": {
                        "type": "boolean",
                        "description": "Open (true) or collapse (false) the mascot's popup AegisHUD dialogue/control panel."
                    },
                    "speech_enabled": {
                        "type": "boolean",
                        "description": "Enable (true) or mute (false) the mascot's floating speech bubble."
                    }
                },
                "additionalProperties": false
            }
        },
        {
            "name": "hud_status",
            "description": "Inspect current HUD visibility, display affinity flag (capture_excluded), active agent cards, live carrier performance metrics (Yomori / RustDeskMCP / HUD CPU% & RAM MB), and locally allowlisted launch presets.",
            "inputSchema": {
                "type": "object",
                "properties": {},
                "additionalProperties": false
            }
        },
        {
            "name": "companion_launch",
            "description": "Launch a user-allowlisted local desktop program (such as Yomori or RustDeskMCP) from the Session 1 companion tray process so sandboxed agents can bring up visible desktop tools safely. Only preset names defined in local companion.json are allowed.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "name": {
                        "type": "string",
                        "description": "Preset name defined in local companion.json (e.g. 'yomori', 'rustdesk')."
                    },
                    "force": {
                        "type": "boolean",
                        "description": "If true, skip the loopback tcp_probe already-running check and spawn anyway (default false)."
                    }
                },
                "required": ["name"],
                "additionalProperties": false
            }
        }
    ])
}

fn jsonrpc_result(id: Value, result: Value) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": result
    })
}

fn jsonrpc_error(id: Value, code: i64, message: String) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {
            "code": code,
            "message": message
        }
    })
}

fn tool_ok(id: Value, text: String, structured: Value) -> Value {
    jsonrpc_result(
        id,
        json!({
            "content": [{ "type": "text", "text": text }],
            "structuredContent": structured,
            "isError": false
        }),
    )
}

fn tool_err(id: Value, message: String) -> Value {
    jsonrpc_result(
        id,
        json!({
            "content": [{ "type": "text", "text": message }],
            "isError": true
        }),
    )
}

struct HttpRequest {
    method: String,
    path: String,
    body: Vec<u8>,
}

fn read_line_bounded(
    reader: &mut BufReader<TcpStream>,
    max_bytes: usize,
    too_large_status: &'static str,
    too_large_msg: &str,
) -> Result<Option<String>, (&'static str, String)> {
    let mut buf = Vec::new();
    let limit = (max_bytes as u64).saturating_add(1);
    let n = reader
        .by_ref()
        .take(limit)
        .read_until(b'\n', &mut buf)
        .map_err(|e| ("400 Bad Request", format!("read failed: {e}")))?;
    if n == 0 {
        return Ok(None);
    }
    if buf.len() > max_bytes || (!buf.ends_with(b"\n") && buf.len() == max_bytes) {
        return Err((too_large_status, too_large_msg.to_string()));
    }
    String::from_utf8(buf)
        .map(Some)
        .map_err(|_| ("400 Bad Request", "invalid UTF-8 in HTTP header/chunk line".to_string()))
}

fn read_http_request(
    reader: &mut BufReader<TcpStream>,
) -> Result<Option<HttpRequest>, (&'static str, String)> {
    let Some(request_line) = read_line_bounded(
        reader,
        MAX_LINE_BYTES,
        "414 URI Too Long",
        "request line exceeds 4 KiB",
    )?
    else {
        return Ok(None);
    };

    let mut parts = request_line.trim_end_matches(['\r', '\n']).split_whitespace();
    let method = parts
        .next()
        .ok_or(("400 Bad Request", "missing HTTP method".to_string()))?
        .to_ascii_uppercase();
    let path = parts
        .next()
        .ok_or(("400 Bad Request", "missing HTTP path".to_string()))?
        .to_string();

    let mut headers = HashMap::new();
    let mut header_bytes = request_line.len();
    loop {
        let remaining = MAX_HEADER_BYTES.saturating_sub(header_bytes);
        if remaining == 0 {
            return Err(("431 Request Header Fields Too Large", "headers too large".into()));
        }
        let Some(line) = read_line_bounded(
            reader,
            remaining.min(MAX_LINE_BYTES),
            "431 Request Header Fields Too Large",
            "header line too large",
        )?
        else {
            break;
        };
        header_bytes += line.len();
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed.is_empty() {
            break;
        }
        if let Some((k, v)) = trimmed.split_once(':') {
            let key = k.trim().to_ascii_lowercase();
            let val = v.trim().to_string();
            if matches!(
                key.as_str(),
                "host" | "origin" | "content-length" | "transfer-encoding"
            ) && headers.contains_key(&key)
            {
                return Err((
                    "400 Bad Request",
                    format!("duplicate '{key}' header is not allowed"),
                ));
            }
            headers.insert(key, val);
        }
    }

    // Validate Host and Origin BEFORE sending 100 Continue or reading the request body.
    if !is_loopback_host(headers.get("host").map(String::as_str)) {
        return Err((
            "403 Forbidden",
            "Host header must be loopback (127.0.0.1, localhost, or [::1])".to_string(),
        ));
    }
    if let Some(origin) = headers.get("origin") {
        if !origin.trim().is_empty() {
            return Err((
                "403 Forbidden",
                "Origin header is not allowed on loopback MCP server".to_string(),
            ));
        }
    }

    if let Some(proto) = headers.get("mcp-protocol-version") {
        let trimmed = proto.trim();
        if !trimmed.is_empty() && !PROTOCOL_VERSIONS.contains(&trimmed) {
            return Err((
                "400 Bad Request",
                format!("unsupported MCP-Protocol-Version '{trimmed}'"),
            ));
        }
    }

    if headers.contains_key("transfer-encoding") && headers.contains_key("content-length") {
        return Err((
            "400 Bad Request",
            "conflicting Transfer-Encoding and Content-Length headers".to_string(),
        ));
    }

    if headers
        .get("expect")
        .map(|v| v.eq_ignore_ascii_case("100-continue"))
        .unwrap_or(false)
    {
        let _ = reader.get_mut().write_all(b"HTTP/1.1 100 Continue\r\n\r\n");
        let _ = reader.get_mut().flush();
    }

    let is_chunked = headers
        .get("transfer-encoding")
        .map(|v| v.to_ascii_lowercase().contains("chunked"))
        .unwrap_or(false);

    let body = if is_chunked {
        read_chunked_body(reader)?
    } else {
        let content_length: usize = match headers.get("content-length") {
            Some(raw) => raw
                .parse::<usize>()
                .map_err(|_| ("400 Bad Request", "invalid Content-Length".to_string()))?,
            None => 0,
        };

        if content_length > MAX_BODY_BYTES {
            return Err(("413 Payload Too Large", "request body exceeds 256 KiB".into()));
        }

        let mut buf = vec![0u8; content_length];
        if content_length > 0 {
            reader
                .read_exact(&mut buf)
                .map_err(|e| ("400 Bad Request", format!("body read failed: {e}")))?;
        }
        buf
    };

    Ok(Some(HttpRequest { method, path, body }))
}

fn read_chunked_body(
    reader: &mut BufReader<TcpStream>,
) -> Result<Vec<u8>, (&'static str, String)> {
    let mut out = Vec::new();
    loop {
        let Some(size_line) = read_line_bounded(
            reader,
            256,
            "400 Bad Request",
            "chunk size line too large",
        )?
        else {
            return Err(("400 Bad Request", "unexpected EOF in chunked body".into()));
        };
        let hex_part = size_line
            .trim()
            .split(';')
            .next()
            .unwrap_or("")
            .trim();
        let chunk_len = usize::from_str_radix(hex_part, 16)
            .map_err(|_| ("400 Bad Request", format!("invalid chunk size '{hex_part}'")))?;
        if chunk_len == 0 {
            // Drain optional trailer header lines until the final empty CRLF line
            for _ in 0..32 {
                let Some(trailer) = read_line_bounded(
                    reader,
                    MAX_LINE_BYTES,
                    "431 Request Header Fields Too Large",
                    "chunk trailer line too large",
                )?
                else {
                    break;
                };
                if trailer == "\r\n" || trailer == "\n" {
                    break;
                }
            }
            break;
        }
        if out.len().saturating_add(chunk_len) > MAX_BODY_BYTES {
            return Err(("413 Payload Too Large", "chunked body exceeds 256 KiB".into()));
        }
        let mut chunk = vec![0u8; chunk_len];
        reader
            .read_exact(&mut chunk)
            .map_err(|e| ("400 Bad Request", format!("chunk data read failed: {e}")))?;
        out.extend_from_slice(&chunk);
        let mut crlf = [0u8; 2];
        reader
            .read_exact(&mut crlf)
            .map_err(|e| ("400 Bad Request", format!("chunk delimiter read failed: {e}")))?;
        if crlf != *b"\r\n" {
            return Err(("400 Bad Request", "malformed chunk CRLF terminator".into()));
        }
    }
    Ok(out)
}

fn is_loopback_host(host: Option<&str>) -> bool {
    let Some(raw) = host else {
        return false;
    };
    let h = raw.trim().to_ascii_lowercase();
    if h == "localhost" || h == "127.0.0.1" || h == "[::1]" {
        return true;
    }
    if let Some(rest) = h.strip_prefix("localhost:") {
        return rest.parse::<u16>().is_ok();
    }
    if let Some(rest) = h.strip_prefix("127.0.0.1:") {
        return rest.parse::<u16>().is_ok();
    }
    if let Some(rest) = h.strip_prefix("[::1]:") {
        return rest.parse::<u16>().is_ok();
    }
    false
}

fn write_json_response(
    writer: &mut TcpStream,
    status: &str,
    payload: &Value,
    extra_headers: &[(&str, &str)],
) -> std::io::Result<()> {
    let mut final_status = status;
    let mut body = serde_json::to_vec(payload).unwrap_or_else(|_| b"{}".to_vec());
    if body.len() > MAX_RESPONSE_BYTES {
        final_status = "413 Payload Too Large";
        let fallback = jsonrpc_error(
            Value::Null,
            -32603,
            format!("Response exceeds maximum size of {MAX_RESPONSE_BYTES} bytes"),
        );
        body = serde_json::to_vec(&fallback).unwrap_or_else(|_| b"{}".to_vec());
    }
    let mut header = format!(
        "HTTP/1.1 {final_status}\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n",
        body.len()
    );
    for (k, v) in extra_headers {
        header.push_str(&format!("{k}: {v}\r\n"));
    }
    header.push_str("\r\n");
    writer.write_all(header.as_bytes())?;
    writer.write_all(&body)?;
    writer.flush()
}

fn write_empty_response(
    writer: &mut TcpStream,
    status: &str,
    extra_headers: &[(&str, &str)],
) -> std::io::Result<()> {
    let mut header = format!(
        "HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n"
    );
    for (k, v) in extra_headers {
        header.push_str(&format!("{k}: {v}\r\n"));
    }
    header.push_str("\r\n");
    writer.write_all(header.as_bytes())?;
    writer.flush()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::HudState;
    use std::sync::atomic::AtomicUsize;

    fn send_raw_http(addr: &str, request: &str) -> (u16, String) {
        let mut stream = TcpStream::connect(addr).expect("connect test mcp server");
        stream.write_all(request.as_bytes()).expect("write request");
        stream.flush().expect("flush");
        let mut buf = String::new();
        stream.read_to_string(&mut buf).expect("read response");
        let status = buf
            .lines()
            .next()
            .and_then(|line| line.split_whitespace().nth(1))
            .and_then(|code| code.parse::<u16>().ok())
            .unwrap_or(0);
        let body = buf
            .split_once("\r\n\r\n")
            .map(|(_, b)| b.to_string())
            .unwrap_or_default();
        (status, body)
    }

    fn post_mcp(addr: &str, body: &Value, extra_headers: &str) -> (u16, String) {
        let payload = serde_json::to_string(body).unwrap();
        let req = format!(
            "POST /mcp/ HTTP/1.1\r\nHost: {addr}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n{extra_headers}\r\n{payload}",
            payload.len()
        );
        send_raw_http(addr, &req)
    }

    #[test]
    fn mcp_lifecycle_tools_and_security_guards() {
        let state = Arc::new(std::sync::Mutex::new(HudState::new(
            "http://127.0.0.1:0/mcp/".into(),
            None,
            true,
            false,
        )));
        let notify_count = Arc::new(AtomicUsize::new(0));
        let notify_clone = Arc::clone(&notify_count);
        let notifier: UiNotifier = Arc::new(move || {
            notify_clone.fetch_add(1, Ordering::SeqCst);
        });

        let server = start_mcp_server(0, Arc::clone(&state), notifier).expect("start server");
        let addr = server.listen_addr.clone();

        // 1. Health endpoint
        let (code, body) = send_raw_http(
            &addr,
            &format!("GET /health HTTP/1.1\r\nHost: {addr}\r\n\r\n"),
        );
        assert_eq!(code, 200);
        let health: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(health["service"], "savemyliver-hud");

        // 2. Reject browser Origin header
        let (code, _) = post_mcp(
            &addr,
            &json!({"jsonrpc": "2.0", "id": 1, "method": "ping"}),
            "Origin: https://evil.example\r\n",
        );
        assert_eq!(code, 403);

        // 3. Reject non-loopback Host header
        let (code, _) = send_raw_http(
            &addr,
            "POST /mcp/ HTTP/1.1\r\nHost: evil.example:23150\r\nContent-Length: 2\r\n\r\n{}",
        );
        assert_eq!(code, 403);

        // 4. GET /mcp/ returns 405
        let (code, _) = send_raw_http(
            &addr,
            &format!("GET /mcp/ HTTP/1.1\r\nHost: {addr}\r\n\r\n"),
        );
        assert_eq!(code, 405);

        // 5. initialize
        let (code, body) = post_mcp(
            &addr,
            &json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "initialize",
                "params": {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "test", "version": "1"}}
            }),
            "",
        );
        assert_eq!(code, 200);
        let init: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(init["result"]["protocolVersion"], "2025-06-18");
        assert_eq!(init["result"]["serverInfo"]["name"], "savemyliver-hud");

        // 6. notification returns 202
        let (code, body) = post_mcp(
            &addr,
            &json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
            "",
        );
        assert_eq!(code, 202);
        assert!(body.is_empty());

        // 7. tools/list lists all 5 tools
        let (code, body) = post_mcp(
            &addr,
            &json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}),
            "",
        );
        assert_eq!(code, 200);
        let list: Value = serde_json::from_str(&body).unwrap();
        let names: Vec<&str> = list["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap())
            .collect();
        assert_eq!(
            names,
            vec![
                "hud_update",
                "hud_clear",
                "hud_visibility",
                "hud_status",
                "companion_launch"
            ]
        );

        // 8. hud_update triggers UI refresh and updates state
        let (code, body) = post_mcp(
            &addr,
            &json!({
                "jsonrpc": "2.0",
                "id": 3,
                "method": "tools/call",
                "params": {
                    "name": "hud_update",
                    "arguments": {
                        "agent": "antigravity",
                        "title": "验证透明 HUD",
                        "thought": "MCP 推送正常",
                        "next_action": "检查窗口显示",
                        "status": "running",
                        "progress": 60
                    }
                }
            }),
            "",
        );
        assert_eq!(code, 200);
        let upd: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(upd["result"]["isError"], false);
        assert_eq!(notify_count.load(Ordering::SeqCst), 1);

        // 9. hud_visibility updates corner, opacity, click_through, and collapsed
        let (code, body) = post_mcp(
            &addr,
            &json!({
                "jsonrpc": "2.0",
                "id": 4,
                "method": "tools/call",
                "params": {
                    "name": "hud_visibility",
                    "arguments": { "corner": "bottom_right", "opacity": 210, "click_through": true, "collapsed": true }
                }
            }),
            "",
        );
        assert_eq!(code, 200);
        let vis: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(vis["result"]["structuredContent"]["corner"], "bottom_right");
        assert_eq!(vis["result"]["structuredContent"]["opacity"], 210);
        assert_eq!(vis["result"]["structuredContent"]["collapsed"], true);

        // 10. hud_status reflects updates
        let (code, body) = post_mcp(
            &addr,
            &json!({
                "jsonrpc": "2.0",
                "id": 5,
                "method": "tools/call",
                "params": { "name": "hud_status", "arguments": {} }
            }),
            "",
        );
        assert_eq!(code, 200);
        let st: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(st["result"]["structuredContent"]["cards"].as_array().unwrap().len(), 1);

        // 11. companion_launch rejects unconfigured preset
        let (code, body) = post_mcp(
            &addr,
            &json!({
                "jsonrpc": "2.0",
                "id": 6,
                "method": "tools/call",
                "params": { "name": "companion_launch", "arguments": { "name": "powershell" } }
            }),
            "",
        );
        assert_eq!(code, 200);
        let launch: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(launch["result"]["isError"], true);

        // 12a. hud_clear rejects non-string or control-only agent instead of clearing all cards
        let (code, body) = post_mcp(
            &addr,
            &json!({
                "jsonrpc": "2.0",
                "id": 70,
                "method": "tools/call",
                "params": { "name": "hud_clear", "arguments": { "agent": 123 } }
            }),
            "",
        );
        assert_eq!(code, 200);
        let bad_clr: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(bad_clr["result"]["isError"], true);
        assert_eq!(state.lock().unwrap().cards.len(), 1);

        let (code, body) = post_mcp(
            &addr,
            &json!({
                "jsonrpc": "2.0",
                "id": 71,
                "method": "tools/call",
                "params": { "name": "hud_clear", "arguments": { "agent": "\u{0000}" } }
            }),
            "",
        );
        assert_eq!(code, 200);
        let nul_clr: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(nul_clr["result"]["isError"], true);
        assert_eq!(state.lock().unwrap().cards.len(), 1);

        // 12b. hud_clear clears card when given valid string agent
        let (code, body) = post_mcp(
            &addr,
            &json!({
                "jsonrpc": "2.0",
                "id": 7,
                "method": "tools/call",
                "params": { "name": "hud_clear", "arguments": { "agent": "antigravity" } }
            }),
            "",
        );
        assert_eq!(code, 200);
        let clr: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(clr["result"]["structuredContent"]["removed"], 1);

        // 12c. Duplicate Host header is rejected with 400
        let (code, _) = send_raw_http(
            &addr,
            &format!("GET /health HTTP/1.1\r\nHost: {addr}\r\nHost: {addr}\r\n\r\n"),
        );
        assert_eq!(code, 400);

        // 12d. Invalid JSON-RPC version or non-scalar id is rejected with -32600 and no side effects
        let (code, body) = post_mcp(
            &addr,
            &json!({
                "jsonrpc": "1.0",
                "id": 90,
                "method": "tools/call",
                "params": { "name": "hud_update", "arguments": { "agent": "ghost", "title": "bad" } }
            }),
            "",
        );
        assert_eq!(code, 200);
        let bad_ver: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(bad_ver["error"]["code"], -32600);
        assert!(state.lock().unwrap().cards.is_empty());

        let (code, body) = post_mcp(
            &addr,
            &json!({
                "jsonrpc": "2.0",
                "id": { "bad": true },
                "method": "ping"
            }),
            "",
        );
        assert_eq!(code, 200);
        let bad_id: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(bad_id["error"]["code"], -32600);

        // 12e. Oversized JSON-RPC batch (>32 items) is rejected with 400 / -32600 before executing
        let huge_batch: Vec<Value> = (0..=MAX_BATCH_LEN)
            .map(|i| json!({"jsonrpc": "2.0", "id": i, "method": "ping"}))
            .collect();
        let (code, body) = post_mcp(&addr, &Value::Array(huge_batch), "");
        assert_eq!(code, 400);
        let batch_err: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(batch_err["error"]["code"], -32600);

        // 13. Chunked transfer encoding works for ping
        let chunk_payload = r#"{"jsonrpc":"2.0","id":8,"method":"ping"}"#;
        let chunked_req = format!(
            "POST /mcp/ HTTP/1.1\r\nHost: {addr}\r\nTransfer-Encoding: chunked\r\nContent-Type: application/json\r\n\r\n{:x}\r\n{chunk_payload}\r\n0\r\n\r\n",
            chunk_payload.len()
        );
        let (code, body) = send_raw_http(&addr, &chunked_req);
        assert_eq!(code, 200);
        let pong: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(pong["id"], 8);

        // 13b. MCP-Protocol-Version: 2025-11-25 is accepted and echoed by initialize
        let (code, body) = post_mcp(
            &addr,
            &json!({
                "jsonrpc": "2.0",
                "id": 9,
                "method": "initialize",
                "params": { "protocolVersion": "2025-11-25" }
            }),
            "MCP-Protocol-Version: 2025-11-25\r\n",
        );
        assert_eq!(code, 200);
        let init25: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(init25["result"]["protocolVersion"], "2025-11-25");

        // 13c. Early-rejected 403 POST with unread body drains cleanly without TCP RST
        let (code, body) = post_mcp(
            &addr,
            &json!({
                "jsonrpc": "2.0",
                "id": 10,
                "method": "ping",
                "params": { "padding": "x".repeat(4096) }
            }),
            "Origin: https://evil.example\r\n",
        );
        assert_eq!(code, 403);
        let err403: Value = serde_json::from_str(&body).unwrap();
        assert!(err403["error"].as_str().unwrap_or("").contains("Origin"));

        server.stop();
    }
}
