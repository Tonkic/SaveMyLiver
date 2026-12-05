# 护肝酱 (SaveMyLiver)

**护肝酱（SaveMyLiver）**是一个游戏 Agent 框架，目标是让 AI 帮你完成每日任务和限时活动。可在 AI Agent（Codex、Claude Code、Antigravity、Pi 等）中一键调用。

## 为什么做护肝酱？

**每日任务**

作为每天都要重复领奖、点菜单的玩家，\
我想要 AI 帮我完成每日任务，\
以便省下花在重复操作上的时间。

**限时活动**

作为遇到新活动却没有现成脚本可用的玩家，\
我想要 AI 根据游戏画面摸索玩法，帮我完成活动，\
以便少花一些时间在限时活动上。

## Quick Start

你不需要自己研究环境配置或记忆操作命令——直接把下面这段话发给你的 AI Agent（Codex、Claude Code、Antigravity、Pi 等），让 AI 自己阅读操作手册并为你配置和运行即可：

```text
请阅读 https://github.com/Tonkic/SaveMyLiver 仓库中的 docs/agent-quickstart.md，按手册自动部署护肝酱（SaveMyLiver）并接入 MCP，完成后告诉我当前可操作的游戏状态。
```

如果已经克隆到本地，也可以直接对当前目录里的 Agent 说：

```text
请阅读 docs/agent-quickstart.md，帮我完成初始化并准备运行游戏任务。
```

## 实现原理

固定和已知流程直接运行沉淀好的本地脚本，响应快且不消耗模型额度；遇到没有现成脚本的新活动或意外弹窗，AI 通过已授权的截图与操作工具观察游戏、尝试下一步，并把跑通的经验继续沉淀为可复用脚本，越多人使用就越通用。进阶接入与贡献说明见 [Agent 快速操作手册](docs/agent-quickstart.md)与[开发指南](docs/developer-guide.md)。

## 致谢

感谢 [StarRailAssistant](https://github.com/Shasnow/StarRailAssistant)、[绝区零一条龙](https://github.com/OneDragon-Anything/ZenlessZoneZero-OneDragon)、[OK-EF](https://github.com/AliceJump/ok-end-field) 和 [OKWW-DualPC](https://github.com/xueyuannnn/okww-dualpc) 的维护者提供游戏任务工具，也感谢 [Yomori](https://github.com/AITNR/Yomori) 和 [RustDeskMCP](docs/operations/rustdesk-mcp.md) 提供远程查看与操作能力。

## 许可证

护肝酱（SaveMyLiver）的原创代码和文档采用 [PolyForm Noncommercial License 1.0.0](LICENSE)，允许按其条款用于非商业目的，包括使用、修改和分发。第三方代码、工具和素材仍按[各自的许可证](third_party/README.md)使用。
