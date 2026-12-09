---
name: savemyliver-event
description: Explore a game event in SaveMyLiver, run existing event graphs via MCP, or step through unfamiliar screens and record reflections.
---

在项目根目录配合统一 MCP 服务（`.agents/servers/savemyliver.json`）使用。先按游戏阅读精简 L1 索引 `game_packs/<game>/index.md`，需要具体排障细节时再按指针阅读 `game_packs/<game>/knowledge.md`。

1. 调用 `game_targets` 核对在线目标与本机映射（`configured_targets`，来自 `local/profile.yaml`）：若目标载体离线且 `launch_task_configured` 为 `true`，先调用 `game_launch(carrier="yomori" | "rustdesk" | "all")` 在主桌面拉起载体并等待上线。星铁、绝区零、终末地使用用户在 Yomori 中配置的通道名（不预设固定名称）；鸣潮使用本机 RustDeskMCP（`"rustdesk:<设备ID>"`）。不要猜测通道名，也不要把两个通道或设备的目标混用。
2. 检索已有活动包：调用 `event_context(event_id)`（自动附带对应游戏的 L1 `game_index`、状态图摘要、模板与精简反思）或运行 `uv run savemyliver index` 与 `uv run savemyliver search`。
3. 若活动包已具备 `graph.yaml`，直接调用 `event_run(event_id, target)`（若已在 `local/profile.yaml` 配置该游戏目标，可省略 `target` 自动解析）启动本地高速状态图与微技能算子：
   - 返回 `status="completed"` 时，检查附带的结算画面确认目标达成；
   - 返回 `status="handoff"` 时，查看返回的现场画面（`frame_id`）、卡住节点（`stuck_after_node`）、`last_frame_diff`（如有）与自动召回的 `relevant_reflections`，用 `game_act` 现场解围并按 `savemyliver-skill-author` 增量修补脚本后继续运行。
4. 若是全新活动，先用 `game_observe` 获取整帧定位，检查局部按钮时改传 `xywh` ROI 以压缩上下文；每次 `game_act` 后同时核对新图与 `frame_diff`（若 `likely_no_effect=true` 或返回 `advisory` 告警，立即停止盲目重试并排查焦点、`hold_ms` 或坐标），边探索边提取静态模板并尽早下沉为 `graph.yaml`。
5. 停止条件：窗口或分辨率变化、连续无像素变化且原因不明、目标不确定或用户接管时调用 `game_stop`，不要盲目重复点击。
