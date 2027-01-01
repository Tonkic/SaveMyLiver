use crate::{admin, modules, packs, queue, repair, yomori::Local};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::io::{self, BufRead, Read, Write};

const MCP_INSTRUCTIONS: &str = "护肝酱：实机只用宿主直连的 SML MCP。先用 game_targets 核对副会话和窗口，再用 game_view 确认 d3d11 原生 image。缺工具或图片、未知画面、未决回执时暂停输入并核实，不通过 CLI、文件、浏览器、脚本或直连 Yomori 回退。仅限独立副会话、单输入源；禁用全局键鼠，不绕过反作弊或验证码，不读凭据。获授权才用 game_keyframe 留去隐私图片。\n\
旧调用和 Yomori 通道、别名不随首页偏好切换。原生代理用 game_targets(scope:native_agent) 发现，再给 native_targets 和窗口工具传原样 session；窗口还须 process_exe。多会话仅查状态和连接计划。脚本显式选 provider，能力不可用时停止，不跨后端重试。\n\
先查 admin_state。agent_only=true 时仅脚本→当前 Agent 两层交接，不向用户请求审批。中断后由 Agent 核实回执、释放和新画面，按原授权自行恢复或跳过受阻项；未决时仅查状态，STOP 立即停止。\n\
剧情选项不是未决输入。admin_state 返回 dialogue_choice=goal_or_first 时，当前 Agent 核实脚本释放和选项后自行推进普通对白：优先任务目标，否则选第一条可用对白，选后复核，不等用户。资源交易、不可逆决定和账号验证不属于普通对白。\n\
观察用 game_observe，等待用 game_wait，低频操作用 game_input，跑图用 game_align / game_navigate。攻略先查 game_guide，不足再联网或用 guide_search；网页仅作参考，操作前核实现场。\n\
活动用 event_catalog → event_context → event_watch，双帧唯一匹配且获授权才 event_execute。每个活动一个主包；社区用 plugin_manage 的 community_list / community_install。\n\
经授权的离线操作记录用 demonstration 导入和整理，草稿须复核，不授予输入权。\n\
新活动先查包、攻略、exploration list/status 和已授权辅助。明确授权后才 exploration start；同轮沿用返回的 activity_id，敏感画面停止，end_round 后查 summary，保留失败经验。记录不是输入许可。\n\
已知片段尽早 exploration draft/stage；第二次优先复用实验版，先 event_run、event_watch，再按摘要显式确认单次试跑。每轮 compare，失败或成功都可局部派生，录像和脚本分别交付。\n\
中断用 ai_takeover：kind=script 查原批次，kind=patrol 查已有巡检，kind=event 仅按返回的断点检查并交还。原窗口、效果和释放不明时只查状态；交还不重启。\n\
需要自行编写或调整 Rust 快系统脚本时，用 script_author 的 preview、stage、read、replay。仅创作声明式图，安装需单独授权，安装不是运行许可。每日配置走 daily_update 的计划与确认流程，不直接改第三方文件。\n\
exploration promote 仅整理已验证范围，另获安装许可才用 plugin_manage install_experiment；绝不自动上传。\n\
每轮游戏主动查一次 script_tasks(skills:true,game_name,channel_id)，不等用户点名。优先复用已授权且审阅过的对应任务；预设或名称不是授权。交接前查 script_patrol status，再用 script_patrol 或 script_run；不逐帧硬打，不用日常代替战斗，核实释放后再接管。配置用 daily_update，从 status 开始。";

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
        "admin_state",
        "查看开关和未决标记。按 channel_id 查 input_status 或用 request_id 查 input_request；input_resolve 需 full、摘要、核实效果和释放。clear 不处理通道记录。",
        json!({"mode":{"type":"string","enum":["standard","full"]},"clear":{"type":"array","items":{"type":"string","enum":["stop","input_pending","daily_pending","all"]}},"set_stop":flag}),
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
        "yomori_call",
        "仅 full：透传本机 Yomori 工具。不用于截图、输入或每日调度；每日配置用 daily_update。",
        json!({"tool":text,"arguments":{"type":"object"},"timeout_secs":{"type":"integer","minimum":1,"maximum":120}}),
        &["tool"],
        false,
    );
    add(
        "daily_update",
        "搭建或更新 Yomori 旧版每日任务，不启动游戏。先 status；help 可传 topic 查动作。写入需 full、摘要和确认；未决时查 status。",
        json!({"action":{"type":"string","enum":crate::scripts::daily_update::actions()},"topic":text,
            "recipe":{"type":"object","properties":{"format":{"type":"integer","const":1},"project_id":text,"preset_id":text},"required":["format","project_id","preset_id"],"additionalProperties":false},
            "channel_id":text,"task_id":text,"update_from":text,"digest":text,"confirm_update":yes,"confirm_resolved":yes}),
        &["action"],
        false,
    );
    add(
        "script_tasks",
        "只读查任务。每轮先用 skills:true 按 game_name 发现本机任务与预设，capability 可选。无 skills 时两词一起筛选任务名。",
        json!({"channel":text,"channel_id":text,"enabled_only":flag,"skills":flag,"game_name":text,"capability":text}),
        &[],
        true,
    );
    add(
        "script_patrol",
        "按通道巡检。status 查交接，wait 超时不停脚本。用 channel_id 和任务 ID task 做 check 预检；start 启动，attach 只挂接。修改需 full+confirm_input，恢复还须原 run_id、确认释放和 pre_check.require 双帧复核。",
        json!({"action":{"type":"string","enum":["check","status","wait","experience","start","attach","block","reconnect","resolve","resume"]},"channel_id":text,"task":text,"run_id":text,"confirm_input":yes,"confirm_released":yes,"confirm_resolved":yes,"verified_success":yes,"pre_check":{"type":"object"},"timeout_secs":{"type":"integer","minimum":1,"maximum":3600}}),
        &["action"],
        false,
    );
    add(
        "script_recover",
        "在原任务已明确失败、队列空闲且资源充足时，按本机审阅配方只执行领奖任务；原配置由护肝酱原子备份、临时修改并在结束后逐字节恢复。不会按名称猜任务，不重跑消费项。",
        json!({"action":{"type":"string","const":"recover_rewards"},"channel_id":text,"batch_id":text,"run_id":text,"task":text,"task_digest":text,"confirm_input":yes,"resource_guard":{"type":"object"},"include_image":flag,"format":{"type":"string","enum":["png","jpeg"]},"quality":{"type":"integer","minimum":30,"maximum":95},"max_width":{"type":"integer","minimum":160,"maximum":3840}}),
        &[
            "action",
            "channel_id",
            "batch_id",
            "run_id",
            "task",
            "task_digest",
            "confirm_input",
        ],
        false,
    );
    add(
        "script_run",
        "已审阅任务。默认 start 等 300 秒，超时尝试停止；status 查队列，run 查实例，wait_events 只等事件。review 预约退出验收；handoff 申请交接，核实后 continue/skip/restart。新动作参数见 help。stop_requested 不等于已释放。",
        json!({"action":{"type":"string","enum":["start","status","wait","stop"]},"channel":text,"channel_id":text,"process_exe":text,"task":text,"tasks":{"type":"array","items":text,"minItems":1,"maxItems":16},"confirm_input":yes,"auto_connect":flag,"wait":flag,"timeout_secs":{"type":"integer","minimum":1,"maximum":3600},"poll_ms":{"type":"integer","minimum":200,"maximum":5000},"stop_on_timeout":flag,"stop_script_only":flag,"stall_timeout_secs":{"type":"integer","minimum":10,"maximum":1800},"stop_on_stall":flag,"stall_threshold":{"type":"number","minimum":0.0005,"maximum":0.05},"pre_check":{"type":"object"},"post_check":{"type":"object"},"stop_watch":{"type":"object"},"resource_guard":{"type":"object"},"include_image":flag,"full_resolution":flag,"format":{"type":"string","enum":["png","jpeg"]},"quality":{"type":"integer","minimum":30,"maximum":95},"max_width":{"type":"integer","minimum":160,"maximum":3840},"regions":{"type":"array","minItems":1,"maxItems":8,"items":region},"exclude_cursor":flag}),
        &[],
        false,
    );
    add(
        "game_targets",
        "只读检查。无参数或 native 查桌面分身；已有通道显式传 backend:yomori 或 scope:all。registered 查登记，windows 列窗，include_yomori_tools:true 附工具。native_windows 用手动只读代理列窗（可选 process_exe）。native_agent 发现已授权代理，native_targets 须原样传其 session。multi 查多会话。均不授权输入。",
        json!({"scope":{"type":"string","enum":["all","registered","windows","native","native_windows","native_agent","native_targets","multi"]},"channel":text,"channel_id":text,"process_exe":text,"auto_connect":flag,"include_yomori_tools":flag}),
        &[],
        true,
    );
    add(
        "game_target",
        "仅 full 模式可用：管理 local/targets.json 中的可选目标别名（action: save 或 remove）。save 时 process_exe、adapter_luid、size 和 transport 均可省略；窗口工具也支持不登记直接传 channel/process_exe。",
        json!({"action":{"type":"string","enum":["save","remove"]},"target":text,"channel_id":text,"channel":text,"process_exe":text,"adapter_luid":text,"size":{"type":"array","items":{"type":"integer"},"minItems":2,"maxItems":2},"port":{"type":"integer","minimum":1,"maximum":65535},"transport":{"type":"string","enum":["auto","d3d11","png"]},"approved":{"type":"object"}}),
        &["action", "target"],
        false,
    );
    add(
        "game_connect",
        "Yomori：连接或（full 模式下）断开已有副会话，可传 target、channel 或 channel_id，单通道可省略。多会话：传 multi 清单的完整 key 作为 session 和 confirm_connect:true，仅复核连接计划，不登录、不连接。",
        json!({"target":text,"channel":text,"channel_id":text,"disconnect":flag,"confirm_connect":yes}),
        &[],
        false,
    );
    add(
        "game_input",
        "仅 full 模式可用。桌面分身：须先经本人授权并核对画面，传 session、process_exe、confirm_input:true 和单个 action。按 native_actions 选择 invoke_button、click 或 key；仅向原窗口操作，消息送达不证明游戏响应。旧通道：通过 Yomori 独立副会话直接发送单步或批量键鼠/文本操作（click（支持 pre_hover_ms）、move、move_relative、drag、wheel、key、chord（2–4 键同时按住释放）、type、wait、raw），兼容新旧 Yomori 协议且无需预先登记 targets.json；v2 置前激活非前台窗口后自动短暂等待焦点稳定（activate_settle_ms，默认 60ms，0–500ms）；传 include_image:true 可立即返回动作后显存画面（支持 format/quality/max_width/regions）。",
        json!({"target":text,"channel":text,"channel_id":text,"process_exe":text,"action":{"type":"object"},"actions":{"type":"array","minItems":1,"maxItems":64},"activate_settle_ms":{"type":"integer","minimum":0,"maximum":500},"include_image":flag,"full_resolution":flag,"format":{"type":"string","enum":["png","jpeg"]},"quality":{"type":"integer","minimum":30,"maximum":95},"max_width":{"type":"integer","minimum":160,"maximum":3840},"regions":{"type":"array","minItems":1,"maxItems":8,"items":region},"exclude_cursor":flag,"auto_connect":flag,"allow_busy_queue":flag,"force":flag}),
        &[],
        false,
    );
    add(
        "game_align",
        "仅 full 模式可用：通用视觉伺服视角对准工具（需 Yomori 3.2.20+ move_relative）。在实时显存/截图帧中用 color_blob（RGB/HSV 连通域）或 template（多尺度边缘模板）定位目标质心，通过比例阻尼闭环将目标对准 reference_point（默认窗口中心）并双帧确认；传 calibrate:true 可自动测算相机灵敏度 gain 与轴向反转。目标丢失、歧义、超时或连续无响应立即停止。",
        json!({"target":text,"channel":text,"channel_id":text,"process_exe":text,"color_blob":{"type":"object"},"template":{"type":"object"},"base_size":{"type":"array","items":{"type":"integer","minimum":8},"minItems":2,"maxItems":2},"reference_point":{"type":"array","items":{"type":"number"},"minItems":2,"maxItems":2},"axis":{"type":"string","enum":["xy","x_only","y_only"]},"deadzone":{"type":"number","minimum":1.0,"maximum":500.0},"deadzone_y":{"type":"number","minimum":1.0,"maximum":500.0},"gain":{"type":"number","minimum":0.01,"maximum":20.0},"gain_x":{"type":"number","minimum":0.01,"maximum":20.0},"gain_y":{"type":"number","minimum":0.01,"maximum":20.0},"invert_x":flag,"invert_y":flag,"max_step_delta":{"type":"integer","minimum":1,"maximum":4000},"steps":{"type":"integer","minimum":1,"maximum":100},"step_delay_ms":{"type":"integer","minimum":0,"maximum":200},"button":{"type":"string","enum":["left","right","middle"]},"max_iterations":{"type":"integer","minimum":1,"maximum":60},"timeout_secs":{"type":"integer","minimum":1,"maximum":60},"settle_ms":{"type":"integer","minimum":0,"maximum":500},"calibrate":flag,"calibrate_pulse":{"type":"integer","minimum":10,"maximum":1000},"include_image":flag,"full_resolution":flag,"format":{"type":"string","enum":["png","jpeg"]},"quality":{"type":"integer","minimum":30,"maximum":95},"max_width":{"type":"integer","minimum":160,"maximum":3840},"auto_connect":flag,"allow_busy_queue":flag,"force":flag}),
        &[],
        false,
    );
    let mut nav_props = json!({
        "mode":{"type":"string","enum":["turn_to_heading","minimap_approach","beacon_approach"]},
        "target":text,"channel":text,"channel_id":text,"process_exe":text,
        "minimap":{"type":"object"},"target_heading_deg":{"type":"number"},
        "beacon":{"type":"object"},"stop_on":{"type":"object"},
        "base_size":{"type":"array","items":{"type":"integer","minimum":8},"minItems":2,"maxItems":2},
        "reference_point":{"type":"array","items":{"type":"number"},"minItems":2,"maxItems":2},
        "axis":{"type":"string","enum":["xy","x_only","y_only"]},
        "move_key":text,
        "step_hold_ms":{"type":"integer","minimum":50,"maximum":4000},
        "min_step_hold_ms":{"type":"integer","minimum":30,"maximum":4000},
        "angle_deadzone_deg":{"type":"number","minimum":1.0,"maximum":90.0},
        "deg_gain":{"type":"number","minimum":0.05,"maximum":50.0},
        "deadzone":{"type":"number","minimum":1.0,"maximum":500.0},
        "deadzone_y":{"type":"number","minimum":1.0,"maximum":500.0}
    });
    nav_props.as_object_mut().unwrap().extend(
        json!({
            "gain":{"type":"number","minimum":0.01,"maximum":20.0},
            "gain_x":{"type":"number","minimum":0.01,"maximum":20.0},
            "gain_y":{"type":"number","minimum":0.01,"maximum":20.0},
            "invert_x":flag,"invert_y":flag,
            "max_turn_delta":{"type":"integer","minimum":1,"maximum":4000},
            "max_step_delta":{"type":"integer","minimum":1,"maximum":4000},
            "steps":{"type":"integer","minimum":1,"maximum":100},
            "step_delay_ms":{"type":"integer","minimum":0,"maximum":200},
            "button":{"type":"string","enum":["left","right","middle"]},
            "arrive_radius_px":{"type":"number","minimum":2.0,"maximum":300.0},
            "slow_down_radius_px":{"type":"number","minimum":2.0,"maximum":1000.0},
            "rim_radius_px":{"type":"number","minimum":2.0,"maximum":1000.0},
            "min_progress_px":{"type":"number","minimum":0.1,"maximum":100.0},
            "min_scene_change":{"type":"number","minimum":0.001,"maximum":0.5},
            "walk_stall_limit":{"type":"integer","minimum":0,"maximum":20},
            "unstuck_keys":{"type":"array","items":text,"minItems":1,"maxItems":4},
            "unstuck_hold_ms":{"type":"integer","minimum":50,"maximum":2000},
            "max_unstuck_attempts":{"type":"integer","minimum":0,"maximum":6},
            "arrive_min_area":{"type":"integer","minimum":4},
            "arrive_min_width":{"type":"integer","minimum":2},
            "arrive_min_height":{"type":"integer","minimum":2},
            "max_iterations":{"type":"integer","minimum":1,"maximum":120},
            "timeout_secs":{"type":"integer","minimum":1,"maximum":120},
            "settle_ms":{"type":"integer","minimum":0,"maximum":500},
            "calibrate":flag,
            "calibrate_pulse":{"type":"integer","minimum":10,"maximum":1000},
            "include_image":flag,"full_resolution":flag,
            "format":{"type":"string","enum":["png","jpeg"]},
            "quality":{"type":"integer","minimum":30,"maximum":95},
            "max_width":{"type":"integer","minimum":160,"maximum":3840},
            "auto_connect":flag,"allow_busy_queue":flag,"force":flag
        })
        .as_object()
        .unwrap()
        .clone(),
    );
    add(
        "game_navigate",
        "仅 full 模式可用：通用 3D 闭环导航工具（需 Yomori 3.2.20+ move_relative 与 key hold_ms）。支持三种纯数据驱动模式：turn_to_heading（按小地图朝向角转向指定罗盘角或路标方位，默认自动排除路标像素环带干扰 exclude_target_mask，传 calibrate:true 可自动标定 deg_gain）、minimap_approach（小地图对准路标并按距离比例前进，含障碍卡死检测、可选 unstuck_keys 侧移脱困与双帧到达确认）、beacon_approach（屏幕信标居中并前进，arrive_min_area 使用色块实际像素数或缩放后模板框面积，含障碍卡死检测）。均支持视觉 stop_on。信标到达和 stop_on 各自需要连续两帧命中。目标/朝向丢失、无响应、卡死或 STOP 立即停止。",
        nav_props,
        &["mode"],
        false,
    );
    add(
        "plugin_manage",
        "管理声明式插件。community_list 只读；full 下 community_install、save、promote（旧修复）、install_experiment（另审探索候选，需 exploration_id、candidate、pack、expected_base、confirm_install:true）、rollback、uninstall。",
        json!({"action":{"type":"string","enum":["save","promote","install_experiment","rollback","uninstall","community_list","community_install"]},"pack":text,"id":text,"version":text,"graph":{"type":"object"},"graphs":{"type":"object"},"update":flag,"candidate":text,"feed":text,"query":text,"game_name":text,"sha256":text,"exploration_id":text,"expected_base":text,"confirm_install":yes}),
        &["action"],
        false,
    );
    add(
        "game_observe",
        "只读观察与分析（Windows 优先走 Yomori D3D11 零拷贝显存帧流）。支持单框 region、一次双帧批量 regions（1–32 项）、auto:true（可选 frames:2–32 多帧动态评测与方法推荐）、base_size 坐标映射、color_blob（RGB/HSV 颜色连通域质心定位）、minimap（小地图朝向角与路标方位/距离双帧估算）、template_scales 多尺度搜索，以及小框/大区域/全屏本地 OCR（支持 ocr_engine: \"auto\" | \"onnx\" | \"winrt\"——其中 onnx 走纯 Rust ort + DirectML GPU 运行 PP-OCRv6 小模型并自动按 SHA-256 缓存至用户目录，支持省略 ocr_language；另支持 ocr_query / ocr_queries 关键词检索与 ocr_scale: 1|2，返回像素坐标 window_rect / center 以及与压缩画面直接对应的归一化比例坐标 norm_rect / norm_center [0..1]）。",
        json!({"target":text,"channel":text,"channel_id":text,"process_exe":text,"auto":flag,"frames":{"type":"integer","minimum":2,"maximum":32},"auto_connect":flag,"base_size":{"type":"array"},"white_text":flag,"template":flag,"template_reference":{"type":"object"},"template_size":{"type":"array","minItems":2,"maxItems":2},"template_scales":{"type":"array","items":{"type":"number","minimum":0.5,"maximum":2.0},"minItems":1,"maxItems":8},"search_region":{"type":"array","minItems":4,"maxItems":4},"color_blob":{"type":"object"},"minimap":{"type":"object"},"ocr_language":text,"ocr_engine":{"type":"string","enum":["auto","onnx","winrt"]},"ocr_scale":{"type":"integer","minimum":1,"maximum":2},"ocr_query":text,"ocr_queries":{"type":"array","items":text,"minItems":1,"maxItems":16},"region":{"type":"array","items":{"type":"integer"},"minItems":4,"maxItems":4},"regions":{"type":"array","minItems":1,"maxItems":32},"mask":{"type":"array","items":{"type":"integer","minimum":0},"minItems":4,"maxItems":4}}),
        &[],
        true,
    );
    add(
        "game_wait",
        "只读显存帧等待原语（零 Token 消耗，不发输入）。在本地显存帧流中按条件轮询（poll_ms 支持 50–15000ms，低实时性场景可设 5000–10000ms；timeout_secs 支持 1–600s；长轮询期间按 ≤250ms 切片检查 STOP）。截止前须连续命中 confirm_frames 帧（默认 2），逾期结果不算成功。支持 not_black（等待黑屏过场结束）、stable（等待画面静止，默认跳过黑屏）、changed（等待相对基线或 since_digest 变化）、anchor（等待活动包 pack/packs 或 region+sha256 命中）、color_blob（等待色块出现）、ocr_contains（等待本地 OCR 出现 ocr_text/ocr_texts，支持 ocr_engine: \"auto\" | \"onnx\" | \"winrt\" 与 ocr_scale: 1|2 并返回像素与归一化比例坐标）。include_image:true 可附图（支持 format/quality/max_width/regions）；超时或停止时只复用已有整帧，不补拍，可能无图。",
        json!({"until":{"type":"string","enum":["not_black","stable","changed","anchor","color_blob","ocr_contains"]},"target":text,"channel":text,"channel_id":text,"process_exe":text,"auto_connect":flag,"region":region,"base_size":{"type":"array","items":{"type":"integer","minimum":8},"minItems":2,"maxItems":2},"min_luma":{"type":"number","minimum":0,"maximum":255},"allow_black":flag,"threshold":{"type":"number","minimum":0.0005,"maximum":0.5},"since_digest":text,"pack":text,"packs":{"type":"array","items":text,"minItems":1,"maxItems":8},"sha256":text,"white_text":flag,"mask":{"type":"array","items":{"type":"integer","minimum":0},"minItems":4,"maxItems":4},"color_blob":{"type":"object"},"ocr_language":text,"ocr_engine":{"type":"string","enum":["auto","onnx","winrt"]},"ocr_scale":{"type":"integer","minimum":1,"maximum":2},"ocr_text":text,"ocr_texts":{"type":"array","items":text,"minItems":1,"maxItems":16},"timeout_secs":{"type":"integer","minimum":1,"maximum":600},"poll_ms":{"type":"integer","minimum":50,"maximum":15000},"confirm_frames":{"type":"integer","minimum":1,"maximum":4},"include_image":flag,"full_resolution":flag,"format":{"type":"string","enum":["png","jpeg"]},"quality":{"type":"integer","minimum":30,"maximum":95},"max_width":{"type":"integer","minimum":160,"maximum":3840},"regions":{"type":"array","minItems":1,"maxItems":8,"items":region},"exclude_cursor":flag}),
        &["until"],
        true,
    );
    add(
        "game_view",
        "获取当前窗口或通道桌面画面（Windows 优先走 D3D11 显存读回后本机快速缩放压缩）。默认最大 960×540 PNG，支持 format:\"jpeg\"（quality 30–95）与 max_width（160–3840）显著节省图像 Token，支持 region:[x,y,w,h] 局部原分辨率裁剪、regions（1–8 个 ROI 拼成单张拼图并附 collage_layout 映射）与 exclude_cursor:true（需 Yomori 支持），返回含平均亮度 mean_luma。支持直接传 channel/process_exe，队列运行时也可只读查看。",
        json!({"target":text,"channel":text,"channel_id":text,"process_exe":text,"region":region,"regions":{"type":"array","minItems":1,"maxItems":8,"items":region},"if_changed_since":text,"full_resolution":flag,"format":{"type":"string","enum":["png","jpeg"]},"quality":{"type":"integer","minimum":30,"maximum":95},"max_width":{"type":"integer","minimum":160,"maximum":3840},"exclude_cursor":flag,"auto_connect":flag,"annotate":flag,"auto_annotate":flag,"filter":{"type":"object"},"annotations":{"type":"array"},"point":{"type":"array","minItems":2,"maxItems":2}}),
        &[],
        true,
    );
    add(
        "game_keyframe",
        "经用户授权，保存指定副会话游戏窗口的单张 D3D11 关键帧并返回同一 PNG。需明确传入排除 UID 和聊天等隐私的 region；不发送输入，不允许自定路径。",
        json!({"channel":text,"process_exe":text,"region":region,"kind":{"type":"string","enum":["entry","recognition","before","after","success","reward"]},"confirm_save":yes}),
        &[
            "activity_id",
            "channel",
            "process_exe",
            "region",
            "kind",
            "confirm_save",
        ],
        false,
    );
    add(
        "demonstration",
        "离线示教。import 用收件文件 SHA-256 作 id，须用户授权并传 confirm_import:true。后续用返回的 record_id 作 id：timeline 分页，step 按 seq 查看，draft 生成待审活动图或列出缺口。不连接游戏。",
        json!({"action":{"type":"string","enum":["import","timeline","step","draft"]},"id":{"type":"string","pattern":"^[0-9a-f]{64}$"},"confirm_import":yes,"offset":{"type":"integer","minimum":0,"maximum":255},"limit":{"type":"integer","minimum":1,"maximum":32},"seq":{"type":"integer","minimum":1,"maximum":256}}),
        &["action", "id"],
        false,
    );
    add(
        "event_record",
        "只读采样一站并生成活动草稿。action 为 click、wait、click_handoff、key_handoff 或 finish。支持直接传 channel/process_exe。",
        json!({"target":text,"channel":text,"channel_id":text,"process_exe":text,"auto_connect":flag,"region":region,"base_size":{"type":"array"},"action":text,"click":{"type":"array"},"key":text,"draft":{"type":"object"}}),
        &["region"],
        true,
    );
    add(
        "event_handoff",
        "读取运行诊断。run.proposal_unavailable 为 true 时，修复候选已过期或无法核验，不要复用旧编号。include_image:true 默认重新取图；指定 run_id 和 frame 读取同进程 cache_frames 缓存。支持直接传 channel/process_exe。",
        json!({"target":text,"channel":text,"channel_id":text,"process_exe":text,"auto_connect":flag,"include_image":flag,"full_resolution":flag,"region":region,"if_changed_since":text,"run_id":text,"frame":{"type":"integer"},"auto_annotate":flag}),
        &[],
        true,
    );
    add(
        "event_watch",
        "只读演练，首次输入前停在 before_click、before_key 或 before_sequence。普通包在 full 下可省略 digest。实验版须传 pack、digest、experiment 和本轮 activity_id；先推演，不接受 candidate、allow_busy_queue 或 ignore_loop。",
        json!({"target":text,"channel":text,"channel_id":text,"process_exe":text,"auto_connect":flag,"pack":text,"digest":text,"candidate":text,"cache_frames":flag}),
        &["pack"],
        true,
    );
    add(
        "event_execute",
        "执行活动包。普通包 standard 需本机批准摘要和 confirm_input:true，full 可免。实验试跑和含 sequence 的图都需显式 digest、confirm_input:true 和 D3D11 控制租约，不能关闭循环保护。整包序列预检在本次图输入循环前执行，不说明同轮其他调用的结果。实验试跑另需 full、本轮 activity_id、experiment、有效 watch_id 和 trial_id；不得传 allow_busy_queue 或 ignore_loop。中断不重放。",
        json!({"target":text,"channel":text,"channel_id":text,"process_exe":text,"auto_connect":flag,"pack":text,"digest":text,"candidate":text,"confirm_input":yes,"cache_frames":flag,"timeout_secs":{"type":"integer","minimum":1,"maximum":600},"ignore_loop":flag,"allow_busy_queue":flag}),
        &["pack"],
        false,
    );
    add(
        "game_guide",
        "不传参数列出本机游戏；传 game_name 读取该游戏的界面、按键与攻略笔记（notes）参考。",
        json!({"game_name":text}),
        &[],
        true,
    );
    add(
        "game_guide_save",
        "保存本机游戏资料。guide 包含 game_name、source、screens、keys 及可选 notes（用于沉淀配队、装备搭配、解谜要点等纯文字参考）。full 模式更新时可省略 previous。",
        json!({"guide":{"type":"object"},"previous":{"type":"object"}}),
        &["guide"],
        false,
    );
    add(
        "guide_search",
        "只读联网检索游戏攻略、配队、装备搭配或解谜资料（传 query 关键词搜索，或传 url 读取单个公开网页纯文本正文）。默认支持免 Key 检索（DuckDuckGo Lite / Wikipedia），也可由宿主环境变量注入 BOCHA_API_KEY / TAVILY_API_KEY / BRAVE_API_KEY / SML_SEARCH_URL 提升中文攻略命中率。严格阻断内网 SSRF、不绕过验证码，返回内容仅供不可信参考（input_authorized: false）。",
        json!({"query":text,"url":text,"provider":{"type":"string","enum":["auto","bocha","tavily","brave","searxng","duckduckgo","wikipedia"]},"limit":{"type":"integer","minimum":1,"maximum":10},"max_chars":{"type":"integer","minimum":500,"maximum":16000},"lang":{"type":"string","enum":["auto","zh","en"]}}),
        &[],
        true,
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
        "离线推演给定识别结果，不派发输入。传 pack 解析活动包，或传 graph 回放单图。实验版用 pack 和 experiment，省略 activity_id；结果只供同版试跑预检，不证明业务成功。",
        json!({"pack":text,"graph":{"type":"object"},"frames":{"type":"array","maxItems":modules::MAX_REPLAY_FRAMES}}),
        &["frames"],
        true,
    );
    add(
        "event_repair",
        "慢系统提交本次交接的候选修复。full 模式下随后可直接调用 plugin_manage(action:\"promote\") 启用。",
        json!({"target":text,"run_id":text,"digest":text,"version":text,"graphs":{"type":"object"}}),
        &["target", "run_id", "digest", "version", "graphs"],
        false,
    );
    add(
        "activity_metrics",
        "按活动 ID 汇总调用、耗时及 Token 覆盖。可选 history 按活动、包或任务 ID 只查停止摘要。",
        json!({"activity_id":text,"history":{"type":"string","enum":["activity","pack","task"]}}),
        &["activity_id"],
        true,
    );
    add(
        "exploration",
        "本机授权自示教。先 help；start 需明确授权、窗口和安全区域。用返回的 activity_id 关联本轮窗口操作，summary/step 局部复盘。draft/stage 整理隔离版本，compare 比较实测结果，promote 只整理待审包。记录不授权输入或安装。",
        crate::exploration::properties(),
        &["action"],
        false,
    );
    add(
        "ai_takeover",
        "AI 接管。help 查绑定。script 使用原批次；patrol 只处理已有巡检；event 仅用同进程返回的断点。先 inspect；核实效果、释放和输入授权后 continue。无重启、无自动补点。",
        json!({"action":{"type":"string","enum":["help","inspect","wait","request","review","continue","skip","resolve"]},
            "kind":{"type":"string","enum":["script","patrol","event"]},"channel_id":text,"batch_id":text,"run_id":text,
            "task":text,"task_digest":text,"target":text,"pack":text,"digest":text,"confirm_input":yes,
            "confirm_released":yes,"confirm_resolved":yes,"verified_success":yes,"detail":flag,
            "after_seq":{"type":"integer","minimum":0},"timeout_ms":{"type":"integer","minimum":1,"maximum":15000},
            "timeout_secs":{"type":"integer","minimum":1,"maximum":3600}}),
        &["action"],
        false,
    );
    add(
        "script_author",
        "创作 Rust 快系统声明式脚本。help 查流程。preview/stage 传 pack、version、expected_base 和 graphs 或 settings。Windows 本机脚本配置用 config_preview/config_stage，仅生成待审副本。保存、安装和本机配置需 full，不启动游戏。",
        json!({"action":{"type":"string","enum":["help","preview","stage","read","replay","install","config_preview","config_stage"]},
            "task_id":text,"confirm_update":yes,"changes":{"type":"object","minProperties":1,"maxProperties":32,
                "additionalProperties":{"oneOf":[flag,{"type":"integer","minimum":0,"maximum":4294967295_u64}]}},
            "pack":text,"version":text,"expected_base":text,"draft_id":text,"digest":text,"confirm_install":yes,
            "graphs":{"type":"object","additionalProperties":{"type":"object"}},
            "settings":{"type":"object","additionalProperties":false,"properties":{
                "budget":{"type":"integer","minimum":0,"maximum":512},
                "entry":{"oneOf":[text,{"type":"array","items":text}]},
                "transition_ms":{"type":"object","additionalProperties":{"type":"integer","minimum":100,"maximum":15000}}}},
            "frames":{"type":"array","maxItems":modules::MAX_REPLAY_FRAMES}}),
        &["action"],
        false,
    );
    for tool in &mut list {
        let name = tool["name"].as_str().unwrap().to_owned();
        let fields = &mut tool["inputSchema"]["properties"];
        if matches!(
            name.as_str(),
            "event_run" | "event_context" | "event_watch" | "event_execute"
        ) {
            fields["experiment"] = crate::exploration::trial::schema(&name);
        }
        if name == "event_execute" {
            fields["watch_id"] = json!({"type":"string","description":"实验试跑需要同轮 event_watch 签发的演练编号，有效期 60 秒"});
            fields["trial_id"] = json!({"type":"string","description":"实验试跑使用同次演练签发的一次性编号，不重放输入"});
        }
        if !matches!(name.as_str(), "activity_metrics" | "exploration") {
            fields["activity_id"] = json!({"type":"string","description":"本地活动分组 ID。实验版 event_watch 和 event_execute 必传本轮 activity_id；实验版 event_run 须省略"});
            fields["host_tokens"] = json!({"type":"integer","minimum":0,"description":"宿主实测且只归属本次调用的 Token 增量；未知时省略"});
        }
        if name == "script_run" {
            fields["task_digest"] = text.clone();
            fields["action"]["enum"] = json!([
                "start",
                "status",
                "wait",
                "stop",
                "run",
                "wait_events",
                "handoff",
                "review",
                "continue",
                "skip",
                "restart",
                "help"
            ]);
            fields["batch_id"] = text.clone();
            fields["run_id"] = text.clone();
            fields["detail"] = flag.clone();
            fields["confirm_restart"] = yes.clone();
            fields["confirm_released"] = yes.clone();
            fields["after_seq"] = json!({"type":"integer","minimum":0});
            fields["timeout_ms"] = json!({"type":"integer","minimum":1,"maximum":15000});
        }
        if name == "admin_state" {
            fields["action"] =
                json!({"type":"string","enum":["input_status","input_request","input_resolve"]});
            for key in ["channel_id", "request_id", "digest"] {
                fields[key] = text.clone();
            }
            for key in ["confirm_released", "confirm_resolved", "confirm_manual"] {
                fields[key] = yes.clone();
            }
        }
        if name == "game_input" {
            fields["handoff"] = json!({"type":"object","properties":{"batch_id":text,"run_id":text,"task":text,"window_id":text,"window_generation":{"type":"integer","minimum":1},"confirm_released":yes},"additionalProperties":false,"required":["batch_id","run_id","task","window_id","window_generation","confirm_released"]});
        }
        routing::schema(&name, fields);
        let hint = match name.as_str() {
            "game_observe" => {
                fields["include_status"] = flag.clone();
                fields["include_image"] = flag.clone();
                fields["format"] = json!({"type":"string","enum":["jpeg","png"]});
                fields["max_width"] = json!({"type":"integer","minimum":160,"maximum":3840});
                " OCR 查询可合并 include_status 和 include_image；单关键词返回双帧唯一定位 unique_button。"
            }
            "event_watch" => {
                fields["adaptive_contrast"] = flag.clone();
                fields["alternatives"] = json!({"type":"array","minItems":1,"maxItems":7,"items":{"type":"object","properties":{"pack":text,"digest":text},"required":["pack","digest"],"additionalProperties":false}});
                " 仅非实验版可用 alternatives 追加同一游戏的已审阅包和摘要。"
            }
            "event_execute" => {
                fields["adaptive_contrast"] = flag.clone();
                fields["max_segments"] = json!({"type":"integer","minimum":1,"maximum":4});
                " 仅非实验版的独立两步点击确认图可在 full 模式显式传摘要、confirm_input 和 max_segments 连续交接，共享原预算。"
            }
            _ => continue,
        };
        tool["description"] = json!(format!("{}{hint}", tool["description"].as_str().unwrap()));
    }
    list
}

mod adapters;
mod author;
mod keyframe;
mod recovery;
mod routing;
mod takeover;
mod usage;
fn prepare(name: &str, args: &mut Value) -> Result<routing::Route> {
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
                        && rule.get("const").is_none_or(|constant| constant == v)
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
    routing::select(name, args)
}

pub fn dispatch(name: &str, mut args: Value) -> Result<Value> {
    let route = prepare(name, &mut args)?;
    // Trial routing and exploration can run a Yomori program before invoke().
    // A pinned call must never enter those paths, even on adapter failure.
    if !matches!(route, routing::Route::Legacy) {
        return usage::measure(name, args, |args| route.execute(name, &args));
    }
    if name == "activity_metrics" {
        if let Some(scope) = args["history"].as_str() {
            return crate::journal::recall(
                &packs::home()?,
                scope,
                queue::id(&args["activity_id"])?,
            );
        }
        return usage::report(queue::id(&args["activity_id"])?);
    }
    if name == "game_keyframe" {
        let id = queue::id(&args["activity_id"])?.to_owned();
        ensure!(
            !id.starts_with("smlx-"),
            "keyframes require a separate media activity id"
        );
        return usage::measure(name, args, |args| keyframe::capture(&id, &args));
    }
    if name == "exploration" {
        return crate::exploration::run(&args);
    }
    if let Some(reply) = crate::exploration::trial::route(name, &args)? {
        return Ok(reply);
    }
    usage::measure(name, args, |args| invoke(name, args))
}

fn invoke(name: &str, args: Value) -> Result<Value> {
    ensure!(args.get("experiment").is_none(), "unbound trial");
    if name == "admin_state" {
        return admin::state(&args);
    }
    if name == "game_target" {
        return admin::target_manage(&args);
    }
    if name == "plugin_manage" && args["action"] == "install_experiment" {
        return crate::exploration::candidate::install(&args);
    }
    if name == "plugin_manage" {
        ensure!(
            ["exploration_id", "expected_base", "confirm_install"]
                .iter()
                .all(|k| args.get(*k).is_none()),
            "unexpected exploration installation options"
        );
        return admin::plugin_manage(&args);
    }
    if name == "game_guide" {
        return crate::guides::read(&args);
    }
    if name == "game_guide_save" {
        return crate::guides::save(&args);
    }
    if name == "guide_search" {
        return crate::web::run(&args);
    }
    if name == "event_organize" {
        return crate::plugins::organize(&args);
    }
    if name == "ai_takeover" {
        return takeover::run(&adapters::Runtime, args);
    }
    if name == "script_author" {
        return author::run(&adapters::Runtime, &args);
    }
    if name == "event_repair" {
        return repair::stage(&args);
    }
    if name == "demonstration" {
        return crate::demonstration::run(&crate::local_paths::home()?, &args);
    }
    if name == "event_run" {
        let has_pack = args.get("pack").is_some();
        let has_graph = args.get("graph").is_some();
        ensure!(has_pack ^ has_graph, "specify either pack or graph");
        return if has_graph {
            modules::replay(args)
        } else {
            packs::call("event_run", &args)
        };
    }
    if name == "yomori_launch" {
        return crate::yomori::launch_controller(args.get("timeout_secs").and_then(Value::as_u64));
    }
    if name == "daily_update" {
        return crate::scripts::daily_update::run(&args);
    }
    if name == "script_patrol" {
        return takeover::Handoff::patrol(&adapters::Runtime, &args);
    }
    if matches!(name, "script_recover" | "script_run") {
        return takeover::Handoff::script(&adapters::Runtime, &args);
    }
    if matches!(
        name,
        "event_record" | "game_input" | "game_align" | "game_navigate"
    ) {
        return crate::window::run(name, &args);
    }
    if matches!(name, "game_view" | "event_handoff") {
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
    if matches!(
        name,
        "event_execute" | "event_watch" | "game_observe" | "game_wait"
    ) {
        return crate::window::run(name, &args);
    }
    if name.starts_with("event_") {
        return packs::call(name, &args);
    }
    if name == "yomori_call" {
        repair::require_full_access()?;
        let api = Local::new()?;
        let tool = args["tool"].as_str().context("tool required")?;
        let tool_args = args.get("arguments").cloned().unwrap_or_else(|| json!({}));
        let raw_transfer = tool.eq_ignore_ascii_case("yomori_tasks")
            && tool_args["action"].as_str().is_some_and(|op| {
                matches!(
                    op.trim().to_ascii_lowercase().as_str(),
                    "review" | "handoff" | "continue" | "restart" | "skip" | "resume"
                )
            });
        ensure!(
            !tool.eq_ignore_ascii_case("yomori_input") && !raw_transfer,
            "use game_input or script_run for guarded operations"
        );
        if tool == "yomori_tasks" && tool_args["action"] == "start" {
            crate::scripts::patrol::guard_raw(&packs::home()?, &api, &tool_args)?;
        }
        let timeout = args.get("timeout_secs").and_then(Value::as_u64);
        return api.raw_call(tool, tool_args, timeout);
    }
    if name == "game_targets" && args.get("scope").and_then(Value::as_str) == Some("registered") {
        return admin::targets_list();
    }
    let api = Local::new()?;
    if name == "script_tasks" {
        return crate::scripts::list_tasks(&api, &args);
    }
    let root = packs::home()?;
    let full = repair::is_full_access_in(&root)?;
    match name {
        "game_targets" => {
            let scope = args.get("scope").and_then(Value::as_str).unwrap_or("all");
            let wants_windows = scope == "windows"
                || args.get("channel").is_some()
                || args.get("channel_id").is_some()
                || args.get("process_exe").is_some();
            let mut out = if wants_windows {
                crate::window::list_windows(&api, &args, full)?
            } else {
                api.targets_overview()?
            };
            if let Ok(registered) = admin::targets_list_in(&root) {
                out["registered_targets"] = registered["targets"].clone();
                out["registered_count"] = registered["count"].clone();
            }
            if args["include_yomori_tools"] == true {
                out["yomori_tools"] = api.list_tools()?["tools"].clone();
            }
            Ok(out)
        }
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
            json!({"protocolVersion":version,"capabilities":{"tools":{},"logging":{}},"serverInfo":{"name":"savemyliver","version":env!("SML_DISPLAY_VERSION")},"instructions":MCP_INSTRUCTIONS})
        }
        "logging/setLevel"
            if matches!(
                params["level"].as_str(),
                Some(
                    "debug"
                        | "info"
                        | "notice"
                        | "warning"
                        | "error"
                        | "critical"
                        | "alert"
                        | "emergency"
                )
            ) =>
        {
            json!({})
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
            )
            .map(recovery::annotate)
            {
                Ok(v)
                    if matches!(
                        name,
                        "game_view"
                            | "game_keyframe"
                            | "game_wait"
                            | "game_observe"
                            | "event_handoff"
                            | "game_input"
                            | "game_align"
                            | "game_navigate"
                            | "script_run"
                            | "yomori_call"
                    ) =>
                {
                    crate::vision::content(v)
                }
                Ok(v) => {
                    json!({"content":[{"type":"text","text":v.to_string()}],"structuredContent":v})
                }
                Err(e) => recovery::failure(e.to_string()),
            }
        }
        _ => return Some(error(id, -32601, "Method not found")),
    };
    Some(json!({"jsonrpc":"2.0","id":id,"result":result}))
}
fn read_request(src: &mut impl BufRead) -> Result<Option<Vec<u8>>> {
    let mut line = Vec::new();
    let n = src.by_ref().take(1_048_577).read_until(b'\n', &mut line)?;
    ensure!(n <= 1_048_576, "oversized MCP request");
    Ok((n != 0).then_some(line))
}

use std::sync::{
    Arc, Weak,
    atomic::{AtomicBool, Ordering},
    mpsc::SyncSender,
};
type Incoming = Result<(Vec<u8>, Arc<AtomicBool>)>;
const INBOX_LIMIT: usize = 16;

// Weak references expire when dispatch drops the request. A ping must not
// replace the cancellation handle of a running trial. Never block the reader
// on a full queue while the executor could still be sending input.
#[derive(Default)]
struct Inbox(Vec<(Value, Weak<AtomicBool>)>);
impl Inbox {
    fn accept(&mut self, line: Vec<u8>, tx: &SyncSender<Incoming>) -> Result<()> {
        self.0.retain(|(_, flag)| flag.strong_count() > 0);
        let parsed = serde_json::from_slice::<Value>(&line).unwrap_or_default();
        if parsed["jsonrpc"] == "2.0"
            && parsed["method"] == "notifications/cancelled"
            && parsed.get("id").is_none()
        {
            for (id, weak) in &self.0 {
                if parsed["params"]["requestId"] == *id
                    && let Some(flag) = weak.upgrade()
                {
                    flag.store(true, Ordering::Release);
                }
            }
            return Ok(());
        }
        let flag = Arc::new(AtomicBool::new(false));
        if let Some(id) = parsed.get("id") {
            self.0.push((id.clone(), Arc::downgrade(&flag)));
        }
        tx.try_send(Ok((line, flag)))
            .map_err(|_| anyhow::anyhow!("MCP inbox full or disconnected; request not queued"))
    }
    fn read(&mut self, src: &mut impl BufRead, tx: &SyncSender<Incoming>) -> Result<()> {
        while let Some(line) = read_request(src)? {
            self.accept(line, tx)?;
        }
        Ok(())
    }
}
impl Drop for Inbox {
    fn drop(&mut self) {
        for (_, weak) in &self.0 {
            if let Some(flag) = weak.upgrade() {
                flag.store(true, Ordering::Release);
            }
        }
    }
}

#[test]
fn queued_ping_cannot_hide_cancellation_or_disconnect() -> Result<()> {
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    let mut inbox = Inbox::default();
    let line = |id| serde_json::to_vec(&json!({"jsonrpc":"2.0","id":id,"method":"ping"}));
    inbox.accept(line(1)?, &tx)?;
    let (_, a) = rx.recv()??;
    inbox.accept(line(2)?, &tx)?;
    inbox.accept(
        serde_json::to_vec(
            &json!({"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":1}}),
        )?,
        &tx,
    )?;
    assert!(a.load(Ordering::Acquire));
    let (_, b) = rx.recv()??;
    assert!(!b.load(Ordering::Acquire));
    inbox.accept(line(3)?, &tx)?;
    assert!(inbox.accept(line(4)?, &tx).is_err());
    drop(inbox);
    assert!(b.load(Ordering::Acquire));
    assert!(rx.recv()??.1.load(Ordering::Acquire));
    Ok(())
}

fn offline_help(v: &Value) -> bool {
    matches!(
        v["params"]["name"].as_str(),
        Some("daily_update" | "exploration" | "script_run" | "script_author" | "ai_takeover")
    ) && v["params"]["arguments"]["action"] == "help"
}

#[test]
fn closed_stdin_allows_script_help_but_not_default_start_or_transfer() {
    let mut v = json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"script_run","arguments":{}}});
    assert!(!offline_help(&v));
    for action in ["start", "review", "handoff", "restart", "help"] {
        v["params"]["arguments"]["action"] = json!(action);
        assert_eq!(offline_help(&v), action == "help");
    }
    assert_eq!(
        handle(&v).unwrap()["result"]["structuredContent"]["offline"],
        true
    );
}

pub fn serve() -> Result<()> {
    #[cfg(windows)]
    let session = crate::update_gate::Session::installed()?;
    // Keep the blocking stdin read separate so an idle server can retire between calls.
    // Only this thread dispatches requests and writes replies. Never replay a line.
    let (tx, rx) = std::sync::mpsc::sync_channel(INBOX_LIMIT);
    std::thread::spawn(move || {
        let mut inbox = Inbox::default();
        let result = inbox.read(&mut io::stdin().lock(), &tx);
        drop(inbox);
        if let Err(error) = result {
            let _ = tx.send(Err(error));
        }
    });
    let mut notifier = crate::scripts::patrol::Notifier::default();
    loop {
        use std::sync::mpsc::RecvTimeoutError;
        let (line, cancel) = match rx.recv_timeout(std::time::Duration::from_secs(1)) {
            Ok(request) => request?,
            Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => {
                #[cfg(windows)]
                if let Some(session) = &session
                    && session.draining()?
                {
                    break;
                }
                continue;
            }
        };
        #[cfg(windows)]
        if let Some(session) = &session
            && let Err(e) = session.request()
        {
            if let Ok(req) = serde_json::from_slice::<Value>(&line)
                && let Some(id) = req.get("id")
            {
                let mut dst = io::stdout().lock();
                writeln!(dst, "{}", error(id, -32000, &e.to_string()))?;
                dst.flush()?;
            }
            if session.draining()? {
                break;
            }
            continue;
        }
        let reply = match serde_json::from_slice::<Value>(&line) {
            Ok(v) => {
                // Offline help also supports a one-line pipe whose stdin closes immediately.
                let offline_help = offline_help(&v);
                let response = if cancel.load(Ordering::Acquire)
                    && v["method"] == "tools/call"
                    && !offline_help
                {
                    v.get("id")
                        .map(|id| error(id, -32800, "cancelled before dispatch"))
                } else {
                    crate::exploration_evidence::cancellable(cancel, || handle(&v))
                };
                if v["method"] == "logging/setLevel"
                    && response.as_ref().is_some_and(|r| r.get("result").is_some())
                {
                    notifier.level(&v["params"]["level"]);
                }
                response
            }
            Err(_) => Some(error(&Value::Null, -32700, "Parse error")),
        };
        if let Some(r) = reply {
            let mut dst = io::stdout().lock();
            writeln!(dst, "{r}")?;
            dst.flush()?;
        }
        #[cfg(windows)]
        if let Some(session) = &session {
            session.complete()?;
        }
    }
    Ok(())
}
