# 按游戏选择活动 MCP 路线

四款游戏共用同一套上层 SaveMyLiver MCP 入口（[`savemyliver.json`](../../.agents/servers/savemyliver.json)，可通过 `savemyliver mcp` 启动，对应 [`src/savemyliver/interfaces/game_mcp.py`](../../src/savemyliver/interfaces/game_mcp.py)），在内部按游戏自动路由到底层传输后端并统一执行窗口互斥锁、`frame_id` 单次消费与后置画面确认。仅需日常队列调度与 AI 单步探索的星铁/绝区零/终末地用户，也可采用零 Python 的极简路线，直接连接 Yomori 内置 HTTP MCP（`http://127.0.0.1:23100/mcp/`），详见[快速操作手册](../agent-quickstart.md)。

| 游戏 | 默认操作路线 |
| --- | --- |
| 星穹铁道（`hsr`） | SaveMyLiver MCP → 用户配置的 Yomori 本机通道（不预设固定名称，在 `local/profile.yaml` 指定）；日常队列可由 Yomori 会话代理调用 SRA。 |
| 绝区零（`zzz`） | SaveMyLiver MCP → 用户配置的 Yomori 本机通道；日常队列可由 Yomori 会话代理调用一条龙。 |
| 终末地（`ef`） | SaveMyLiver MCP → 用户配置的 Yomori 本机通道；日常队列可由 Yomori 会话代理调用 OK-EF。 |
| 鸣潮（`ww`） | 任务引擎只运行在用户本机。SaveMyLiver MCP（`rustdesk:<设备ID>`）与本机 OKWW-DualPC 共用本机 RustDeskMCP 操作远端鸣潮；不使用 Yomori。受监督 100 分每日已实机走通，交互式桌面不抢焦与无人值守尚未开放。 |

## 使用统一 SaveMyLiver MCP 操作四款游戏

1. 在 MCP 客户端加载项目级单一配置 [`savemyliver.json`](../../.agents/servers/savemyliver.json)（或通过 `uvx --from git+https://github.com/Tonkic/SaveMyLiver.git savemyliver mcp --root <活动包目录>` 按需拉起）。Yomori 用户可先免建 `local/profile.yaml`，直接通过 `game_targets` 查看在线通道、`game_observe` 核对画面后显式传 `target`；如需为各游戏持久化绑定通道、鸣潮设备 ID、交互式计划任务或单游戏脚本 MCP 地址（`--script-mcp <game>=<回环URL>`），运行 `uv run savemyliver setup` 写入 `local/profile.yaml`（参考模板 [`profile.example.yaml`](../examples/profile.example.yaml)）。再调用 `game_targets` 查看当前在线的 Yomori 通道、RustDesk 会话、`configured_targets` 映射与各游戏的 `script_mcps` 就绪状态；若载体离线且本机已配置交互式计划任务（`yomori_launch_task` / `rustdesk_launch_task`），可直接调用 `game_launch(carrier="yomori" | "rustdesk" | "all", wait_seconds=15.0)` 在用户主桌面拉起载体并等待就绪（`carrier="all"` 会串行处理两个载体，`wait_seconds` 为单个载体的就绪等待预算，传 `0` 可仅触发不等待）。
2. 调用 `daily_tasks(action="list" | "start" | "stop" | "enable" | "disable", channel="", task="")` 直接查询或调度 Yomori 内置脚本商店/任务队列中的日常脚本（透传 `yomori_tasks`；`start` 不接受单任务筛选参数，且因 Yomori 的 `yomori_tasks(list)` 会隐藏各通道的 `Finish`/收尾任务、`Start()` 仍可能向其他已配置通道派发收尾指令，`start` 会在持有 `yomori_status` 报告的**全部** Yomori 通道及已启用任务通道 `WindowLease` 后、发送启动 RPC 之前递增跨进程队列版本（epoch）并预先写入启动交接守卫，持续轮询直至 `queue.isRunning` 翻转为 `true` 后才清除守卫并释锁；若启动请求超时/报错或轮询超时，守卫将续期并按 fail-closed 保持有效，仅在状态确认运行、交接过期或 `daily_tasks(action="stop")` 明确返回 `stopped=true` 且 `isRunning=false` 时才清除；`game_observe` 采样帧会绑定跨进程队列版本与采样时队列空闲状态，`game_act`、`event_run` 与 Yomori 目标的非只读 `script_mcp_call` 均会在持有规范窗口租约后核对 `yomori_status.queue.isRunning == false`、无待交接守卫且未跨越队列执行周期，队列运行中、启动中、跨周期旧帧或状态不可查时均拒绝派发输入）。
3. 若某款游戏对应的上游脚本自带本地回环 MCP（例如星铁的 SRA、绝区零的 OneDragon），并在 `local/profile.yaml` 为该游戏配置了 `script_mcp_url`，可按需调用：
   - `script_mcp_tools(game)`：动态拉取该游戏的高层脚本工具清单；未配置脚本 MCP 的游戏（如 `ef`、`ww`）直接返回空列表（`configured: false, tools: []`）。默认按启发式规则自动过滤上游脚本的底层截屏/点击/按键原语（如 `sra_screenshot`、`sra_click_point`、`sra_operator_call`、`capture_game_screen`、`click_game`、`key_tap`、`drag`、`input_text`），避免与 SaveMyLiver 画面/输入控制冲突（如需显式放开，可在 `local/profile.yaml` 为对应游戏设置 `script_mcp_allow_raw_input: true`）。注意：工具名过滤为启发式规则且只读标记 `readOnlyHint` 由上游脚本声明，因此仅应接入可信的本机回环脚本 MCP 服务。
   - `script_mcp_call(game, tool, arguments)`：调用该游戏脚本的高层工具（如单任务执行、OCR、状态查询、队伍/配置读取）。强制回环地址、禁止 HTTP 重定向与压缩 `Content-Encoding`、限制 8 MiB 响应体，并略过 MCP 顶层 `content` 中的图片/音频及嵌入式二进制资源块（`structuredContent` 等 JSON 字段仍受 8 MiB 响应上限约束）；非只读工具要求该游戏具备可核验的目标窗口（由 `yomori_status` 解析、显式配置 `channel_id` 或 `rustdesk:<设备ID>`），调用期间持有对应 `WindowLease`、对 Yomori 目标核验日常队列空闲（`queue.isRunning == false`）并清空旧 `frame_id`（若上游脚本工具为异步后台任务，恢复 `game_act` / `event_run` 前仍须先查询状态确认脚本已结束）。
4. 调用 `event_context` 读取已有活动包的 `graph.yaml` 状态图、对应游戏的 L1 `game_index` 指针与按字符预算召回的历史反思；若活动包已就绪，调用 `event_run(event_id, target)`（已在 `local/profile.yaml` 为该游戏绑定目标时可省略 `target`；未绑定时必须先核对画面再显式传入 `target`，不静默猜通道或设备 ID；若活动包微技能依赖未安装的可选 `cv2`，会在发送输入前直接报错提示 `--extra vision`）在本地毫秒级运行状态图与 `skills/*.py` 微算子，遇到未知弹窗、连续无变化动作（配置 `max_unchanged_actions` 时）或超时会自动停机并返回现场 `frame_id` 与相关反思经验供 Agent 热接管。
5. 探索陌生界面或热接管解围时，调用 `game_observe`（传入 `target="<你的通道名>"` 或 `target="rustdesk:<设备ID>"`，可选 `xywh` 原生像素局部裁剪）获取画面与一次性 `frame_id`，再调用 `game_act` 执行单步输入（Yomori 通道支持 `click` / `double_click` / `drag` / `wheel` / `key`；RustDesk 通道支持 `click` / `double_click`（不支持 `hold_ms > 0`）、`wheel`（需 `desktop_input`）与 `key`（长按单键需 `desktop_input`），拖拽需改用受监督 DualPC `CombatDevice.swipe`；按键传 `"Esc"`、`"Enter"`、`"F8"` 等直观键名，默认在动作后自动重采新画面并附带前后帧像素差分 `frame_diff` 与连续无变化/长探索 `advisory` 提示）。模板提取与匹配使用 `template_save`（支持 `in_pack=True` 与 `verify_static_ms=350` 防闪烁检查）和 `template_check`，反思提纯与 UID 脱敏切片保存使用 `event_reflect`（支持 `supersedes_id` 合并压缩旧条目，拒绝覆写已有同名切片）；紧急中断调用 `game_stop`。详见[区域取帧与模板](ui-templates.md)。

## 使用 RustDeskMCP 操作鸣潮的底层约束

远程游戏机只运行鸣潮并保留已有 RustDesk 连接，不安装任务引擎。不要在另一台控制机或虚拟机运行 OKWW。按 [RustDeskMCP 单步指南](rustdesk-mcp.md)核对本次设备 ID 和远端游戏画面；[DXGI 预检](../../adapters/okww-dualpc/README.md)只用于前台诊断。

后台连续战斗接入复用 SaveMyLiver 的 `RustDeskMcpControl`：OKWW 从指定设备取新帧，按远端帧坐标识别目标，经同一连接和输入锁发送动作，再用后续远端帧确认结果。禁止回退到本机桌面采集、激活窗口或 `SendInput`。设备变化、帧过期或缺少任务所需按下与释放能力时停止，不自动重试输入。

## 共用安全规则

每个窗口只允许一个主动输入方。只读观察或模板唯一命中不自动触发点击，收到派发回执也不代表游戏目标达成。目标不唯一、连接或窗口变化、无法确认输入结果时停止，不自动补点。不要把设备 ID、通道、分辨率、按钮坐标或历史实测结论用作其他游戏的默认值。
