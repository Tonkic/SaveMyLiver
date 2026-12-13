<p align="center">
  <img src="docs/assets/savemyliver-icon.png" width="168" alt="护肝酱 (SaveMyLiver) 图标" />
</p>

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

护肝酱支持**按需分层安装**，不必一次性搭完整开发环境：

- **极简版（推荐 · 零 Python 安装，适合日常任务 + AI 看画面单步打活动）**：
  1. 安装 [Yomori](https://github.com/AITNR/Yomori/releases/latest)（自包含安装包，内置运行时与会话代理，无需装 .NET / Python / Git）。
  2. 在 Yomori「任务编排 → 添加脚本」里直接下载或更新各游戏官方日常成品包（如绝区零一条龙、终末地 OK-EF、崩铁 SRA / 三月七等，无需手动克隆 `third_party/` 源码）。
  3. 在 Yomori「设置 → 开发者」开启「本机 MCP 控制服务」，将 `http://127.0.0.1:23100/mcp/` 接入你的 AI Agent，并按本仓库知识与手册使用。
- **完整版（需本地毫秒级快跑 `event_packs/` 限时活动包、提取抗闪烁模板或使用[鸣潮本机引擎](adapters/okww-dualpc/README.md)）**：
  直接把下面这段话发给你的 AI Agent（Codex、Claude Code、Antigravity、Pi 等），让 AI 自动完成轻量核心环境初始化（5 个核心包，不再强制安装 OpenCV）并接入统一 MCP：

```text
请阅读 https://github.com/Tonkic/SaveMyLiver 仓库中的 docs/agent-quickstart.md，按手册选择适合我的路线完成部署并接入 MCP，完成后告诉我当前可操作的游戏状态。
```

如果已经克隆到本地，也可以直接对当前目录里的 Agent 说：

```text
请阅读 docs/agent-quickstart.md，帮我完成初始化并准备运行游戏任务。
```

## 实现原理

固定和已知流程直接运行沉淀好的本地脚本，响应快且不消耗模型额度；遇到没有现成脚本的新活动或意外弹窗，AI 通过已授权的截图与操作工具观察游戏、尝试下一步，并把跑通的经验继续沉淀为可复用脚本，越多人使用就越通用。进阶接入与贡献说明见 [Agent 快速操作手册](docs/agent-quickstart.md)与[开发指南](docs/developer-guide.md)。

## 致谢

感谢 [StarRailAssistant](https://github.com/Shasnow/StarRailAssistant)、[绝区零一条龙](https://github.com/OneDragon-Anything/ZenlessZoneZero-OneDragon)、[OK-EF](https://github.com/AliceJump/ok-end-field) 和 [OKWW-DualPC](https://github.com/xueyuannnn/okww-dualpc) 的维护者提供游戏任务工具，也感谢 [Yomori](https://github.com/AITNR/Yomori) 提供独立会话能力。

四款游戏共用 Yomori。活动先用 `event_context(detail="summary")` 检查就绪状态；[操作指南](docs/operations/game-mcp.md)介绍只读缩略图和按需返回终帧。

## 许可证

护肝酱（SaveMyLiver）的原创代码和文档采用 [PolyForm Noncommercial License 1.0.0](LICENSE)，允许按其条款用于非商业目的，包括使用、修改和分发。第三方代码、工具和素材仍按[各自的许可证](third_party/README.md)使用。

[Yomori 窗口 v2 验收](docs/operations/yomori-windows.md)：同名窗口选择、只读共享帧与可选 OpenCL 对照。视觉基准使用 `uv run --extra vision python benchmarks/yomori/vision.py --cpu-only`。
