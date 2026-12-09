---
name: savemyliver-event
description: Explore a game event in SaveMyLiver, run existing event graphs via MCP, or step through unfamiliar screens and record reflections.
---

在项目根目录配合统一 MCP 服务（`.agents/servers/savemyliver.json`）使用。先按游戏阅读 `game_packs/<game>/knowledge.md`。

1. 调用 `game_targets` 核对在线目标与本机映射（`configured_targets`，来自 `local/profile.yaml`）：若目标载体离线且 `launch_task_configured` 为 `true`，先调用 `game_launch(carrier="yomori" | "rustdesk" | "all")` 在主桌面拉起载体并等待上线。星铁、绝区零、终末地使用用户在 Yomori 中配置的通道名（不预设固定名称）；鸣潮使用本机 RustDeskMCP（`"rustdesk:<设备ID>"`）。不要猜测通道名，也不要把两个通道或设备的目标混用。
2. 检索已有活动包：调用 `event_context(event_id)`（或运行 `uv run savemyliver index` 与 `uv run savemyliver search`）读取活动清单、`graph.yaml` 节点结构、可用模板与历史反思经验（`reflections`）。
3. 若活动包已具备 `graph.yaml`，直接调用 `event_run(event_id, target)`（若已在 `local/profile.yaml` 配置该游戏目标，可省略 `target` 自动解析）启动本地高速状态图与微技能算子：
   - 返回 `status="completed"` 时，检查附带的结算画面确认目标达成；
   - 返回 `status="handoff"` 时，查看返回的现场画面（`frame_id`）、卡住节点（`stuck_after_node`）与自动召回的 `relevant_reflections`，用 `game_act` 现场解围并按 `savemyliver-skill-author` 增量修补脚本后继续运行。
4. 若是全新活动，使用 `game_observe` 获取 `frame_id`，再用 `game_act` 单步探索规则（默认自动重采操作后画面），边探索边提取静态模板并沉淀为可复用活动包。
5. 停止条件：窗口或分辨率变化、目标不确定、用户接管时调用 `game_stop`，不要盲目重复点击。
