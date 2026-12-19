# SaveMyLiver · 通用游戏 Agent 框架

SaveMyLiver 将现有 Agent 接入用户自己的游戏窗口。Agent 负责理解目标，Rust 运行时负责校验活动包、识别画面和控制执行，Yomori 负责独立副会话。**共享活动流程，不共享机器配置和操作权限。**

[安装指南](INSTALL.md) · [交互架构图](ideas/index.html) · [Agent 接入](docs/agent-quickstart.md) · [执行边界](docs/design.md) · [证据与恢复](docs/evidence-memory.md)

活动包跑通多少就可以分享多少。只完成已解锁的关卡，或拿到主要奖励后决定收尾，都可以直接上传。说明已覆盖的范围和停止点即可，后续再按需补充。

## 先试一次离线回放

```sh
cargo run --locked -- demo
cargo run --locked -- call event_catalog
cargo run --locked -- tools
```

`demo` 使用合成识别结果，不读取游戏窗口。打开 [示例活动包](event_packs/walkthrough/graph.json) 查看状态图。包只能描述状态、识别区域和有限动作，不允许携带代码、外部地址、程序路径、通道或凭据。每位用户单独登记目标并审阅包摘要。换机器不继承授权。

要复用一段流程，可用 `call` 按包名和摘要调用另一个活动包。[复用示例](event_packs/reuse/graph.json)连续调用两次同一个模块。在 PowerShell 中运行 `Get-Content -Raw examples/reuse.json | cargo run --locked -- call event_run -` 查看轨迹。

## 接入本机

Windows 默认使用 Yomori 的 D3D11 共享显存帧。运行时连续读取新帧，双帧之间和点击后都不固定延时。识别在本机完成，正常观察只返回区域摘要和计时，不向 Agent 传图。

在可信源码目录运行 `cargo run --locked -- doctor` 检查主控。使用 `cargo run --locked -- mcp` 启动 stdio 服务。首次使用先读[接入步骤](docs/agent-quickstart.md)。本地任务必须由用户在主控中准备；没有条件队列时不回退到全局启动。窗口执行仅支持双帧精确区域匹配和受控左键点击，不是对任意游戏的兼容承诺。

先用 `event_watch` 在真实窗口演练。它能跟踪已知过场并调用模块，遇到第一个点击就返回候选落点，不发送输入。[入口示例](event_packs/tv-entry/graph.json)只覆盖 1920 × 1080 下 F4 电视图标的识别与单击交接。已实测点击前识别，尚未确认跳转。请勿将入口识别当作活动完成。

## 开发与发行

运行 `cargo fmt --check`、`cargo clippy --locked --all-targets -- -D warnings` 和 `cargo test --locked`。运行时无需 Python。文档审阅与镜像维护脚本不参与游戏执行。参见[文档工作流](docs/documentation-workflow.md)。

本分支是 Rust 源码，旧桌宠、安装器、投稿服务和旧活动格式不再随源码运行。[Gitee 历史发行版](https://gitee.com/savemyliver/SaveMyLiver/releases) 不代表这个开发版本已发布。

原创部分适用 [PolyForm Noncommercial 1.0.0](LICENSE)。
