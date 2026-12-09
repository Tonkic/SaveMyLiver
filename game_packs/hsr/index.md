# HSR L1 索引（≤30 行，仅存在性指针与高风险反直觉避坑）

- 载体与路由：SaveMyLiver MCP → 用户在 `local/profile.yaml` 绑定的 Yomori 通道；统一协议见[多游戏 MCP 标准](../../docs/operations/game-mcp.md)。
- 快捷键/菜单入口/返回键 → [星铁 UI 速查](ui-guide.md)（来源与核验见[UI 参考](ui-reference.md)）。
- SRA 每日与只读探测（CLI 默认 `5000`，SRA 2.25+ 默认 `5073`）→ [星铁知识页](knowledge.md#yomori-每日链路)。
- 货币战争独立后端（`cwagent` `8770/mcp`，启用前须确认 SRA 已退出）→ [星铁知识页](knowledge.md#货币战争专用-mcpcwagent)。
- 已有活动包参考（配菜/手速/Unity 按钮 `hold_ms>=75ms`）→ [欢闹厨房](../../event_packs/hsr/ruffy-kitchen/SKILL.md)。
- 硬约束：单窗口仅保留一个输入后端；截图尺寸可能异于桌面，禁止假定 720p=桌面坐标。
