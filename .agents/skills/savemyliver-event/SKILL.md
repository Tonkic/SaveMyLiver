---
name: savemyliver-event
description: Explore a game event in SaveMyLiver, run existing event graphs via MCP, or step through unfamiliar screens and record reflections.
---

在项目根目录配合统一 MCP 服务（`.agents/servers/savemyliver.json`）使用。先按游戏阅读精简 L1 索引 `game_packs/<game>/index.md`，需要详细排障背景时再按指针阅读 `game_packs/<game>/knowledge.md`。

1. 调用 `game_targets` 核对在线目标、本机映射（`configured_targets`）与各游戏脚本 MCP 就绪状态（`script_mcps`，来自 `local/profile.yaml`）：若目标载体离线且 `launch_task_configured` 为 `true`，先调用 `game_launch(carrier="yomori" | "rustdesk" | "all")` 在主桌面拉起载体并等待上线。星铁、绝区零、终末地使用用户在 Yomori 中配置的通道名（不预设固定名称）；鸣潮使用本机 RustDeskMCP（`"rustdesk:<设备ID>"`）。不要猜测通道名，也不要把两个通道或设备的目标混用。
2. 日常队列与单游戏脚本 MCP：
   - 查询或启停 Yomori 中配置的日常脚本队列时，使用 `daily_tasks(action="list"|"start"|"stop"|"enable"|"disable")`；
   - 若某款游戏在 `local/profile.yaml` 配置了上游脚本回环 MCP（`script_mcp_url`），调用 `script_mcp_tools(game)` 获取高层工具（未配置时返回空列表；默认自动过滤底层截屏与点击原语），再用 `script_mcp_call(game, tool, arguments)` 调用高层子任务或 OCR/状态分析。
3. 检索已有活动包：调用 `event_context(event_id)`（自动附带对应游戏的 L1 `game_index`、状态图摘要、可用模板与精简反思）或运行 `uv run savemyliver index` 与 `uv run savemyliver search`。
4. 若活动包已具备 `graph.yaml`，直接调用 `event_run(event_id, target)`（已在 `local/profile.yaml` 为该游戏绑定目标时可省略 `target`；未绑定时先用 `game_targets` + `game_observe` 核对目标画面后再显式传入 `target`）启动本地高速状态图与微技能算子：
   - 返回 `status="completed"` 时，检查附带的结算画面确认目标达成；
   - 返回 `status="handoff"` 时，查看返回的现场画面（`frame_id`）、卡住节点（`stuck_after_node`）、`last_frame_diff`（如有）与自动召回的 `relevant_reflections`，用 `game_act` 现场解围并按 `savemyliver-skill-author` 增量修补脚本后继续运行。
5. 若是全新活动，先用 `game_observe` 获取整帧定位，检查局部按钮时优先改传 `xywh` ROI；每次 `game_act` 后同时核对新图与 `frame_diff`（若 `likely_no_effect=true` 或返回 `advisory` 告警，立即停止盲目重试并排查焦点、`hold_ms` 或坐标），边探索边提取静态模板并尽早下沉为 `graph.yaml`。
6. 停止条件：窗口或分辨率变化、连续无像素变化且原因不明、目标不确定或用户接管时调用 `game_stop`，不要盲目重复点击。
