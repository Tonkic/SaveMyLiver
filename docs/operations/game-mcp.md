# 按游戏选择活动 MCP 路线

用 `xywh` 查看局部区域后，点击、滚轮及拖动起止点均须位于该区域内，坐标仍以完整画面为准。目标超出区域时重新观察。后端返回窗口标识或连接代次时，单步输入前复核其摘要；活动连续取帧发现变化时停止。`event_run(max_steps=...)` 只能缩小图中原有步数上限，不能加大预算。

[拍卖大亨](../../event_packs/zzz/auction-tycoon/SKILL.md)仅识别大众场标签后移交，估值、收益和限价模块用于离线分析，不自动竞拍。缺图的鸣潮和漂流画集草稿仍需采集、审阅和实测。星铁示例和赛博圣手的 `references/graph.draft.yaml` 仅供参考，不替换模拟或原生入口。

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
2. 调用 `daily_tasks(action="list" | "stop", channel="", task="")` 只查询或停止 Yomori 队列，不接受全局启动；在日常队列启动中、运行中或状态不可查时，`game_act`、`event_run` 与 Yomori 目标的非只读 `script_mcp_call` 会按 fail-closed 拒绝派发输入（需待队列空闲或经 `daily_tasks(action="stop")` 确认停止后重新 `game_observe` 取新帧；跨进程队列互斥与交接守卫细节见[架构与执行边界](../design.md#执行路径与安全边界)）。
3. 若某款游戏对应的上游脚本自带本地回环 MCP（例如星铁的 SRA、绝区零的 OneDragon），并在 `local/profile.yaml` 为该游戏配置了 `script_mcp_url`，可按需调用：
   - `script_mcp_tools(game)`：动态拉取该游戏的高层脚本工具清单；未配置脚本 MCP 的游戏（如 `ef`、`ww`）直接返回空列表（`configured: false, tools: []`）。默认按启发式规则自动过滤上游脚本的底层截屏/点击/按键原语（如 `sra_screenshot`、`sra_click_point`、`sra_operator_call`、`capture_game_screen`、`click_game`、`key_tap`、`drag`、`input_text`），避免与 SaveMyLiver 画面/输入控制冲突（如需显式放开，可在 `local/profile.yaml` 为对应游戏设置 `script_mcp_allow_raw_input: true`）。注意：工具名过滤为启发式规则且只读标记 `readOnlyHint` 由上游脚本声明，因此仅应接入可信的本机回环脚本 MCP 服务。
   - `script_mcp_call(game, tool, arguments)`：调用该游戏脚本的高层工具（如单任务执行、OCR、状态查询、队伍/配置读取）。强制回环地址、禁止 HTTP 重定向与压缩 `Content-Encoding`、限制 8 MiB 响应体，并略过 MCP 顶层 `content` 中的图片/音频及嵌入式二进制资源块（`structuredContent` 等 JSON 字段仍受 8 MiB 响应上限约束）；非只读工具要求该游戏具备可核验的目标窗口（由 `yomori_status` 解析、显式配置 `channel_id`），调用期间持有对应 `WindowLease`、对 Yomori 目标核验日常队列空闲（`queue.isRunning == false`）并清空旧 `frame_id`（若上游脚本工具为异步后台任务，恢复 `game_act` / `event_run` 前仍须先查询状态确认脚本已结束）。
4. `event_context(event_id, detail="summary")` 只查名称、状态和运行就绪；`normal` 加状态图和至多两条反思；默认 `full` 保留清单、模板、游戏索引和反思预算。本机候选可使运行预检通过，但不能替代包内交付审计。无图或缺资源时 `event_run` 返回 `not_ready`，不连接游戏。
5. `event_run(event_id, target, include_final_frame=False)` 仅正常完成时省略传图和授权；异常移交仍返回现场和相关反思。未知画面或连续无变化时停止核查。终点模板必须在最后一帧再次唯一命中，否则停止并交回现场；即使指定不回传成功画面，移交仍附现场。

## 按目标执行（开发版）

队列预检通过时，按 `queue_order` 的游戏顺序和 `approved_scope.tasks` 的同序任务 ID 展示确认清单，不按本机配置文件的顺序推断。桌宠与 Agent 使用相同的预检和执行接口；派发前再次核对范围，不能把回执当领奖证明。

若 `daily_plan` 返回 `uu_session_fix_busy`，表示主控的 UU 会话修正尚未空闲或无法确认安全。本次没有启动计划号。等修正结束后再对原通道重新预检，不会自动重试、切设置或换队列。新版主控允许修正已开启且空闲的已在线通道；旧版返回 `unsupported_side_effect` 时仍须核对实际收尾和其他设置，不能推断一定是 UU。

`game_setup(action="guide")` 返回只读接入步骤；`daily_report` 的 `review_flags` 只供复核。单游戏失败后可用 `daily_plan` 的 `defer_from` 预览隔离。运行中或状态不明时不进入终态诊断；停止或日志轮转后会保留本计划已观察到的消费风险，但不追加新周期日志。风险提示不证明消耗金额、账号归属或领奖，不能授权重试。详见[故障处理](../agent-quickstart.md#失败后保留其他游戏的执行机会)。

`game_setup` 发现、绑定或预览安装脚本；`daily_plan` 返回每款游戏的阻塞原因，`daily_scope` 仅预览或提示有待人工检查的恢复日志。没有上游原子条件写入和持久回执时，确认参数也不能启用自动隔离、自动恢复或 `daily_tasks(enable/disable)`。由本人在空闲且脚本释放后检查任务。参见[安全任务更新契约](yomori-task-contract.md)。所有配置均禁用旧 `daily_tasks(start)`。`yomori_conditional_queue` 随本机 MCP 提供，不另设开关。只读模式可查询身份、快照和回执；保存 ID、启动和取消需允许控制。配置令牌后需提供正确的 Bearer。遇到 `check_yomori_mcp_token` 核对进程令牌，`update_yomori_conditional_queue` 表示应更新主控，`task_ids_unavailable` 需经本人确认后用 `game_setup(action="prepare_queue", confirmation=...)` 保存任务 ID 并重新规划。主控不支持条件启动时，前三游只有 `preflight_ready`，无 `execution_supported` 和启动计划号；由本人在 Yomori 核对任务、预算和全部隐藏收尾后决定是否启动，不生成受管回执。鸣潮专用工坊独立运行。通用急停不等待报告，但不解除原操作的未决保护。用原端点查询匹配的主控代次、操作号和运行号；全局空闲不是对应运行的终态。查询历史终态不覆盖原文件，不从后续共享日志回填；`daily_report` 不把空闲当领奖。共享日志增量标记 `shared_log_unverified`，没有任务 ID 时不可据此独立认定成功。库存不完整时按 `check_script_inventory` 排查，不当作未安装；没有项目 ID 的包装脚本需要人工核对。按[首次配置与恢复步骤](../agent-quickstart.md#一句话任务开发版)核对隐藏收尾、停止和恢复。`event_journey` 的活动进度与 `task_status` 的单次执行记录不同，不可用历史帧授权。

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

`game_setup(action="capabilities", game="ef")` 只读返回脚本适配契约。回环 MCP 已配置不等于支持设置自适应。目前没有经过审阅的日常设置适配器，不能自动修改设置、回滚或单独补跑。上游至少应提供版本化、资源中性的配置字段、条件写入/回读/恢复及有界空载验证；补跑另需唯一运行 ID、逐项结果与消耗、独立选择未完成项。

`daily_report.games[游戏].diagnosis` 给出下一步人工检查。`script_end_hint` 和 `reward_log_hint` 只是未截断日志里的脚本提示，即使同一报告出现奖励提示和失败/消耗也不计为完成；轮转、缺失或截断时改核对归属及游戏画面。鸣潮的 `reward_review_required` 要查看游戏领奖页。报告不会把任何这类信号标为 `game_reward_verified`，也不授权重试。
