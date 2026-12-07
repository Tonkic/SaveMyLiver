---
description: 剧场版绒绒号：欢闹厨房
name: ruffy-kitchen
---

## 使用状态图与微技能运行

1. 在活动页打开「剧场版绒绒号：欢闹厨房」，先核对当前话数、营业进度和店铺升级，再确认目标关卡。
2. 监督式实机使用你在 `local/profile.yaml` 中为星铁配置并核验的 Yomori 通道，确认 `1920×1080` 分辨率、窗口身份和最新 `frame_id`。通过 SaveMyLiver MCP 调用 `event_context(event_id="hsr.ruffy-kitchen")` 读取包摘要与反思记忆，再执行 `event_run(event_id="hsr.ruffy-kitchen")`（或显式传入 `target="<你的星铁通道>"`）驱动 `graph.yaml` 外层状态图与 `skills/kitchen.py:run_service_round` 高频营业技能。
3. 遇到新关卡选关卡片、剧情对话或「解锁新漫画」提交页时，`event_run` 会自动停机交接回上层 Agent；先用 `game_observe` 复核现场，再按[规则和操作顺序](references/rules.md)处理，并将新的边界经验通过 `event_reflect` 写入 `references/reflections.jsonl`。
4. 只以游戏结算页「挑战成功」及达标营业额认定单关完成，随后核对主页营业进度、漫画与奖励。历史截图、日志及失败样本在 `runs/` 原位保留，见[实机记录与证据索引](references/evidence.md)。

画面过期、身份变化、控制被接管或交付结果不明时停手，不重复未确认的动作。剧情只跳过明确写着「是否跳过当前段落对话」的当前段落。

状态：候选（`candidate`）。星铁 4.7.0 已通过 SaveMyLiver 状态图与微技能实机验证第 4 话 4-2 通关（`11,510/10,000`），并完成烤炉满级升级及第 4 话 4-3 Boss 战通关（`36,866/18,888`，含结局漫画绘制提交，已进入尾声剧情）；尾声剧情后最终交稿奖励领取及整项活动无人值守重放尚未验证。
