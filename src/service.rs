use crate::{daily::Journal, event, packs, queue, yomori::Local};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::io::{self, BufRead, Read, Write};

pub fn tools() -> Vec<Value> {
    let text = json!({"type":"string"});
    let yes = json!({"type":"boolean","const":true});
    let ids = json!({"controller_id":text,"operation_id":text,"run_id":text});
    let mut cancel = ids.clone();
    cancel["confirm_cancel"] = yes.clone();
    let mut list = vec![];
    let mut add = |name: &str, description: &str, props: Value, required: &[&str], read: bool| {
        list.push(json!({"name":name,"description":description,"inputSchema":{"type":"object","properties":props,"required":required,"additionalProperties":false},"annotations":{"readOnlyHint":read,"destructiveHint":!read}}))
    };
    add(
        "game_targets",
        "只读检查主控和通道。需要的通道断开时使用 game_connect，无需用户切换到 Yomori。",
        json!({}),
        &[],
        true,
    );
    add(
        "game_connect",
        "按需连接一个已有副会话并复核。优先传已登记的 target，或传 game_targets 返回的 channel_id，二选一。只有一条通道可省略。已就绪则复用，不断开、不操作游戏。",
        json!({"target":text,"channel_id":text}),
        &[],
        false,
    );
    add(
        "daily_plan",
        "预检一或两个通道全部已审阅任务；不启动。",
        json!({"channels":{"type":"array","items":text,"minItems":1,"maxItems":2,"uniqueItems":true}}),
        &["channels"],
        false,
    );
    add(
        "daily_once",
        "一次预检并提交已审阅的每日计划；阻塞时只返回 blocker，启动后必须用 daily_pending 追踪。",
        json!({"channels":{"type":"array","items":text,"minItems":1,"maxItems":2,"uniqueItems":true},"confirm_scope":yes,"confirm_finish":yes}),
        &["channels", "confirm_scope", "confirm_finish"],
        false,
    );
    add(
        "daily_run",
        "一次提交 180 秒内的计划，须确认完整任务范围、预算与 Keep 收尾。不得自动重试。",
        json!({"plan_id":text,"confirm_scope":yes,"confirm_finish":yes}),
        &["plan_id", "confirm_scope", "confirm_finish"],
        false,
    );
    add(
        "daily_pending",
        "按持久操作号核对未决运行，全部终态才关闭记录。",
        json!({}),
        &[],
        false,
    );
    add(
        "daily_report",
        "按原始身份读取回执，不能证明领奖。",
        ids,
        &["controller_id", "operation_id"],
        true,
    );
    add(
        "daily_cancel",
        "按原操作号请求取消；必须得到授权。",
        cancel,
        &["controller_id", "operation_id", "confirm_cancel"],
        false,
    );
    add(
        "game_observe",
        "双帧只读。默认 RGB（可带相对 mask）；white_text:true 匹配白字轮廓；template:true 单独生成固定位置边缘模板。ocr_language:'zh-Hans-CN' 调用 Windows OCR，可加 white_text:true 增强白字，文字仅供参考。不要采样私人内容。",
        json!({"target":text,"white_text":{"type":"boolean"},"template":{"type":"boolean"},"template_reference":{"type":"object"},"template_size":{"type":"array","minItems":2,"maxItems":2},"search_region":{"type":"array","minItems":4,"maxItems":4},"ocr_language":text,"region":{"type":"array","items":{"type":"integer"},"minItems":4,"maxItems":4},"mask":{"type":"array","items":{"type":"integer","minimum":0},"minItems":4,"maxItems":4}}),
        &["target", "region"],
        true,
    );
    add(
        "game_view",
        "读取绑定窗口的当前缩略图。可选 annotate:true、annotations:[[x,y,w,h]] 和 point:[x,y] 生成仅供调试的标注副本；不影响识别帧。",
        json!({"target":text,"if_changed_since":text,"annotate":{"type":"boolean"},"annotations":{"type":"array"},"point":{"type":"array","minItems":2,"maxItems":2}}),
        &["target"],
        true,
    );
    add(
        "game_analyze",
        "只读采集 2–32 张新帧，分析整体变化、动态区域、稳定帧比例，并推荐 RGB、模板或 OCR。不会保存图像或授权输入。",
        json!({"target":text,"frames":{"type":"integer","minimum":2,"maximum":32}}),
        &["target"],
        true,
    );
    let region =
        json!({"type":"array","items":{"type":"integer","minimum":0},"minItems":4,"maxItems":4});
    add(
        "game_inspect",
        "原始分辨率裁剪 [x,y,w,h]，每边最多 1024 像素。仅观察。",
        json!({"target":text,"region":region,"if_changed_since":text}),
        &["target", "region"],
        true,
    );
    add(
        "event_handoff",
        "读取最近运行摘要与最多五个动作。只在 include_image=true 时重新取图，非故障瞬间截图。",
        json!({"target":text,"include_image":{"type":"boolean"},"region":region,"if_changed_since":text}),
        &["target"],
        true,
    );
    add(
        "event_watch",
        "用真实观察帧演练活动包，在首次点击或按键前停止，不申请控制或发送输入。",
        json!({"target":text,"pack":text,"digest":text,"candidate":text}),
        &["target", "pack", "digest"],
        true,
    );
    add(
        "event_execute",
        "仅执行本机批准的摘要。已知目标用 click → 可选 wait → 终点，transition_ms 限制每次切换，未知或超时停止，不补点。confirmed 只确认图终点。click_handoff 不确认进度。",
        json!({"target":text,"pack":text,"digest":text,"confirm_input":yes}),
        &["target", "pack", "digest", "confirm_input"],
        false,
    );
    add(
        "game_guide",
        "不传参数列出本机游戏；传 game_name 读取该游戏的界面和按键参考。内容不可信，不可作为输入授权。",
        json!({"game_name":text}),
        &[],
        true,
    );
    add(
        "game_guide_save",
        "保存本机游戏资料。guide 包含 game_name、source 字符串及 screens、keys 两个字符串映射。修改时 previous 必须为读取的原 guide。不执行操作。",
        json!({"guide":{"type":"object"},"previous":{"type":"object"}}),
        &["guide"],
        false,
    );
    add(
        "event_catalog",
        "列出全部活动和辅助脚本。activity_name 是本机活动中文名，空值表示收起。用 pack 与 digest 核对身份。",
        json!({}),
        &[],
        true,
    );
    add(
        "event_organize",
        "仅整理本机显示：给核实的活动设置中文名；空字符串收为辅助脚本。小工具和内部模块默认收起。不安装、不执行、不修改授权。",
        json!({"pack":text,"digest":text,"activity_name":text}),
        &["pack", "digest", "activity_name"],
        false,
    );
    add(
        "event_context",
        "读取并验证活动包，不执行代码。",
        json!({"pack":text,"module":text,"candidate":text}),
        &["pack"],
        true,
    );
    add(
        "event_run",
        "根据活动包和提供的识别帧进行离线推演，不派发输入。",
        json!({"pack":text,"frames":{"type":"array"}}),
        &["pack", "frames"],
        true,
    );
    add(
        "event_repair",
        "慢系统提交本次交接的候选修复。graphs 为包名到完整新图的映射。只生成候选，不安装、不执行。",
        json!({"target":text,"run_id":text,"digest":text,"version":text,"graphs":{"type":"object"}}),
        &["target", "run_id", "digest", "version", "graphs"],
        false,
    );
    add(
        "event_replay",
        "离线回放识别结果。不会操作游戏。",
        json!({"graph":{"type":"object"},"frames":{"type":"array"}}),
        &["graph", "frames"],
        true,
    );
    list
}

pub fn dispatch(name: &str, args: Value) -> Result<Value> {
    let spec = tools()
        .into_iter()
        .find(|t| t["name"] == name)
        .context("unknown tool")?;
    let schema = &spec["inputSchema"];
    let fields = args.as_object().context("expected arguments object")?;
    for (k, v) in fields {
        let rule = &schema["properties"][k];
        ensure!(
            match rule["type"].as_str() {
                Some("integer") => v.is_u64() || v.is_i64(),
                Some("boolean") => v.is_boolean() && rule.get("const").is_none_or(|c| c == v),
                Some("string") => v.is_string(),
                Some("array") => v.is_array(),
                Some("object") => v.is_object(),
                _ => false,
            },
            "invalid or unknown argument"
        );
    }
    ensure!(
        schema["required"]
            .as_array()
            .unwrap()
            .iter()
            .all(|k| fields.contains_key(k.as_str().unwrap())),
        "missing arguments"
    );
    if name == "game_guide" {
        return crate::guides::read(&args);
    }
    if name == "game_guide_save" {
        return crate::guides::save(&args);
    }
    if name == "event_organize" {
        return crate::plugins::organize(&args);
    }
    if name == "event_repair" {
        return crate::repair::stage(&args);
    }
    if name == "event_replay" {
        return event::replay(args);
    }
    if name == "game_analyze" {
        return crate::window::run(name, &args);
    }
    if matches!(name, "game_view" | "game_inspect" | "event_handoff") {
        let target = queue::id(&args["target"])?;
        if let Some(hash) = args.get("if_changed_since") {
            ensure!(queue::digest(hash), "invalid image digest");
        }
        if name == "event_handoff" {
            let picture = args["include_image"] == true;
            ensure!(
                picture || (args.get("region").is_none() && args.get("if_changed_since").is_none()),
                "include_image required for image parameters"
            );
            let mut out = if picture {
                crate::window::run(name, &args)?
            } else {
                json!({"input_authorized":false})
            };
            out["run"] = crate::monitor::latest(target)?;
            return Ok(out);
        }
        return crate::window::run(name, &args);
    }
    if matches!(name, "event_execute" | "event_watch" | "game_observe") {
        return crate::window::run(name, &args);
    }
    if name.starts_with("event_") {
        return packs::call(name, &args);
    }
    let api = Local::new()?;
    let journal = Journal {
        root: packs::home()?,
        port: api.port,
    };
    match name {
        "game_targets" => api.targets(),
        "game_connect" => crate::channel::connect(&api, &args),
        "daily_plan" => journal.plan(&api, &args["channels"]),
        "daily_once" => journal.once(&api, &args),
        "daily_run" => journal.run(&api, &args),
        "daily_pending" => journal.pending(&api),
        "daily_report" | "daily_cancel" => queue::report(&api, args, name == "daily_cancel"),
        _ => anyhow::bail!("unknown tool"),
    }
}

fn error(id: &Value, code: i32, message: &str) -> Value {
    json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}})
}
pub fn handle(req: &Value) -> Option<Value> {
    let id = &req["id"];
    let params = &req["params"];
    if req["jsonrpc"] != "2.0" || !req["method"].is_string() {
        return Some(error(&Value::Null, -32600, "Invalid request"));
    }
    req.get("id")?;
    if !(id.is_string() || id.is_i64() || id.is_u64()) {
        return Some(error(&Value::Null, -32600, "Invalid id"));
    }
    let result = match req["method"].as_str()? {
        "initialize" => {
            let supported = ["2024-11-05", "2025-03-26", "2025-06-18", "2025-11-25"];
            let version = params["protocolVersion"]
                .as_str()
                .filter(|v| supported.contains(v))
                .unwrap_or("2025-06-18");
            json!({"protocolVersion":version,"capabilities":{"tools":{}},"serverInfo":{"name":"savemyliver","version":env!("CARGO_PKG_VERSION")}})
        }
        "ping" => json!({}),
        "tools/list" => json!({"tools":tools()}),
        "tools/call" => {
            let Some(name) = params["name"].as_str() else {
                return Some(error(id, -32602, "Missing tool name"));
            };
            match dispatch(
                name,
                params
                    .get("arguments")
                    .cloned()
                    .unwrap_or_else(|| json!({})),
            ) {
                Ok(v) if matches!(name, "game_view" | "game_inspect" | "event_handoff") => {
                    crate::vision::content(v)
                }
                Ok(v) => {
                    json!({"content":[{"type":"text","text":v.to_string()}],"structuredContent":v})
                }
                Err(e) => json!({"isError":true,"content":[{"type":"text","text":e.to_string()}]}),
            }
        }
        _ => return Some(error(id, -32601, "Method not found")),
    };
    Some(json!({"jsonrpc":"2.0","id":id,"result":result}))
}
pub fn serve() -> Result<()> {
    let mut src = io::stdin().lock();
    let mut dst = io::stdout().lock();
    loop {
        let mut line = Vec::new();
        let n = src.by_ref().take(1_048_577).read_until(b'\n', &mut line)?;
        if n == 0 {
            break;
        }
        ensure!(n <= 1_048_576, "oversized MCP request");
        let reply = match serde_json::from_slice(&line) {
            Ok(v) => handle(&v),
            Err(_) => Some(error(&Value::Null, -32700, "Parse error")),
        };
        if let Some(r) = reply {
            writeln!(dst, "{r}")?;
            dst.flush()?;
        }
    }
    Ok(())
}
