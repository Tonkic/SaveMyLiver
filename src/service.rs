use crate::{admin, event, packs, queue, repair, yomori::Local};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::io::{self, BufRead, Read, Write};

pub fn tools() -> Vec<Value> {
    let text = json!({"type":"string"});
    let flag = json!({"type":"boolean"});
    let yes = json!({"type":"boolean","const":true});
    let region =
        json!({"type":"array","items":{"type":"integer","minimum":0},"minItems":4,"maxItems":4});
    let mut list = vec![];
    let mut add = |name: &str, description: &str, props: Value, required: &[&str], read: bool| {
        list.push(json!({"name":name,"description":description,"inputSchema":{"type":"object","properties":props,"required":required,"additionalProperties":false},"annotations":{"readOnlyHint":read,"destructiveHint":!read}}))
    };
    add(
        "access_mode",
        "读取或设置 SML 本机访问模式。开启 full 后放权给 Agent：可直调 Yomori、直接窗口键鼠输入、管理目标与插件、清理本机阻塞标记并跳过本地审批。",
        json!({"mode":{"type":"string","enum":["standard","full"]}}),
        &[],
        false,
    );
    add(
        "admin_state",
        "查看本机访问模式、端口及 STOP/pending 标记状态；full 模式下可传 clear（stop、input_pending、daily_pending、all）或 set_stop 清理或设置标记。",
        json!({"clear":{"type":"array","items":{"type":"string","enum":["stop","input_pending","daily_pending","all"]}},"set_stop":flag}),
        &[],
        false,
    );
    add(
        "yomori_launch",
        "检查本机 Yomori 主控是否在线；未启动时自动从标准安装路径启动 Yomori 并等待回环 MCP 就绪。",
        json!({"timeout_secs":{"type":"integer","minimum":1,"maximum":60}}),
        &[],
        false,
    );
    add(
        "yomori_tools",
        "只读列出本机 Yomori 主控暴露的全部 MCP 工具和 schema（每日任务队列、脚本管理、通道、窗口等均直接由 Yomori 承载）。",
        json!({}),
        &[],
        true,
    );
    add(
        "yomori_call",
        "仅 full 模式可用：极薄透传调用本机 Yomori 主控的任意 MCP 工具（如 yomori_tasks、yomori_scripts、yomori_config 等），每日任务配置与队列调度统一保存在 Yomori。",
        json!({"tool":text,"arguments":{"type":"object"},"timeout_secs":{"type":"integer","minimum":1,"maximum":120}}),
        &["tool"],
        false,
    );
    add(
        "script_tasks",
        "只读列出 Yomori 中已配置的本机脚本任务、已安装脚本包与通道/队列就绪状态（不暴露本机绝对路径，不维护第二套任务配置）。",
        json!({"channel":text,"channel_id":text,"enabled_only":flag}),
        &[],
        true,
    );
    add(
        "script_run",
        "受控调用或监控 Yomori 中已配置的本机脚本任务（action: start/status/wait/stop）。start 与 SML 共享独占派发锁与 STOP/pending 检查，确保单输入源交接；支持 timeout_secs、stop_on_timeout 与只读显存双帧 stop_watch（命中结束画面后自动停止脚本并归还控制权）。",
        json!({"action":{"type":"string","enum":["start","status","wait","stop"]},"channel":text,"channel_id":text,"task":text,"tasks":{"type":"array","items":text,"minItems":1,"maxItems":16},"confirm_input":yes,"auto_connect":flag,"wait":flag,"timeout_secs":{"type":"integer","minimum":1,"maximum":3600},"poll_ms":{"type":"integer","minimum":200,"maximum":5000},"stop_on_timeout":flag,"stop_watch":{"type":"object"}}),
        &[],
        false,
    );
    add(
        "game_targets",
        "只读检查主控能力（同时兼容新旧 Yomori 协议）、当前访问模式和通道状态。通道未连接时可用 game_connect。",
        json!({}),
        &[],
        true,
    );
    add(
        "game_windows",
        "只读枚举指定通道副会话中的可见窗口、进程文件名、客户区坐标与桌面分辨率，便于免配置直接定位窗口。",
        json!({"channel":text,"channel_id":text,"process_exe":text,"auto_connect":flag}),
        &[],
        true,
    );
    add(
        "game_target_list",
        "只读列出本机已登记的游戏窗口目标（local/targets.json）。窗口工具也支持不登记直接传 channel/process_exe。",
        json!({}),
        &[],
        true,
    );
    add(
        "game_target_save",
        "仅 full 模式可用：新增或更新 local/targets.json 中的可选目标别名；process_exe、adapter_luid、size 和 transport 均可省略并按需自动识别。",
        json!({"target":text,"channel_id":text,"channel":text,"process_exe":text,"adapter_luid":text,"size":{"type":"array","items":{"type":"integer"},"minItems":2,"maxItems":2},"port":{"type":"integer","minimum":1,"maximum":65535},"transport":{"type":"string","enum":["auto","d3d11","png"]},"approved":{"type":"object"}}),
        &["target"],
        false,
    );
    add(
        "game_target_remove",
        "仅 full 模式可用：从 local/targets.json 删除指定游戏窗口目标别名。",
        json!({"target":text}),
        &["target"],
        false,
    );
    add(
        "game_connect",
        "连接或（full 模式下）断开已有副会话。可传 target、channel（名称或 ID）或 channel_id，单通道可省略。已就绪时直接复用。",
        json!({"target":text,"channel":text,"channel_id":text,"disconnect":flag}),
        &[],
        false,
    );
    add(
        "game_input",
        "仅 full 模式可用：通过 Yomori 独立副会话直接发送单步或批量键鼠/文本操作（click、move、drag、wheel、key、type、wait、raw），兼容新旧 Yomori 协议且无需预先登记 targets.json；传 include_image:true 可立即返回动作后画面。",
        json!({"target":text,"channel":text,"channel_id":text,"process_exe":text,"action":{"type":"object"},"actions":{"type":"array","minItems":1,"maxItems":64},"include_image":flag,"full_resolution":flag,"auto_connect":flag,"allow_busy_queue":flag,"force":flag}),
        &[],
        false,
    );
    add(
        "plugin_save",
        "仅 full 模式可用：直接从声明式 JSON 图安装或更新活动包插件到本机用户目录，支持自动递增版本号。",
        json!({"id":text,"version":text,"graph":{"type":"object"},"graphs":{"type":"object"},"update":flag}),
        &["id"],
        false,
    );
    add(
        "plugin_promote",
        "仅 full 模式可用：直接启用 event_repair 生成的修复候选版本。",
        json!({"candidate":text}),
        &["candidate"],
        false,
    );
    add(
        "plugin_manage",
        "仅 full 模式可用：回滚（rollback）或卸载（uninstall）本机已安装的活动包插件。",
        json!({"action":{"type":"string","enum":["rollback","uninstall"]},"pack":text}),
        &["action", "pack"],
        false,
    );
    add(
        "game_observe",
        "双帧只读采样（Windows 上优先走 Yomori D3D11 零拷贝显存帧流）。支持单框 region 或一次双帧批量采样 regions（1–32 个矩形或配置对象）；支持已登记 target 或直接传 channel/process_exe（单通道可省略）；auto 自动评测；base_size 映射参考区域；template_scales 多尺度局部搜索；ocr_language 返回文字与窗口词框。",
        json!({"target":text,"channel":text,"channel_id":text,"process_exe":text,"auto":flag,"auto_connect":flag,"base_size":{"type":"array"},"white_text":flag,"template":flag,"template_reference":{"type":"object"},"template_size":{"type":"array","minItems":2,"maxItems":2},"template_scales":{"type":"array","items":{"type":"number","minimum":0.5,"maximum":2.0},"minItems":1,"maxItems":8},"search_region":{"type":"array","minItems":4,"maxItems":4},"ocr_language":text,"region":{"type":"array","items":{"type":"integer"},"minItems":4,"maxItems":4},"regions":{"type":"array","minItems":1,"maxItems":32},"mask":{"type":"array","items":{"type":"integer","minimum":0},"minItems":4,"maxItems":4}}),
        &[],
        true,
    );
    add(
        "game_view",
        "获取当前窗口或通道桌面画面（默认最大 960×540，传 full_resolution:true 返回原始分辨率）。无需预登记 targets.json，可直接传 channel/process_exe（单通道可省略）。队列运行时也可只读查看。",
        json!({"target":text,"channel":text,"channel_id":text,"process_exe":text,"if_changed_since":text,"full_resolution":flag,"auto_connect":flag,"annotate":flag,"auto_annotate":flag,"filter":{"type":"object"},"annotations":{"type":"array"},"point":{"type":"array","minItems":2,"maxItems":2}}),
        &[],
        true,
    );
    add(
        "game_analyze",
        "只读采集 2–32 张新帧，分析动态区域与稳定帧比例，并推荐 RGB、模板或 OCR。支持直接传 channel/process_exe。",
        json!({"target":text,"channel":text,"channel_id":text,"process_exe":text,"auto_connect":flag,"region":{"type":"array","minItems":4,"maxItems":4},"base_size":{"type":"array","minItems":2,"maxItems":2},"ocr_language":text,"frames":{"type":"integer","minimum":2,"maximum":32}}),
        &[],
        true,
    );
    add(
        "event_record",
        "只读采样一站并生成活动草稿。action 为 click、wait、click_handoff、key_handoff 或 finish。支持直接传 channel/process_exe。",
        json!({"target":text,"channel":text,"channel_id":text,"process_exe":text,"auto_connect":flag,"region":region,"base_size":{"type":"array"},"action":text,"click":{"type":"array"},"key":text,"draft":{"type":"object"}}),
        &["region"],
        true,
    );
    add(
        "game_inspect",
        "原始分辨率裁剪 [x,y,w,h]，每边最多 4096 像素。无需预登记 targets.json，可直接传 channel/process_exe。队列运行时也可只读查看。",
        json!({"target":text,"channel":text,"channel_id":text,"process_exe":text,"auto_connect":flag,"region":region,"if_changed_since":text}),
        &["region"],
        true,
    );
    add(
        "event_handoff",
        "读取运行诊断。include_image:true 默认重新取图；指定 run_id 和 frame 读取同进程 cache_frames 缓存。支持直接传 channel/process_exe。",
        json!({"target":text,"channel":text,"channel_id":text,"process_exe":text,"auto_connect":flag,"include_image":flag,"full_resolution":flag,"region":region,"if_changed_since":text,"run_id":text,"frame":{"type":"integer"},"auto_annotate":flag}),
        &[],
        true,
    );
    add(
        "event_watch",
        "用真实观察帧演练活动包，在首次点击或按键前停止。支持直接传 channel/process_exe；full 模式可省略 digest。",
        json!({"target":text,"channel":text,"channel_id":text,"process_exe":text,"auto_connect":flag,"pack":text,"digest":text,"candidate":text,"cache_frames":flag}),
        &["pack"],
        true,
    );
    add(
        "event_execute",
        "执行活动包（兼容新旧 Yomori 协议，支持免 targets.json 直接传 channel/process_exe）。standard 模式需本机批准摘要与 confirm_input:true；full 模式可省略 digest/confirm_input，支持候选包、最高 512 步预算、最长 600 秒超时与 ignore_loop。",
        json!({"target":text,"channel":text,"channel_id":text,"process_exe":text,"auto_connect":flag,"pack":text,"digest":text,"candidate":text,"confirm_input":yes,"cache_frames":flag,"timeout_secs":{"type":"integer","minimum":1,"maximum":600},"ignore_loop":flag,"allow_busy_queue":flag}),
        &["pack"],
        false,
    );
    add(
        "game_guide",
        "不传参数列出本机游戏；传 game_name 读取该游戏的界面和按键参考。",
        json!({"game_name":text}),
        &[],
        true,
    );
    add(
        "game_guide_save",
        "保存本机游戏资料。guide 包含 game_name、source、screens、keys。full 模式更新时可省略 previous。",
        json!({"guide":{"type":"object"},"previous":{"type":"object"}}),
        &["guide"],
        false,
    );
    add(
        "event_catalog",
        "列出全部活动和辅助脚本。",
        json!({}),
        &[],
        true,
    );
    add(
        "event_organize",
        "整理本机显示名：设置中文名或空字符串收为辅助脚本。",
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
        "慢系统提交本次交接的候选修复。full 模式下随后可直接调用 plugin_promote 启用。",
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
                Some("number") => v.is_number(),
                Some("boolean") => v.is_boolean() && rule.get("const").is_none_or(|c| c == v),
                Some("string") => {
                    v.is_string()
                        && rule["enum"]
                            .as_array()
                            .is_none_or(|items| items.iter().any(|item| item == v))
                }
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
    if name == "access_mode" {
        return if let Some(mode) = args.get("mode").and_then(Value::as_str) {
            repair::configure_access_mode(mode)
        } else {
            let mode = repair::access_mode()?;
            Ok(json!({"access_mode":mode,"full_access":mode == "full"}))
        };
    }
    if name == "admin_state" {
        return admin::state(&args);
    }
    if name == "game_target_list" {
        return admin::targets_list();
    }
    if name == "game_target_save" {
        return admin::target_save(&args);
    }
    if name == "game_target_remove" {
        return admin::target_remove(&args);
    }
    if name == "plugin_save" {
        return admin::plugin_save(&args);
    }
    if name == "plugin_promote" {
        return admin::plugin_promote(&args);
    }
    if name == "plugin_manage" {
        return admin::plugin_manage(&args);
    }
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
        return repair::stage(&args);
    }
    if name == "event_replay" {
        return event::replay(args);
    }
    if name == "yomori_launch" {
        return crate::yomori::launch_controller(args.get("timeout_secs").and_then(Value::as_u64));
    }
    if matches!(name, "game_analyze" | "event_record" | "game_input") {
        return crate::window::run(name, &args);
    }
    if matches!(name, "game_view" | "game_inspect" | "event_handoff") {
        if let Some(hash) = args.get("if_changed_since") {
            ensure!(queue::digest(hash), "invalid image digest");
        }
        if name == "event_handoff" {
            let alias = if let Some(t) = args.get("target") {
                queue::id(t)?.to_owned()
            } else {
                let root = packs::home()?;
                let full = repair::is_full_access_in(&root)?;
                let api = Local::new()?;
                crate::window::resolve_target(&root, &api, &args, full)?.alias
            };
            let picture = args["include_image"] == true;
            if let Some(frame) = args.get("frame") {
                ensure!(
                    picture
                        && args.get("region").is_none()
                        && args.get("if_changed_since").is_none(),
                    "historical frame requires include_image without crop or digest"
                );
                let run = crate::monitor::latest(&alias)?;
                ensure!(
                    args["run_id"].is_string() && args["run_id"] == run["id"],
                    "run changed"
                );
                return crate::monitor::cached(&run, frame, args["auto_annotate"] == true);
            }
            ensure!(
                args.get("run_id").is_none() && args.get("auto_annotate").is_none(),
                "historical frame required"
            );
            ensure!(
                picture || (args.get("region").is_none() && args.get("if_changed_since").is_none()),
                "include_image required for image parameters"
            );
            let mut out = if picture {
                crate::window::run(name, &args)?
            } else {
                json!({"input_authorized":false})
            };
            out["run"] = crate::monitor::latest(&alias)?;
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
    if name == "script_run" {
        return crate::scripts::run(&args);
    }
    if name == "yomori_call" {
        repair::require_full_access()?;
        let api = Local::new()?;
        let tool = args["tool"].as_str().context("tool required")?;
        let tool_args = args.get("arguments").cloned().unwrap_or_else(|| json!({}));
        let timeout = args.get("timeout_secs").and_then(Value::as_u64);
        return api.raw_call(tool, tool_args, timeout);
    }
    let api = Local::new()?;
    if name == "yomori_tools" {
        return api.list_tools();
    }
    if name == "script_tasks" {
        return crate::scripts::list_tasks(&api, &args);
    }
    let root = packs::home()?;
    let full = repair::is_full_access_in(&root)?;
    match name {
        "game_targets" => api.targets_overview(),
        "game_windows" => crate::window::list_windows(&api, &args, full),
        "game_connect" => crate::channel::connect(&api, &args),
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
                Ok(v)
                    if matches!(
                        name,
                        "game_view"
                            | "game_inspect"
                            | "event_handoff"
                            | "game_input"
                            | "yomori_call"
                    ) =>
                {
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
