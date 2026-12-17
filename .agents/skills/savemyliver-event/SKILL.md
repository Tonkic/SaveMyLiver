---
name: savemyliver-event
description: Explore a game event in SaveMyLiver, run existing event graphs via MCP, or step through unfamiliar screens and record reflections.
---

使用已经接入的统一 MCP 服务。Windows 发行版无需源码目录；源码版的 MCP 配置在 `.agents/servers/savemyliver.json`。先按游戏阅读精简 L1 索引 `game_packs/<game>/index.md`，需要详细排障背景时再按指针阅读 `game_packs/<game>/knowledge.md`。

先区分日常与活动，日常交给 `savemyliver-daily`。不要将鸣潮每日活跃和周度游历当活动。

1. 仅用于活动。四款游戏在 `game_targets` 核对 Yomori 通道、`configured_targets` 和 `script_mcps`，不猜目标。已配置计划任务且获授权时，可用 `game_launch(carrier="yomori")`。
2. 检查是否已有输入方：
- 日常或周常交给专用脚本，不用活动工具接管。队列、脚本仍在运行或状态不明时停止。
   - 若某款游戏在 `local/profile.yaml` 配置了上游脚本回环 MCP（`script_mcp_url`），调用 `script_mcp_tools(game)` 获取高层工具（未配置时返回空列表；默认自动过滤底层截屏与点击原语），再用 `script_mcp_call(game, tool, arguments)` 调用高层子任务或 OCR/状态分析。
3. 先按 `event_journey(game=..., query=...)` 搜活动；多项需选定，后页传 `after`。本地目录不代表游戏内开放。核对游戏内入口、版本和进度，传 `event_id` 与实测 `version` 复查；版本不符、包未获批准或身份不确定时不得快跑。`event_context(event_id, detail="summary")` 查 `readiness.ready`；`normal` 看图和至多两条反思；默认 `full` 含 L1 游戏索引。`game_observe(max_side=960)` 只读，不签发帧。`event_run(include_final_frame=False)` 仅在正常完成时省略终帧。
4. 若活动包已具备 `graph.yaml`，直接调用 `event_run(event_id, target)`（已在 `local/profile.yaml` 为该游戏绑定目标时可省略 `target`；未绑定时先用 `game_targets` + `game_observe` 核对目标画面后再显式传入 `target`）启动本地高速状态图与微技能算子：
   - 返回 `status="completed"` 时，检查附带的结算画面确认目标达成；
   - 返回 `status="handoff"` 时，查看返回的现场画面（`frame_id`）、卡住节点（`stuck_after_node`）、`last_frame_diff`（如有）与自动召回的 `relevant_reflections`，用 `game_act` 现场解围并按 `savemyliver-skill-author` 增量修补脚本后继续运行。
5. 若是全新活动，在确认实际活动名和入口后调用 `event_journey(action="draft", event_id="游戏.新英文短名", name="画面名称")`，不覆盖已有包。缺图和技能不代表需要重建。先用 `game_observe` 获取整帧定位，检查局部按钮时优先改传 `xywh` ROI；每次 `game_act` 后同时核对新图与 `frame_diff`（若 `likely_no_effect=true` 或返回 `advisory` 告警，立即停止盲目重试并排查焦点、`hold_ms` 或坐标），边探索边提取静态模板并尽早下沉为 `graph.yaml`。
6. 从入口开始，用 `event_journey(action="checkpoint", event_id=..., version=..., step=..., note=..., frame_id=...)` 存本机进度。只用已绑定通道最新完整实机帧，先核对游戏身份，备注不含账号。记录后旧帧失效。步骤为 `entry`（新一轮）、`stage`、`blocked`、`settlement` 和 `rewards`。断点用 `resume` 和实测版本查询，历史记录不能授权输入。`completed` 仅说明图终点成立；目检结算后回活动总览，核对每一关和可领取奖励，再用独立新帧记录 `rewards`。未确认的目标逐项列出；记录不会授予 verified。
7. 停止条件：窗口或分辨率变化、连续无像素变化且原因不明、目标不确定或用户接管时调用 `game_stop`，不要盲目重复点击。
