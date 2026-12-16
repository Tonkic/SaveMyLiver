<p align="center">
  <img src="docs/assets/savemyliver-icon.png" width="168" alt="护肝酱 (SaveMyLiver) 图标" />
</p>

# 护肝酱 (SaveMyLiver)

**护肝酱（SaveMyLiver）**是一个游戏 Agent 框架，目标是让 AI 帮你完成每日任务和限时活动。可在 AI Agent（Codex、Claude Code、Antigravity、Pi 等）中一键调用。

## Windows 桌面预览

国内入口：[Gitee 安装指南](https://gitee.com/savemyliver/SaveMyLiver/blob/main/INSTALL.md) · [Gitee 发行版](https://gitee.com/savemyliver/SaveMyLiver/releases) · [版本清单](releases/windows-x64.json)。请以清单中已核验的下载源为准；仓库同步不代表附件已上线。

护肝酱可把你已有的 AI 接到本机活动引擎。托盘小人和实时面板显示当前步骤、需要接管的问题和最终结果，不用 AI 反复刷新。Yomori 仍负责游戏窗口与会话；桌面预览不包含游戏或第三方日常脚本。

**[安装 Windows x64 预览版](INSTALL.md)**：默认从 [Gitee 下载单个离线包](https://gitee.com/savemyliver/SaveMyLiver/releases/download/v0.1.0-preview.1/SaveMyLiver-v0.1.0-preview.1-offline-x64.zip)，无需注册或访问 GitHub。把下面一句话发给能操作本机的 AI：

> 请按 https://gitee.com/savemyliver/SaveMyLiver/raw/main/INSTALL.md 从 Gitee 安装护肝酱 Windows x64 v0.1.0-preview.1，接入 Pi、启动桌宠并一并检查 Yomori；已有就复用，缺失时优先用本地官方包，联网下载前问我，安装和权限由我确认，只做无输入演示。

标准安装通过 `-WithYomori` 调用上游可见向导，不把 Yomori 打进护肝酱 ZIP。无法访问 GitHub 时，可提前把官方 `Yomori-2.6.4-setup.exe` 放到用户的 `Downloads` 目录。只体验桌宠和模拟演示可跳过 Yomori。

[Windows 桌面指南](docs/windows-desktop.md)介绍 Pi 接入、修复和卸载。预览附原创轻量桌宠，暂不支持 Cubism 模型。[Windows 构建工作流](.github/workflows/windows-product.yml)生成测试产物，不会自动[发布镜像附件](docs/releases/domestic-publish.md)。

需要开发或运行源码，请转到 [Agent 快速操作手册](docs/agent-quickstart.md)和[开发指南](docs/developer-guide.md)。只连接 Yomori 可看图和单步操作，但不会获得护肝酱活动包执行器。实际游戏活动仍要通过对应版本、窗口和通道预检；演示不代表实机成功。
在任意工作目录运行 `savemyliver --version` 即可查看当前版本，无需启动游戏、连接后端或加载工作区。

如需测试 **Preview 2（OnePrompt）**，请先在 [Gitee 发行版](https://gitee.com/savemyliver/SaveMyLiver/releases)确认 `v0.1.0-preview.2` 和对应离线 ZIP 已上线，再按[单包说明](INSTALL.md#oneprompt)安装。该版本不包含 Yomori，旧主控或启用 UU 会话修正的部分主控可能只能预检。

## 一句话使用（OnePrompt）

新电脑先让 Agent 检查安装、通道、登录和脚本缺项，按提示逐步补齐。日常出现失败时可预览隔离建议，不自动修改任务开关、重跑、改变资源预算或把跳过的项目计为完成。

使用本分支构建的运行时并重启 Agent 后，可直接说：

- **安装配置**：「帮我配置护肝酱，核对我玩的四款游戏，复用现有脚本，缺的先给我看安装预览。」
- **日常**：「今天只清星铁和绝区零，结束后按游戏报告领奖证据和未完成项。」
- **活动**：「检查绝区零这个活动，先查已有包，没脚本就从入口探索，核对关卡和奖励后汇报。」

[首次配置和验收](docs/agent-quickstart.md#一句话任务开发版)需要可操作本机的 Agent。OnePrompt 工具从 Preview 2 起提供，不在 Preview 1 里。兼容的 Yomori 开启本机 MCP 和「允许控制」后，护肝酱默认接入条件队列，无需另开开关。计划获准后才执行。旧 Yomori 的日常队列只支持预检、查询和停止，不由护肝酱自动启动、改动或恢复任务；鸣潮专用工坊另行预检并由本人监督。首次登录、系统权限、下载确认和鸣潮监督运行仍须本人参与；活动是否开放以游戏实际画面为准。

## 实现原理

固定和已知流程直接运行沉淀好的本地脚本，响应快且不消耗模型额度；遇到没有现成脚本的新活动或意外弹窗，AI 通过已授权的截图与操作工具观察游戏、尝试下一步，并把跑通的经验继续沉淀为可复用脚本，越多人使用就越通用。进阶接入与贡献说明见 [Agent 快速操作手册](docs/agent-quickstart.md)与[开发指南](docs/developer-guide.md)。

## 向项目反馈或投稿

让自己的 AI 整理、检查并预览投稿。默认可[生成官方投稿邮件草稿](docs/operations/contribution-email.md)，确认收件地址和附件后用现有邮箱发送，无需 Git、GitHub 或 Gitee 账号。开发者仍可选择 Fork 和 PR；[自托管 HTTP 网关](docs/operations/community-contributions.md)是可选渠道，不是邮件投稿的前提。真实邮箱自动收件尚未开启。

GitHub 是上游，[Gitee](https://gitee.com/savemyliver/SaveMyLiver) 是同一仓库的国内镜像，不单独维护第二条主线。源码镜像仅随[维护者发布版本](docs/operations/gitee-mirror.md)推进，不跟随日常提交。活动包可在这个仓库独立构建、发行和更新。

## 致谢

感谢 [StarRailAssistant](https://github.com/Shasnow/StarRailAssistant)、[绝区零一条龙](https://github.com/OneDragon-Anything/ZenlessZoneZero-OneDragon)、[OK-EF](https://github.com/AliceJump/ok-end-field) 和 [OKWW-DualPC](https://github.com/xueyuannnn/okww-dualpc) 的维护者提供游戏任务工具，也感谢 [Yomori](https://github.com/AITNR/Yomori) 提供独立会话能力。

四款游戏共用 Yomori。活动先用 `event_context(detail="summary")` 检查就绪状态；[操作指南](docs/operations/game-mcp.md)介绍只读缩略图和按需返回终帧。

## 许可证

护肝酱（SaveMyLiver）的原创代码和文档采用 [PolyForm Noncommercial License 1.0.0](LICENSE)，允许按其条款用于非商业目的，包括使用、修改和分发。第三方代码、工具和素材仍按[各自的许可证](third_party/README.md)使用。

[Yomori 窗口 v2 验收](docs/operations/yomori-windows.md)：同名窗口选择、只读共享帧与可选 OpenCL 对照。视觉基准使用 `uv run --extra vision python benchmarks/yomori/vision.py --cpu-only`。

日常诊断、设置能力核验和实机领奖的区别见[游戏 MCP 操作指南](docs/operations/game-mcp.md)；首装成功不代表已完成游戏配置或领取奖励。
