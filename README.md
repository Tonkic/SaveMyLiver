# SaveMyLiver · 通用游戏 Agent 框架

SaveMyLiver 将现有 Agent 接入用户自己的游戏窗口。Agent 负责理解目标，Rust 运行时负责校验活动包、识别画面和控制执行，Yomori 负责独立副会话。**共享活动流程，不共享机器配置和操作权限。**

[安装指南](INSTALL.md) · [交互架构图](ideas/index.html) · [Agent 接入](docs/agent-quickstart.md) · [执行边界](docs/design.md) · [证据与恢复](docs/evidence-memory.md)

## Quickstart

**使用 Windows x64 安装器或便携包无需安装 Rust、Cargo 或 Python。**

1. 从可信发布渠道获取安装产物，并在运行前核对对应的 `.sha256`。如果在本地打包，请使用 `dist` 中的产物。
2. 双击单文件 `SaveMyLiver-Setup.exe`。如果选择安装 ZIP，请完整解压，再双击其中的同名 EXE。安装器默认询问是否从官方发布页下载 Yomori 2.6.5 绿色版；你可以跳过，已有 Yomori 目录不会被覆盖。安装 Yomori 不会启动主控、连接副会话或授予输入权限。
3. 安装完成后，重启 PI 以加载已注册的 MCP 服务。升级前先退出 SaveMyLiver，并停止从安装目录启动的 MCP 服务。有关安装目录、非交互选项和卸载，请参见[安装指南](INSTALL.md)。

如果只想使用便携包，请完整解压后运行 `savemyliver.exe`。

活动运行或演练时，在监控页选择“停止本次”。此操作不会关闭游戏、取消日常队列或锁定下次运行。可修复的中断出现后，选择“让 AI 修复”生成活动副本，或将修复请求交给已接入的 AI。先只读复验，再决定是否启用。

在“设置 → Yomori”检查主控连接和就绪通道数。检查到已选择且已登记的唯一目标时，护肝酱会自动请求连接已有通道并复核；多个通道且目标不明确时，只需在护肝酱内点选“连接通道 N”，不用切换到 Yomori。连接不会读取凭据、修改配置、登记窗口或批准输入。在“设置 → 辅助脚本”按游戏查看界面和键位资料。资料仅供识别参考，不会触发输入。

首次试用请选择“设置 → 辅助脚本 → 离线示例”。随包示例不占用活动列表。也可以请 AI 整理本机活动名称，不必逐个管理脚本。

如果使用便携包，用 PI 打开解压后的 `SaveMyLiver` 文件夹即可使用随包的项目配置。要为当前用户注册服务，请在便携目录双击 `Install-PI.cmd`，然后重启 PI。只想使用管理器时，在程序目录运行 `.\savemyliver.exe gui`。只有源码时，先按[安装指南](INSTALL.md)构建。

一个活动包就是一个插件。支持导入旧的 `graph.json`，也可以把根图和固定版本的依赖一起导出为可编辑的 `.smlpack`。参见[插件、社区目录与修复](docs/plugins.md)。

### 一句话使用（OnePrompt）

在安装目录或便携包的解压目录中打开能操作本机的 Agent，发送下面这段话：

> 请用当前目录的 savemyliver.exe 运行 demo、列出插件并回放 examples/reuse.json。检查是否出现两次 walkthrough::lobby。不要启动游戏、提交任务或发送键鼠输入。

### 自己运行离线演示

在安装目录或便携包的解压目录打开 PowerShell。离线演示不需要游戏、Yomori 或模型账号。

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

Windows 默认使用 Yomori 的 D3D11 共享显存帧。左键和功能键在按下确认后保持 60 毫秒再松开。双帧复核和松开后的观察不加固定延时。识别在本机完成，正常观察只返回区域摘要和计时，不向 Agent 传图。

运行 `.\savemyliver.exe doctor` 检查主控，使用 `.\savemyliver.exe mcp` 启动 stdio 服务。首次使用先读[接入步骤](docs/agent-quickstart.md)。本地日常任务由用户在主控中准备，没有条件队列时不回退到全局启动。窗口执行支持精确区域识别、受控左键和单个功能键。

需要先悬停的按钮可在点击节点设置 `preposition: true`。鼠标移到目标后，只有连续两帧仍匹配才会按下。只读演练不会移动鼠标。
配合 Yomori 窗口输入 v2，可同时设置 `preposition: true` 和 `atomic_click: true`，由代理核对落点并完成原位按放。能力不足时停止，不降级重试。旧图仍使用独立按放。

用 `game_observe` 分别采样按钮和页面特有信息。可用 `anchors` 要求它们在同一帧全部命中，用 `mask` 排除 RGB 区域内的小块动画，或用 `white_text: true` 匹配白字轮廓。旧包无需修改；更改图后须重新审阅并批准摘要。

用 `game_analyze` 比较多帧识别结果，用 `event_record` 逐步生成待审活动图。`game_view` 支持变化过滤和自动标注。调试时可在 `event_watch` 或 `event_execute` 显式开启 `cache_frames:true`，通过同一 MCP 进程回看最近 8 帧。参见[接入指南](docs/agent-quickstart.md)。

如果文字或图标的位置不变，但背景动画使精确摘要不稳定，使用 `game_observe` 的 `template: true` 生成边缘模板。需要读出文字时，使用 `ocr_language: "zh-Hans-CN"`，白字可另加 `white_text: true`。OCR 只提供参考，不触发操作。模板和文字都可能暴露画面内容，请避开个人信息。

已知目标时，用 `click` 声明后继。护肝酱持续观察，不因旧页仍在而补点。只有在 `transition_ms` 限时内用两张新帧确认同一后继，才会继续。只想点击一次后交给 AI 查看时，用 `click_handoff`，它不确认进度。参见[识别区域与点击规则](docs/design.md)。

先用 `event_watch` 在真实窗口演练。它跟踪已知过场并调用模块，在首次输入前停止。[功能键交接示例](event_packs/tv-entry/graph.json)仅识别 1920 × 1080 下的 F4 标记，按一次后交接。该键可能打开调频页，不要把这个示例当作活动入口或领奖流程。

默认情况下，快系统遇到未知画面会先释放输入，再把现场摘要交给调用它的 Agent。慢系统可按需查看图片、生成修复候选并演练。程序不自行启动模型，不自动重放已执行动作。

## 开发与发行

运行 `cargo fmt --check`、`cargo clippy --locked --all-targets -- -D warnings` 和 `cargo test --locked`。`cargo run --locked -- demo` 默认运行 `savemyliver`，而不是安装启动器。运行时无需 Python。文档审阅与镜像维护脚本不参与游戏执行。参见[文档工作流](docs/documentation-workflow.md)。

Rust 版内置护肝酱的分层 2D 模型与表情，不需要单独下载素材，也不加载 Live2D Cubism 模型。旧安装器、投稿服务和旧活动格式不再随源码运行。[Gitee 历史发行版](https://gitee.com/savemyliver/SaveMyLiver/releases) 不代表这个开发版本已发布。

原创部分适用 [PolyForm Noncommercial 1.0.0](LICENSE)。
