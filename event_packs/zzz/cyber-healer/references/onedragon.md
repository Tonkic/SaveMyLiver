# 历史原生执行流程归档（已退役，仅作参考）

> **已退役说明**：本文件记录绝区零 3.3.0 期间使用旧分身后端 `127.0.0.1:23002/mcp` 与开发脚本的执行流程。原 `docs/operations/child-session.md`、`tools/child_backend.py`、`tools/onedragon_step.py` 与 `tools/repair_grid.py` 均已随桌面分身退役移除，请勿直接执行下列历史命令；当前绝区零观察与单步操作请改用统一 SaveMyLiver MCP（`game_observe` / `game_act`）接入 Yomori 通道。

历史流程回顾：
- 当时通过独立隐藏会话运行游戏与原生 OneDragon 后端（`127.0.0.1:23002/mcp`），禁止使用主桌面 `23001` 后端或主桌面键鼠，也不复制账户配置。
- 先抓取并人工打开实机 PNG，确认当前关卡和棋盘与 `boards/` 中的对应文件一致。
- 在当前棋盘上使用 `savemyliver.knowledge.grid_route` 求解路线（单次最多 48 格 / 240 秒，不动态加载活动包 Python；每个按键 0.12 秒，每步重新检查状态），并持有同一活动窗口锁、停止其他外部控制者。
- 执行返回 `needs_visual_review` 后再次观察，由 Agent 确认实际成功；返回码不作为实机成功条件。发生失败则先观察新截图，再根据真实已走路线重建 `prefix`，不重复发送结果未知的按键。
- 本流程为历史开发试验记录，尚未接入通用 CLI replay 或 `verified` 晋升。输入超时后通信仍不可确认时，必须停止并接管检查。
