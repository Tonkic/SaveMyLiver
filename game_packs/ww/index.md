# WW L1 索引（≤30 行，仅存在性指针与高风险反直觉避坑）

- 载体与路由：本机 OKWW-DualPC + 本机 RustDeskMCP（`rustdesk:<设备ID>`），不使用 Yomori，不在远端部署任务引擎 → [多游戏 MCP 标准](../../docs/operations/game-mcp.md)。
- 单步观察与输入能力限制（拖拽/长按组合键需受监督 DualPC 控制器）→ [RustDeskMCP 操作指南](../../docs/operations/rustdesk-mcp.md)。
- 双机部署与 DXGI 预检（不要把本机「预览等待画面」标签误判为远端画面或断线）→ [OKWW-DualPC 指南](../../adapters/okww-dualpc/README.md) 与 [鸣潮知识页](knowledge.md)。
- 硬约束：所有读帧与输入走同一远端会话和窗口锁，禁回退本机桌面/前台 `SendInput`。
