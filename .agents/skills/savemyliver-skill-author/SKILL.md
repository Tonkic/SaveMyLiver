---
name: savemyliver-skill-author
description: Create, evolve, and validate SaveMyLiver event packages (graph.yaml + skills/*.py + templates + UID-masked reflections).
---

将探索经验沉淀为跨用户可复用、可进化的活动包（契约见 `docs/design.md`、`src/savemyliver/catalog/manifest.py`、`src/savemyliver/catalog/audit.py` 与 `src/savemyliver/orchestration/graph_runner.py`）。

1. **创建骨架**：运行 `uv run savemyliver new <game> <slug> --name "活动名"` 生成包含 `event.yaml`、`graph.yaml`（默认带 `max_unchanged_actions: 3` 防空点守卫）、`skills/`、`templates/` 与 `references/rules.md` 的草稿包。
2. **提取抗闪烁静态模板**：用 `game_observe` 审阅局部区域后，调用 `template_save(..., in_pack=True, verify_static_ms=350)` 将模板直接存入 `event_packs/<game>/<slug>/templates/`；双帧静态检查会自动拦截包含流光、呼吸特效或倒计时的动态区域，同时拦截标准 UID 角落并剥离私密设备字段。用 `template_check` 确认模板在搜索区内唯一命中（`status="unique"`）。
3. **分层编写脚本**：
   - 外围导航、关卡进入、结算领奖与通用弹窗恢复写在声明式 `graph.yaml`（优先增量添加节点和 `next` / `candidates_always` 边，按需配置 `max_unchanged_actions` 防止按钮无响应死循环）；
   - 限时手速、配菜、走格子等高频实时子玩法写在 `skills/<name>.py`，由节点 `action: {kind: skill, call: skills/<name>.py:<fn>}` 调用，在算子内通过 `ctx` 高速读帧与发键，遇到未知分支调用 `ctx.handoff("原因")` 退回 Agent。
4. **提纯反思与脱敏样本（越写越短）**：
   - 从未来在某个 `node` 触发 `handoff` 时的现场视角反向倒推最小排障缺口，只将**跨用户可复用的不变量/规则/弹窗恢复**写入 `references/reflections.jsonl`，单次通关战报或调参流水账放进 `references/evidence.md`；
   - 更新同类反思时传入 `event_reflect(..., supersedes_id="<旧条目id>")`（支持逗号分隔多个 ID）就地合并压缩，避免重复堆叠稀释召回；可选传入 `snapshot_frame_id` 自动抹除账号 UID 导出 `fixtures/*.png` 回归切片。
5. **高分/限时玩法预算化调优循环（可选）**：对存在分数或时间门槛的挑战活动，设定明确的试跑局数或时间预算，按“实机 `event_run` → 审阅结算/失败帧与日志诊断瓶颈 → 针对性调整策略或参数 → 复跑对比指标”交替推进；达标或耗尽预算即收口，不陷入无假设重复试跑。
6. **离线交付审计与实机复核**：运行 `uv run savemyliver validate event_packs/<game>/<slug>`、`uv run savemyliver audit <event_id>`（离线校验状态图可达性、技能加载、模板隐私与对抗空帧零误报，输出 `PASS` / `PARTIAL` / `FAIL`；离线通过不授予 `verified`）、`uv run savemyliver index`、`uv run pytest` 与 `uv run ruff check .`，再实机调用 `event_run` 做重进关卡复核。
