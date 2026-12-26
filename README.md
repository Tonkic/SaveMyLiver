<p align="center">
  <img src="docs/assets/savemyliver-icon.png" width="144" alt="护肝酱 (SaveMyLiver)" />
</p>

<h1 align="center">护肝酱 (SaveMyLiver)</h1>

<p align="center">
  让你的 AI 帮你清游戏日常、打限时活动，并把跑通的流程沉淀成可分享的「活动包」。<br />
  使用支持本地 stdio MCP 的 AI 客户端接入。实机操作还要求客户端能把原生 MCP 图片交给模型。游戏在 Yomori 独立副会话中运行，不占用主桌面键鼠。
</p>

<p align="center">
  <a href="https://gitee.com/savemyliver/SaveMyLiver/releases">国内下载 (Gitee)</a> ·
  <a href="https://tonkic.github.io/SaveMyLiver/roadmap/">在线开发路线图</a> ·
  <a href="https://tonkic.github.io/SaveMyLiver/">社区活动目录</a> ·
  <a href="INSTALL.md">安装指南</a> ·
  <a href="docs/agent-quickstart.md">Agent 手册</a> ·
  <a href="docs/design.md">架构与边界</a>
</p>

## 30 秒上手

**Windows x64 无需安装 Rust、Python 或 Git**，两种方式任选其一：

### 方式一：一句话发给你的 AI / CLI 自动安装（推荐）

把下面这段话**点击右上角一键复制**，发给能操作本机的 AI（Antigravity、Claude Code、Codex、Cursor、Pi 等）：

```text
帮我从 https://gitee.com/savemyliver/SaveMyLiver/releases 下载安装最新 Windows x64 版护肝酱（SaveMyLiver-Setup.exe，核验 SHA-256），自动接入你当前的 MCP 配置；如果本机还没有 Yomori，一并从 https://gitee.com/AITNR/Yomori/releases 下载安装。遇到 UAC 授权或需要我登录时提醒我，装完后运行 savemyliver.exe demo 做离线检查，不进游戏。
```

### 方式二：手动下载安装包

1. 前往 [Gitee 发行版](https://gitee.com/savemyliver/SaveMyLiver/releases)（国内直连）下载 `SaveMyLiver-Setup.exe` 并核对 SHA-256，双击按向导安装即可（内置自动测速可选安装 Yomori）。
2. 安装结束会自动探测并注册本机已安装的 **Pi / Cursor / Claude Code / Antigravity** MCP 配置；其他客户端（Claude Desktop、Codex CLI、Windsurf、VS Code 等）运行 `.\savemyliver.exe mcp-config all` 复制对应片段，或参考 [安装指南](INSTALL.md)。
3. 重启 AI 客户端，让它重新加载 SML MCP 服务。需要授权 Agent 直接发送键鼠输入时，在护肝酱的设置中开启 **完全访问模式（免审批）**；此设置不替代下方验收。

### 配置第一个每日任务

打开管理器，选择 **首页 → 一键配置每日任务**。先选游戏，再按提示[准备游戏分身](INSTALL.md#从首页准备游戏分身)。可以先选多个游戏，逐个核对方案。如果只想找限时活动，选择 **探索限时活动**。

Yomori 在线时可搜索脚本目录，按方案说明比较执行范围。下载达到 100% 不代表安装成功。看到 **核对安装并继续** 时，请核对原分身和项目。连续 3 次查不到状态时，自动检查会暂停；恢复连接后选择 **立即检查**。失败、取消或结果不明时，先[核对原操作](INSTALL.md#试跑每日任务)，不要重复下载。

首页引导是当前源码功能，安装版联调尚待验证。管理器的本机配置不要求先接入 AI 客户端。使用 Agent 操作游戏时，仍需完成下面的画面验收。

### 确认真正收到游戏画面

1. 在当前 AI 会话中，用宿主直接提供的 `game_targets` 核对副会话通道、游戏窗口和客户区尺寸。
2. 对同一窗口调用 `game_view`。确认返回 `transport: "d3d11"`，且模型实际收到原生 MCP `image`。工具列表、JSON 元数据和离线演示都不能证明图片已经送达。
   如果提示 `D3D11_SOURCE_NOT_READY`，请让 Yomori 中对应通道的预览保持可见，确认有画面后再调用 `game_view`。不要重复启动每日任务。
3. 如果缺少工具、目标不明确或收不到图片，停止实机操作。按[安装指南](INSTALL.md#在-pi-desktop-中加载项目工具)检查接入，修复后在当前宿主重新验收。不要通过 CLI、脚本、浏览器、文件或直连 Yomori 代替。

### 选择软件更新通道

在 **设置 → 软件更新** 选择正式版（默认）或跟随主线的测试版。支持自动重启的默认目录安装版会在后台下载和校验更新。保持管理器运行，空闲时它会自动安装并重新打开；也可以在更新就绪后选择 **立即更新并重启**。移开鼠标或切换窗口焦点不会单独推迟更新。两种方式都要确认任务和输入已释放，不重启电脑。[查看更新条件、回滚和旧版本处理方式](INSTALL.md#选择更新通道)。

从独立桌宠打开管理器时，只能手动检查版本。发现更新后，请打开普通管理器下载和安装。

从 `v0.1.2` 或更早的正式版升级到 `v0.1.3` 时，请先结束任务并退出护肝酱和正在使用它的 AI 客户端，再手动运行新版安装程序。

推送到 `main` 或自动合并后，主线构建会生成 `0.1.3.dev1`、`0.1.3.dev2` 这样的测试版编号，不改正式版本号。同一正式版下，序号越大，主线提交越新。发布下一正式版后，序号从 `dev1` 重新开始。测试包通过检查并同步到下载站后，管理器才能获取更新。

## 一句话怎么用

装好后不用记工具名，像跟朋友说话一样直接提需求就行：

- **直接做任务**：「帮我打开《崩坏：星穹铁道》，找一个活动任务做完」
- **搭建或调整每日**：「检查我的每日配置。缺脚本就列出下载计划，已有任务只告诉我哪里要改，先别执行。」[每日更新](docs/agent-quickstart.md#搭建或更新每日任务)使用同一个 `daily_update` 入口，从 `status` 开始，需要时用 `help` 离线查参数。配置不启动游戏。需要包含该工具的版本，主控写入尚待实机验证。
- **清日常**：「帮我把今天《绝区零》和《鸣潮》的日常清完，完成后汇报结果」
- **探新活动并打包**：「看看《绝区零》当前限时活动，有现成活动包就直接跑，没有就边看边打，跑通后做成活动包」
- **跳过剧情**：「跳过当前这段崩铁剧情，遇到选择时停下。」Agent 按游戏选择[剧情跳过脚本](docs/plugins.md#按游戏跳过剧情)，先演练再执行。绝区零的直接跳过和菜单跳过共用一个脚本。
- **浏览社区**：按游戏查找活动。一个活动只列一个主包，例如「启幕编演：骑士初临」可从第一关或第二关的空编队页开始。
- **查看整机占用和各通道任务**：打开管理器的 **运行监控**。顶部三个独立圆环从左到右显示内存、CPU 和专用显存占用率，无需连接 Yomori。CPU 需要两次采样。“显存 · 部分”表示只统计了能同时读到用量和容量的适配器。将鼠标悬停在显存圆环上，可查看统计范围、显卡名称和已用量 / 总容量。“—”表示暂无可靠读数，不是 0%。下方按就绪通道列出当前任务，主控上报进度或耗时时一并显示。看到“任务待确认”时，先核对原通道的任务状态。选择“…”查看窗口和日常清单。
- **减少活动往返**：常驻 MCP 可用一次 `game_observe` 获取通道状态、截图和双帧文字定位。用 `game_navigate` 在本地接近路标，用 `activity_metrics` [查看耗时、调用量和 Token 覆盖情况](docs/evidence-memory.md#比较活动开销)。这些源码变更尚待新版实机验证。
- **主动发现脚本能力**：不用先告诉 Agent 脚本名。每轮游戏先按游戏和通道[查本机技能目录](docs/agent-quickstart.md#主动发现本机脚本能力)，优先复用已审阅、已授权的任务。例如只需自动战斗时，不启动整套日常。[运行日志](docs/evidence-memory.md#查看本机执行记录)由本机程序写入，不调用模型，默认不附加到工具响应。需要包含这些功能的版本，尚待实机验证。
- **保留活动截图**：授权后，用 `game_keyframe` 保存关键识别、操作前后和成功结算的[本机图片](docs/evidence-memory.md#保留活动关键帧)。此功能需包含该工具的版本，尚待实机验证。
- **[复盘自己的探索](docs/exploration.md)**：明确授权后用 `exploration` 关联本轮操作和安全区域特征，按停止点查证据。把已验证片段整理成隔离实验版，按摘要演练、单次试跑和比较，验证完成后生成待审候选。安装另行确认。不采集全局键鼠，不默认留图。实机试跑需要受支持的控制租约，尚未实机验收。
- **从操作记录生成脚本草稿**：用 `demonstration` [离线导入授权记录](docs/agent-quickstart.md#从操作记录生成活动图)，按时间线检查证据。缺少回执或稳定画面时只列出问题，不猜动作。需要来源先导出记录，不监听键鼠、不自动执行。
- **异常时再交接**：用 `script_patrol` 在本机分通道巡检脚本，发现异常、长时间无进展或任务结束时再复核。队列空闲不代表任务成功。同名任务的归属不明或启动未确认时，先核对原通道，不重复启动。查看[巡检与恢复步骤](docs/agent-quickstart.md#脚本巡检与恢复)。
- **离线试跑（不进游戏）**：「用当前目录的 `savemyliver.exe` 跑一遍 `demo`，确认离线示例能运行」

> 首次游戏登录、系统管理员授权（UAC）和未知敏感弹窗仍由你本人确认；护肝酱不读取账号密码，也不会接管你的主桌面键鼠。

## 工作原理

- **已知流程走快系统（Rust 本地跑）**：已经跑通的活动包与本机日常脚本直接在本地通过显存帧流识别并执行，响应快、几乎不消耗模型额度。
- **新活动与意外弹窗走慢系统（AI 接管）**：遇到没见过的画面自动停下来释放输入，交给 AI 看图判断；跑通后可以沉淀成新的活动包，越多人用越省心。
- **输入后画面未确认时不重试**：如果活动、对准或导航已经发出输入，但显存流没能重新打开，先核对[已派发的动作](docs/evidence-memory.md#活动停止)，再看最新画面。
- **只分享流程，不分享隐私**：活动包是纯 JSON 数据（`.smlpack`），不含代码、账号、路径或权限；别人下载后只在自己电脑上核验并授权。

<p align="center">
  <img src="docs/assets/architecture.svg" width="100%" alt="护肝酱 (SaveMyLiver) 快慢双系统与副会话隔离架构图" />
</p>

想了解谁做决定、谁执行、什么时候停，先读[一页看懂护肝酱](docs/design.md#一页看懂护肝酱)。在[在线开发路线图](https://tonkic.github.io/SaveMyLiver/roadmap/)的 **业务规则** 中选择活动步骤，查看停止条件、实现和测试。要逐跳检查模块间的引用，打开 **源码依赖**。功能进度和前置条件见[路线图指南](docs/roadmap.md#先选对视图)。

## 文档索引

个人安装、配置或使用无需提交或提 PR。项目代码开发须交付到 GitHub：负责人 `Tonkic` 提交并推送到 `main`，其他贡献者通过 PR 交付。

| 想了解什么 | 文档 |
| --- | --- |
| 安装、升级、卸载、多宿主 MCP 配置与便携包用法 | [安装指南 (INSTALL.md)](INSTALL.md) |
| 全部 MCP 工具参数、显存/OCR 观察、脚本交接与访问模式 | [Agent 接入与工具手册](docs/agent-quickstart.md) |
| 识别规则、双帧确认、快慢双系统与安全边界 | [架构与执行边界](docs/design.md) |
| 修改源码、检查依赖、推送主线或提交 PR | [编码 Agent 开发指南（源码仓库）](docs/development.md) |
| 活动包插件、社区目录订阅、AI 修复与投稿（PR / `savemyliver@163.com`） | [插件、社区与修复](docs/plugins.md) |
| 运行记录、排障与未决状态恢复 | [证据与恢复](docs/evidence-memory.md) |
| 查看功能进度、前置条件、业务规则和源码依赖，或在本机归档提示词 | [在线开发路线图](https://tonkic.github.io/SaveMyLiver/roadmap/) · [本机使用指南](docs/roadmap.md) |

## 开源与致谢

- 源码与发布：GitHub 为上游仓库，[Gitee 镜像](https://gitee.com/savemyliver/SaveMyLiver/releases) 随正式版自动同步代码与 Windows 安装包；社区活动包列表托管在 [社区活动目录](https://tonkic.github.io/SaveMyLiver/)。
- 致谢：感谢 [Yomori](https://gitee.com/AITNR/Yomori) 提供独立副会话与共享显存能力，以及开源游戏工具社区的持续贡献。
- 许可证：原创代码与文档采用 [PolyForm Noncommercial 1.0.0](LICENSE)。
