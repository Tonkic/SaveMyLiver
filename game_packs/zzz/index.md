# ZZZ L1 索引（≤30 行，仅存在性指针与高风险反直觉避坑）

- 载体与路由：SaveMyLiver MCP → 用户在 `local/profile.yaml` 绑定的 Yomori 通道；统一协议见[多游戏 MCP 标准](../../docs/operations/game-mcp.md)。
- 一条龙日常（`tools/onedragon-gamer.cmd`）与避坑 → [绝区零知识页](knowledge.md)。
- 帧卡死/旧帧回放（Yomori 主控最小化会暂停解码）→ [主控最小化时停止输入](../../adapters/yomori/README.md#主控最小化时停止输入)。
- 战斗 HUD 锚点/快速支援/教学重弹 → [台前试镜](../../event_packs/zzz/stage-screening/SKILL.md)。
- 走格子离线求解与历史实测 → [赛博神医](../../event_packs/zzz/cyber-healer/SKILL.md)；拼图草稿 → [漂流画集](../../event_packs/zzz/drift-canvas/SKILL.md)。
- 硬约束：主控可失焦但禁最小化/托盘；单窗口禁同时运行一条龙与 SaveMyLiver 输入。
