---
name: savemyliver-skill-author
description: Create, evolve, and validate SaveMyLiver event packages (graph.yaml + skills/*.py + templates + UID-masked reflections).
---

将探索经验沉淀为跨用户可复用、可进化的活动包（契约见 `docs/design.md`、`src/savemyliver/catalog/manifest.py` 与 `src/savemyliver/orchestration/graph_runner.py`）。

1. **创建骨架**：运行 `uv run savemyliver new <game> <slug> --name "活动名"` 生成包含 `event.yaml`、`graph.yaml`、`skills/`、`templates/` 与 `references/rules.md` 的草稿包。
2. **提取抗闪烁静态模板**：用 `game_observe` 审阅局部区域后，调用 `template_save(..., in_pack=True, verify_static_ms=350)` 将模板直接存入 `event_packs/<game>/<slug>/templates/`；双帧静态检查会自动拦截包含流光、呼吸特效或倒计时的动态区域。用 `template_check` 确认模板在搜索区内唯一命中（`status="unique"`）。
3. **分层编写脚本**：
   - 外围导航、关卡进入、结算领奖与通用弹窗恢复写在声明式 `graph.yaml`（优先增量添加节点和 `next` / `candidates_always` 边，避免破坏已有主干）；
   - 限时手速、配菜、走格子等高频实时子玩法写在 `skills/<name>.py`，由节点 `action: {kind: skill, call: skills/<name>.py:<fn>}` 调用，在算子内通过 `ctx` 高速读帧与发键，遇到未知分支调用 `ctx.handoff("原因")` 退回 Agent。
4. **沉淀反思与脱敏样本**：遇到新弹窗、阵容差异或边界条件时，调用 `event_reflect` 记录因果经验（写入 `references/reflections.jsonl`），可选传入 `snapshot_frame_id` 自动抹除账号 UID 导出 `fixtures/*.png` 回归切片。
5. **校验与验证**：运行 `uv run savemyliver validate event_packs/<game>/<slug>`、`uv run savemyliver index`、`uv run pytest` 与 `uv run ruff check .`，实机调 `event_run` 复核闭环。
