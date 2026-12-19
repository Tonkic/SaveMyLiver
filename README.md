# SaveMyLiver · 通用游戏 Agent 框架

SaveMyLiver 将现有 Agent 接入用户自己的游戏窗口。Agent 负责理解目标，Rust 运行时负责校验活动包、识别画面和控制执行，Yomori 负责独立副会话。**共享活动流程，不共享机器配置和操作权限。**

[安装指南](INSTALL.md) · [交互架构图](ideas/index.html) · [Agent 接入](docs/agent-quickstart.md) · [执行边界](docs/design.md) · [证据与恢复](docs/evidence-memory.md)

## 需求分析

护肝酱想解决的是两类重复劳动：每天都要跑一遍的日常任务，以及每次限时活动开放后都要重新摸索的流程。

- **已有的日常脚本还要重写吗？** 不用。保留在 Yomori 中配置好的任务，让 Agent 先预检任务列表。你核对顺序、资源消耗和结束方式后，护肝酱通过兼容主控的条件队列提交本机已审阅的任务。
- **流程运行到一半中断，必须从头开始吗？** 不一定。开启[兼容模式](docs/plugins.md)后，运行时可以把部分识别异常和最近步骤交给已连接的 Agent。先核对当前画面，再审阅并只读演练修复候选。只有你启用并重新授权后，才可执行新版本。输入结果不明时停止，不重发已发送的操作。
- **新活动没有脚本，怎么办？** 让 Agent 根据目标和画面编写活动包。已知步骤由 Rust 在本机识别和执行，不必每一步都把截图发给模型。遇到未知画面就停下，交给 Agent 或玩家判断。
- **不同活动里的相同步骤，能不能只写一次？** 可以。把重复流程做成独立活动包，其他包按名称和摘要调用。分享时只带流程，不带账号、程序路径、通道绑定或操作权限。

活动包跑通多少就可以分享多少。只完成已解锁的关卡，或拿到主要奖励后决定收尾，都可以直接上传。说明已覆盖的范围和停止点即可，后续再按需补充。

## 快速开始

**Windows x64 便携包无需安装 Rust、Cargo 或 Python。** 解压整个目录后，双击 `savemyliver.exe`。在“插件库”中选择“离线示例”，确认结果显示 `confirmed`。要连接 PI，请按[接入步骤](docs/agent-quickstart.md)配置项目并重启宿主。只有源码时，先按[安装指南](INSTALL.md)构建。

一个活动包就是一个数据插件。你可以导入旧的 `graph.json`，也可以将根图和按摘要固定的依赖一起导出为 `.smlpack`，再解包编辑副本。安装或更新插件不会授予输入权限。参见[插件、社区目录与修复](docs/plugins.md)。

### 一句话使用（OnePrompt）

在解压目录中打开能操作本机的 Agent，发送下面这段话：

> 请用当前目录的 savemyliver.exe 运行 demo，再调用 event_catalog 列出活动包。将 examples/reuse.json 传给 event_run，检查轨迹是否出现两次 walkthrough::lobby。不要启动游戏、提交任务或发送键鼠输入。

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

Windows 默认使用 Yomori 的 D3D11 共享显存帧。运行时在本机识别画面。常规观察只返回区域摘要和计时；只有显式请求图片时，图片才会返回给调用方。

运行 `.\savemyliver.exe doctor` 检查主控。MCP 宿主以 `mcp` 为参数启动可执行文件。首次使用先读[接入步骤](docs/agent-quickstart.md)。本地日常任务由用户在主控中准备；没有条件队列时不回退到全局启动。

先用 `event_watch` 在真实窗口演练。它跟踪已知过场并调用模块，在首次输入前停止。实机执行仅支持受控左键和交接用的单个功能键。[功能键交接示例](event_packs/tv-entry/graph.json)匹配 1920 × 1080 下的一处 F4 标记区域，获授权执行时按一次 F4 后交接。该键可能打开调频页，但示例不验证下一页、活动开始或奖励到账。

兼容模式默认关闭。开启后，运行时会在安全关闭输入租约和帧流后，将符合条件的中断交给调用方。管理器不会自行启动模型，运行时也不会自动启用修复或重发输入。参见[恢复说明](docs/evidence-memory.md)。

## 开发与发行

运行 `cargo fmt --check`、`cargo clippy --locked --all-targets -- -D warnings` 和 `cargo test --locked`。运行时无需 Python。文档审阅与镜像维护脚本不参与游戏执行。参见[文档工作流](docs/documentation-workflow.md)。

本分支是 Rust 源码，旧桌宠、安装器、投稿服务和旧活动格式不再随源码运行。[Gitee 历史发行版](https://gitee.com/savemyliver/SaveMyLiver/releases) 不代表这个开发版本已发布。

原创部分适用 [PolyForm Noncommercial 1.0.0](LICENSE)。
