# 按游戏选择活动 MCP 路线

四款游戏共用同一套上层 SaveMyLiver MCP 入口（[`savemyliver.json`](../../.agents/servers/savemyliver.json)，可通过 `savemyliver mcp` 启动，对应 [`src/savemyliver/interfaces/game_mcp.py`](../../src/savemyliver/interfaces/game_mcp.py)），通过 Yomori 通道取帧和输入并统一执行窗口互斥锁、`frame_id` 单次消费与后置画面确认。仅需日常队列调度与 AI 单步探索的星铁/绝区零/终末地用户，也可采用零 Python 的极简路线，直接连接 Yomori 内置 HTTP MCP（`http://127.0.0.1:23100/mcp/`），详见[快速操作手册](../agent-quickstart.md)。

| 游戏 | 默认操作路线 |
| --- | --- |
| 星穹铁道（`hsr`） | SaveMyLiver MCP → 用户配置的 Yomori 本机通道（不预设固定名称，在 `local/profile.yaml` 指定）；日常队列可由 Yomori 会话代理调用 SRA。 |
| 绝区零（`zzz`） | SaveMyLiver MCP → 用户配置的 Yomori 本机通道；日常队列可由 Yomori 会话代理调用一条龙。 |
| 终末地（`ef`） | SaveMyLiver MCP → 用户配置的 Yomori 本机通道；日常队列可由 Yomori 会话代理调用 OK-EF。 |
| 鸣潮（`ww`） | Yomori 独立副会话；每日和周常使用[本机 OKWW-DualPC](../../adapters/okww-dualpc/README.md)，与活动输入互斥。 |


`task_status(action="list" | "get" | "stop", run_id=...)` 用于查询活动执行器的真实运行状态，或对已选定的活动运行请求停止。停止请求不等同于已停止，面板应等待终态；Yomori 日常队列与活动运行仍有不同的停止入口。未知总进度不显示百分比。面板关闭不会终止活动运行。

## 使用统一 SaveMyLiver MCP 操作四款游戏

1. 加载 [`savemyliver.json`](../../.agents/servers/savemyliver.json)，在 `game_targets` 核对通道、`configured_targets` 和 `script_mcps`。`target` 为通道名或 `yomori:<channel>`；旧设备配置须重新绑定。参考 [profile.example.yaml](../examples/profile.example.yaml)，`setup --games` 要列出所有在玩的游戏。配置 `yomori_launch_task` 后可用 `game_launch(carrier="yomori", wait_seconds=15)`；传 `0` 不等待，`all` 仅含 Yomori。
2. 调用 `daily_tasks(action="list" | "start" | "stop" | "enable" | "disable", channel="", task="")` 直接查询或调度 Yomori 内置脚本商店/任务队列中的日常脚本（透传 `yomori_tasks`）。注意：`start` 启动整条已启用队列且不接受单任务筛选参数；在日常队列启动中、运行中或状态不可查时，`game_act`、`event_run` 与 Yomori 目标的非只读 `script_mcp_call` 会按 fail-closed 拒绝派发输入（需待队列空闲或经 `daily_tasks(action="stop")` 确认停止后重新 `game_observe` 取新帧；跨进程队列互斥与交接守卫细节见[架构与执行边界](../design.md#执行路径与安全边界)）。
3. 若某款游戏对应的上游脚本自带本地回环 MCP（例如星铁的 SRA、绝区零的 OneDragon），并在 `local/profile.yaml` 为该游戏配置了 `script_mcp_url`，可按需调用：
   - `script_mcp_tools(game)`：动态拉取该游戏的高层脚本工具清单；未配置脚本 MCP 的游戏（如 `ef`、`ww`）直接返回空列表（`configured: false, tools: []`）。默认按启发式规则自动过滤上游脚本的底层截屏/点击/按键原语（如 `sra_screenshot`、`sra_click_point`、`sra_operator_call`、`capture_game_screen`、`click_game`、`key_tap`、`drag`、`input_text`），避免与 SaveMyLiver 画面/输入控制冲突（如需显式放开，可在 `local/profile.yaml` 为对应游戏设置 `script_mcp_allow_raw_input: true`）。注意：工具名过滤为启发式规则且只读标记 `readOnlyHint` 由上游脚本声明，因此仅应接入可信的本机回环脚本 MCP 服务。
   - `script_mcp_call(game, tool, arguments)`：调用该游戏脚本的高层工具（如单任务执行、OCR、状态查询、队伍/配置读取）。强制回环地址、禁止 HTTP 重定向与压缩 `Content-Encoding`、限制 8 MiB 响应体，并略过 MCP 顶层 `content` 中的图片/音频及嵌入式二进制资源块（`structuredContent` 等 JSON 字段仍受 8 MiB 响应上限约束）；非只读工具要求该游戏具备可核验的目标窗口（由 `yomori_status` 解析、显式配置 `channel_id`），调用期间持有对应 `WindowLease`、对 Yomori 目标核验日常队列空闲（`queue.isRunning == false`）并清空旧 `frame_id`（若上游脚本工具为异步后台任务，恢复 `game_act` / `event_run` 前仍须先查询状态确认脚本已结束）。
4. `event_context(event_id, detail="summary")` 只查名称、状态和运行就绪；`normal` 加状态图和至多两条反思；默认 `full` 保留清单、模板、游戏索引和反思预算。本机候选可使运行预检通过，但不能替代包内交付审计。无图或缺资源时 `event_run` 返回 `not_ready`，不连接游戏。
5. `event_run(event_id, target, include_final_frame=False)` 仅正常完成时省略传图和授权；异常移交仍返回现场和相关反思。未知画面或连续无变化时停止核查。终点模板必须在最后一帧再次唯一命中，否则停止并交回现场；即使指定不回传成功画面，移交仍附现场。

## 画面与输入

`game_observe(target, max_side=960)` 只读缩略，不与 `xywh` 或 `lossless=True` 同用。操作前重新观察原图或原生像素 ROI，核对窗口、尺寸、位置和新 `frame_id`，用 `game_act` 单步执行 `click`、`double_click`、`drag`、`wheel` 或 `key`。默认自动重采并附 `frame_diff`，无变化时按 `advisory` 停止核查。`game_stop` 紧急停止并撤销授权。

[模板](ui-templates.md)用 `template_save(verify_static_ms=350)` 双帧核验、`template_check` 匹配。`event_reflect` 可用 `supersedes_id` 提炼反思，切片脱敏且禁止同名覆写。

## 共用安全规则

每个窗口只允许一个主动输入方。只读观察或模板唯一命中不自动触发点击，收到派发回执也不代表游戏目标达成。目标不唯一、连接或窗口变化、无法确认输入结果时停止，不自动补点。不要把设备 ID、通道、分辨率、按钮坐标或历史实测结论用作其他游戏的默认值。

首次接入时，用 `event_context(detail="catalog", game="hsr", limit=10)` 浏览当前安装中生效的活动，
无需先建索引或连接 Yomori。可用 `query` 按名称或 ID 过滤，按原条件传回 `after=next_cursor` 查看下一页；
`unavailable` 是该页跳过的无效清单数。 `reference_only` 只供参考；`graph_unchecked` 表示声明了图，
并不保证图、素材、依赖或本机授权齐全。运行前仍须通过单项 `detail="summary"` 查看就绪状态。

运行预检会核对节点搜索框、模板尺寸和声明式操作坐标；无效时不连接游戏，返回节点和原因。
候选与非草稿活动还要求模板源分辨率匹配活动清单。草稿可用不同于清单的尺寸试验，但同一张图的模板必须来自同一种帧分辨率；这不代表已通过兼容验证。
