# 文档导航

`docs/` 只保留项目级入口、架构、维护规范和全局工作流。活动规则、反思经验与截图切片归档在对应的 `event_packs/<game>/<event>/`；游戏级知识归档在对应 `game_packs/<game>/`。

## 新手与 AI Agent 上手

- [Windows 桌面预览安装](windows-desktop.md)：桌宠、通道绑定、每日队列确认和模拟验收。
- [窗口接入与验收](operations/yomori-cutover.md)和[共享帧接入计划](gpu-vision-integration-plan.md)：历史基准与实机验证边界。
- [普通用户投稿与网关部署](operations/community-contributions.md)：免账户投稿、预览确认与审核。
- [项目首页](../README.md)：产品介绍、安装入口与适用范围。
- [Agent 快速操作手册](agent-quickstart.md)：供 Codex、Claude Code、Antigravity、Pi 等直接读取执行的自动部署与运行指南（本机私有配置模板见 [`profile.example.yaml`](examples/profile.example.yaml)）。
- [按游戏选择活动 MCP 路线](operations/game-mcp.md)：四款游戏的载体分工、统一 MCP 工具入口与安全规则。

## 活动包与框架开发

- [开发与验证指南](developer-guide.md)：轻量开发环境、跨机器适配红线、活动包创建/离线审计与 PR 提交流程。
- [架构与执行边界](design.md)：模块职责、状态图快跑引擎、并发互斥、反思记忆与安全边界。
- [区域取帧与模板](operations/ui-templates.md)：防闪烁静态模板提取、随包共享与本地匹配。
- [证据、记忆与离线验证](evidence-memory.md)：本地证据、活动记忆和网格规则验证。
- [文档规范](documentation-standard.md) 与 [同步工作流](documentation-workflow.md)：文档编写标准与维护者自动审阅边界。

## 后端适配与维护者参考

- [Yomori 会话适配说明](../adapters/yomori/README.md)：Yomori 本机通道、内置 HTTP MCP 与可选双通道脚本清单。
- [本机鸣潮引擎](../adapters/okww-dualpc/README.md)；[退役路线历史证据](operations/rustdesk-mcp.md)仅供回看。
- [桌面小人与透明 HUD 伴侣](../adapters/hud-companion/README.md)：独立 Rust 分层 2D 动漫桌宠、Win11 亚克力真毛玻璃监控面板、原生硬件遥测与本地回环 MCP 服务。
- [工具索引](../tools/README.md) 与 [第三方源码清单](../third_party/README.md)：维护者源码包装脚本、上游版本与本地补丁说明（普通用户无需克隆 `third_party/`）。
- [星铁 UI 速查](../game_packs/hsr/ui-guide.md)：快捷键、菜单入口和返回操作；[来源与验证](../game_packs/hsr/ui-reference.md)单独维护。

运行 `uv run savemyliver policy` 可检查活动包的归属、L1 索引长度、必需文件和包内链接；运行 `uv run savemyliver audit --all` 可对所有活动包执行离线交付审计与对抗回归。
