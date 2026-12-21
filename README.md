# SaveMyLiver · 通用游戏 Agent 框架

SaveMyLiver 将现有 Agent 接入用户自己的游戏窗口。Agent 负责理解目标，Rust 运行时负责校验活动包、识别画面和控制执行，Yomori 负责独立副会话。**共享活动流程，不共享机器配置和操作权限。**

[安装指南](INSTALL.md) · [交互架构图](ideas/index.html) · [Agent 接入](docs/agent-quickstart.md) · [执行边界](docs/design.md) · [证据与恢复](docs/evidence-memory.md)

## 需求分析

护肝酱想解决的是两类重复劳动：每天都要跑一遍的日常任务，以及每次限时活动开放后都要重新摸索的流程。

- **已有的日常脚本还要重写吗？** 不用。保留在 Yomori 中配置好的任务，让 Agent 先预检任务列表。你核对顺序、资源消耗和结束方式后，护肝酱通过兼容主控的条件队列提交本机已审阅的任务。
- **流程中断，必须从头开始吗？** 不必。[快慢交接](docs/plugins.md)默认开启。已连接的 Agent 可以根据现场和最近动作修订入口，先只读演练，再由你启用和重新授权。输入结果不明时停止，不重放已发送的操作。
- **新活动没有脚本，怎么办？** 让 Agent 根据目标和画面编写活动包。已知步骤由 Rust 在本机识别和执行，不必每一步都把截图发给模型。遇到未知画面就停下，交给 Agent 或玩家判断。
- **不同活动里的相同步骤，能不能只写一次？** 可以。把重复流程做成独立活动包，其他包按名称和摘要调用。分享时只带流程，不带账号、程序路径、通道绑定或操作权限。

活动包跑通多少就可以分享多少。只完成已解锁的关卡，或拿到主要奖励后决定收尾，都可以直接上传。说明已覆盖的范围和停止点即可，后续再按需补充。

## Quickstart

Windows 桌面版默认以管理员身份启动，以便打开需要提升权限的 Yomori。双击程序或运行 `gui`、`pet` 时，请在用户账户控制提示中选择“是”。取消授权会退出本次启动。MCP 和其他命令行操作不会主动请求提权。

**Windows x64 无需安装 Rust、Cargo 或 Python。** 本地构建可直接双击单文件 `SaveMyLiver-Setup.exe` 运行 Windows 标准安装向导（基于 Inno Setup，支持自定义目录、创建桌面「护肝酱」与开始菜单「护肝酱 SaveMyLiver」快捷方式、原生卸载器及自动测速选择 Gitee / GitHub 更快线路下载固定版本 Yomori 绿色版并核验 SHA-256，已有目录不覆盖）。从发布页下载时先核对对应 `.sha256`；若选择安装 ZIP，请完整解压再运行其中的 EXE。仅使用便携包时解压后运行 `savemyliver.exe`。

管理器默认打开“运行监控”，每 5 秒在后台刷新。刷新时仍可操作，状态不变时卡片保持原样。通道卡显示当前任务或前台应用。选择“…”查看通道编号、分辨率、窗口和已启用的日常。用底栏图标切换页面，悬停查看名称。

已结束的演练和实机记录默认折叠。展开可查看耗时和更新时间。运行中和异常记录直接显示。选择“停止本次活动”不会关闭游戏或取消日常队列。可修复的中断可交给 AI 生成副本，先只读复验，再决定是否启用。

在监控页启动 Yomori、连接通道或管理日常。连接不会读取或修改主控凭据，也不会批准输入。在“设置”中浏览脚本库、查看游戏资料或配置 AI 客户端。安装并绑定 Yomori 脚本需要完全访问模式。

首次试用请选择“设置 → 辅助脚本 → 离线示例”。随包示例不占用活动列表。也可以请 AI 整理本机活动名称，不必逐个管理脚本。

支持本地 stdio MCP 的 AI 客户端可以共用 `savemyliver.exe mcp`，不需要各自接入 Yomori。直接看图还需要客户端把 MCP 图片传给支持图片的模型。使用 PI-Desktop 时，请按[项目服务说明](INSTALL.md#在-pi-desktop-中加载项目工具)打开程序目录。PI CLI 使用 `exposure: "direct"`；旧配置请参阅[修复 PI 中缺失的工具](INSTALL.md#修复-pi-中缺失的工具)。

运行 `.\savemyliver.exe mcp-config all` 查看各客户端配置片段；运行 `.\savemyliver.exe install` 自动探测并注册已安装的宿主，或用 `install <pi|cursor|claude|antigravity|路径.json>` 指定配置文件；用 `.\savemyliver.exe setup <项目目录>` 生成通用 `.mcp.json`。只想使用管理器时运行 `.\savemyliver.exe gui`。只有源码时，先按[安装指南](INSTALL.md)构建。

一个活动包就是一个插件。支持导入旧的 `graph.json`，也可以把根图和固定版本的依赖一起导出为可编辑的 `.smlpack`，并可通过桌面端“获取官方社区目录”或 `.\savemyliver.exe plugin community` 拉取社区活动包、通过 PR 或 `savemyliver@163.com` 投稿上架。参见[插件、社区目录与修复](docs/plugins.md)。

### 一句话使用（OnePrompt）

在解压目录中打开能操作本机的 Agent，发送下面这段话：

> 请用当前目录的 savemyliver.exe 运行 demo、列出插件并回放 examples/reuse.json。检查是否出现两次 walkthrough::lobby。不要启动游戏、提交任务或发送键鼠输入。

### 自己运行离线演示

在解压目录打开 PowerShell。离线演示不需要游戏、Yomori 或模型账号。

```powershell
.\savemyliver.exe demo
.\savemyliver.exe call event_catalog
.\savemyliver.exe tools
```

第一条命令用合成识别结果回放[示例活动包](event_packs/walkthrough/graph.json)。看到 `mode: simulation` 和 `reason: confirmed`，说明离线流程已走到终点，不代表游戏任务已完成。后两条命令分别列出活动包及其摘要、可用工具及其参数。

在 PowerShell 中运行[复用示例](event_packs/reuse/graph.json)：

```powershell
Get-Content -Raw examples/reuse.json | .\savemyliver.exe call event_run -
```

输出的 `trace` 中应出现两次 `walkthrough::lobby`，表示同一模块被调用了两次。

### 接入本机

活动包只能描述状态、识别区域和有限动作，不能携带代码、外部地址或凭据。实机执行前，在本机登记目标并审阅包摘要。换机器不继承授权。

Windows 默认（`transport: "auto"`）优先使用 Yomori 的 D3D11 零拷贝共享显存帧流（不可用时自动回退 PNG 截图），覆盖活动执行、单/多区域批量 `game_observe`（`regions`）以及给 Agent 看图的 `game_view`（显存读回后在本机快速缩放和压缩 PNG）；活动执行同时按当前步骤的候选节点动态缩减显存拷贝 ROI。左键和功能键在按下确认后保持 60 毫秒再松开。双帧复核和松开后的观察不加固定延时。识别在本机完成，正常观察只返回区域摘要和计时，不向 Agent 传图。

运行 `.\savemyliver.exe doctor` 检查主控（同时兼容旧版租约协议与新版 Yomori 10 工具协议），未启动 Yomori 时可用 `yomori_launch`（或 `.\savemyliver.exe yomori-launch`）从标准安装目录拉起主控。每日任务的配置、脚本安装与队列调度统一保存在 Yomori 中；需要在活动流程中调用本机已有脚本（如日常或自动战斗）时，可用 `script_tasks` 只读枚举任务并用 `script_run` 进行单输入源安全交接（支持超时自动停止与只读显存双帧 `stop_watch` 视觉结束检测），也可在 `full` 模式下通过 `yomori_tools` / `yomori_call` 透传操控 Yomori；护肝酱本身专注**声明式活动自动化与活动包社区**。窗口观察、录制、执行与输入工具均无需预先登记 `local/targets.json` 或填写 `adapter_luid`：可直接传 `channel`（通道名或 ID）和可选 `process_exe`（单通道时可省略），也可按需用 `game_windows` 枚举可见窗口或用 `game_target_save` 保存简化别名。首次使用先读[接入步骤](docs/agent-quickstart.md)。

需要先悬停的按钮可在点击节点设置 `preposition: true`。鼠标移到目标后，只有连续两帧仍匹配才会按下。只读演练不会移动鼠标。
配合 Yomori 窗口输入 v2，可同时设置 `preposition: true` 和 `atomic_click: true`，由代理核对落点并完成原位按放。能力不足时停止，不降级重试。旧图仍使用独立按放。

在“设置”中打开“完全访问模式”，或运行 `.\savemyliver.exe access-mode full`，即可将本机控制权放权给已接入的 Agent：跳过活动摘要批准与确认开关，并解锁 `yomori_call`（极薄透传调用 Yomori 任意 MCP 工具以操控每日任务与脚本队列）、`game_input`（通过副会话直接发送 click/move/drag/wheel/key/type/wait/raw，兼容新旧 Yomori 协议）、`game_target_save`/`remove`（可选窗口别名管理）、`plugin_save`/`promote`/`manage`（活动包插件安装与启用）及 `admin_state`（查看和清理本地 `STOP`/`pending` 标记）。默认使用 `standard`，恢复时运行 `.\savemyliver.exe access-mode standard`。所有输入仍只通过 Yomori 独立副会话发送，不回退主桌面全局键鼠，详见[访问模式](docs/agent-quickstart.md#sml-访问模式)。

用 `game_observe` 分别采样按钮和页面特有信息。可用 `anchors` 要求它们在同一帧全部命中，用 `mask` 排除 RGB 区域内的小块动画，或用 `white_text: true` 匹配白字轮廓。旧包无需修改；更改图后须重新审阅并批准摘要。

用 `game_analyze` 比较多帧识别结果，用 `event_record` 逐步生成待审活动图。`game_view` 支持变化过滤和自动标注。调试时可在 `event_watch` 或 `event_execute` 显式开启 `cache_frames:true`，通过同一 MCP 进程回看最近 8 帧。参见[接入指南](docs/agent-quickstart.md)。

如果文字或图标的位置不变，但背景动画使精确摘要不稳定，使用 `game_observe` 的 `template: true` 生成边缘模板。需要读出文字时，使用 `ocr_language: "zh-Hans-CN"`，白字可另加 `white_text: true`。OCR 只提供参考，不触发操作。模板和文字都可能暴露画面内容，请避开个人信息。

已知目标时，用 `click` 声明后继。护肝酱持续观察，不因旧页仍在而补点。只有在 `transition_ms` 限时内用两张新帧确认同一后继，才会继续。只想点击一次后交给 AI 查看时，用 `click_handoff`，它不确认进度。参见[识别区域与点击规则](docs/design.md)。

先用 `event_watch` 在真实窗口演练。它跟踪已知过场并调用模块，在首次输入前停止。[功能键交接示例](event_packs/tv-entry/graph.json)仅识别 1920 × 1080 下的 F4 标记，按一次后交接。该键可能打开调频页，不要把这个示例当作活动入口或领奖流程。

默认情况下，快系统遇到未知画面会先释放输入，再把现场摘要交给调用它的 Agent。慢系统可按需查看图片、生成修复候选并演练。程序不自行启动模型，不自动重放已执行动作。

## 开发与发行

运行 `cargo fmt --check`、`cargo clippy --locked --all-targets -- -D warnings` 和 `cargo test --locked`。运行时无需 Python。文档审阅与镜像维护脚本不参与游戏执行。参见[文档工作流](docs/documentation-workflow.md)。

Rust 版内置护肝酱的分层 2D 模型与表情，不需要单独下载素材，也不加载 Live2D Cubism 模型。旧安装器、投稿服务和旧活动格式不再随源码运行。[Gitee 历史发行版](https://gitee.com/savemyliver/SaveMyLiver/releases) 不代表这个开发版本已发布。

原创部分适用 [PolyForm Noncommercial 1.0.0](LICENSE)。
