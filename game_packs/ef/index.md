# EF L1 索引（≤30 行，仅存在性指针与高风险反直觉避坑）

- 载体与路由：SaveMyLiver MCP → 用户在 `local/profile.yaml` 绑定的 Yomori 通道；统一协议见[多游戏 MCP 标准](../../docs/operations/game-mcp.md)。
- OK-EF 日常奖励（`DailyRewardTask` ≠ 聚合 `DailyTask`，按类名动态解析任务号）→ [终末地知识页](knowledge.md)。
- 副会话部署与版本记录（`tools/ok-ef-gamer.cmd --check`）→ [在 Yomori 通道运行 OK-EF](../../third_party/README.md#在-yomori-通道运行-ok-ef)。
- 视频关键帧超时断流 → 切换软件解码/渲染，恢复后以新画面确认状态，不凭旧帧重启游戏。
- 硬约束：聚合日常 `-t 1` 启用前须单独核验子任务配置；版本变动后重新核验。
