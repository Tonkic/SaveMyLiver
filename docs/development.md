# 编码 Agent 开发指南

这份指南面向修改护肝酱源码、测试和工作流的开发者。要让 Agent 操作游戏，请看[接入与工具手册](agent-quickstart.md)。开发不需要连接游戏。仓库权限、实机边界和归档规则以 [AGENTS.md](../AGENTS.md) 为准。

## 接手项目时先读什么

1. 读[一页看懂护肝酱](design.md#一页看懂护肝酱)。先说清请求由谁接收、谁能执行、什么情况下要停，不必先读所有驱动实现。
2. 查[开发路线图](roadmap.md#先选对视图)，找到长期目标。用 **业务规则** 查判断和停止条件，用 **源码依赖** 追到引用位置。DAG 只表示前置能力，测试入口不代表验收通过。
3. 选下面最相关的一行，读实际入口、调用方、失败分支和对应测试。实现与文档不一致时，标出差异和证据，不把计划当成现有接口。

| 要改什么 | 从哪里读起 | 至少保留的行为 |
| --- | --- | --- |
| CLI、MCP、工具参数 | [入口](../src/main.rs) → [分派](../src/service.rs) `dispatch`、`invoke` | 校验失败不派发；回执未写完不能切换版本。 |
| 活动包与执行 | [活动图](../src/event.rs) → [模块校验](../src/modules.rs) → [窗口执行](../src/window.rs) | 包是纯数据，按摘要审阅。已派发但结果未知时保留证据，不补点。 |
| 观察、识别与导航 | [帧契约](../src/frames/contract.rs)、[帧源](../src/frames.rs)、[窗口执行](../src/window.rs) `reopen_after_input`、[识别](../src/recognition.rs)、[导航](../src/window/navigate.rs) | 观察不授权输入。帧源不选窗口；身份、尺寸、帧或释放状态不明时停止。 |
| 锚点与 OCR | [像素锚点](../src/anchors.rs) `validate_mask`、`anchor`， [文字行](../src/ocr_text.rs) `OcrLine::new`， [引擎选择](../src/recognition.rs) `recognize_ocr_with_engine` | 保留旧摘要、遮罩边界和文字坐标。离线分析不调用窗口执行器，ONNX 引擎不依赖上层识别代码。 |
| 脚本交接与巡检 | [脚本](../src/scripts.rs) → [队列判断](../src/scripts/queue_policy.rs) `observe_queue`、`can_recover`；[协议和日志](../src/scripts/patrol.rs) `sample` → [进展判断](../src/scripts/patrol/policy.rs) `Progress::observe` | 分通道确认进展。未知不等于空闲，空闲不证明完成，结束不代表奖励到账。参见[运行证据](evidence-memory.md)。 |
| 管理器、桌宠、更新 | [界面准则](ui-design.md)、[管理器](../src/desktop.rs)、[更新协调](../src/update_gate.rs)、[版本切换](../src/desktop/update/switch.rs) | 不打断输入和任务，不改用户开关；立即更新也要检查安全条件。 |
| PR 与构建 | [交付流程](documentation-workflow.md)、[合并条件](../tools/pr_gate.py)、[产品工作流](../.github/workflows/windows-product.yml) | PR 只验证，不发布。自动审阅不是合并回执，合并也不是安装验收。 |

## 做一次小改动

1. 在仓库根目录运行 `git status -sb -uall`，记录基准提交，保留已有改动。首次开发修改前，按[归档规则](../AGENTS.md#开发提示词自动归档)执行 `begin`、`goals`、`plan`。只读检查、纯文档和单纯同步不建开发记录。
2. 用一句话写出**输入 → 业务决定 → 可观察结果**，再列出一个必须停止的反例。例如：乙通道出现新进展，甲通道的进展时间应保持不变。先为这个判断补回归测试，再改实现。
3. 一个改动解决一个问题。业务规则接收业务数据，入口装配实现；RPC 字段、文件、系统调用留在适配代码中。能用纯函数或读取函数就不新建一套接口。迁移时核对协议、配置、历史证据和兼容性，不为目录整齐而批量搬文件。
4. 按[文档规范](documentation-standard.md)同轮更新受影响的入口、示例和限制。改动模块归属时核对[路线图索引](../tools/roadmap/seed.py)，不改写历史请求中的旧文件名。

## 在本地检查

在仓库根目录使用 Python 3.10 或更高版本、Git 和 rustfmt。以下命令不编译、不打包、不启动游戏：

```powershell
python -B tools/check_architecture.py --show
python -B -m unittest tools/test_architecture.py tools/test_pr_gate.py
python -B tools/docs_sync.py links --root .
python -B tools/release/domestic_publish.py check-links
cargo fmt --check
git diff --check
git status -sb -uall
```

`--show` 列出显式模块引用和首个位置。遇到 `new reciprocal dependency`，先读两处源码，判断能否把共用规则交给不依赖入口的模块。遇到 `remove obsolete exception`，确认引用已移除后删除对应历史例外。检查只识别常见 Rust 路径和分组导入，不解析所有宏、别名、条件编译或多跳环；不能代替代码审阅和编译。

按改动补跑相关 Python 测试。只在 GitHub Actions 运行 Rust 编译、Clippy、Rust 测试、打包和隔离安装。需要实机验证时另行确认权限，按仓库规则核对官方产物和摘要；不要运行本地构建或用模拟结果代替实机证据。

## 交付和交接

- 成功且有开发文件净改动时，用同一个基线 `finish`，只列本次开发文件，核对公开快照和敏感信息。已还原或取消的工作用 `cancel`。不要读取其他会话或把本机资料放进 PR。
- 日常修改和获准的提交都在本地 `main` 上完成，遵守[分支与交付规则](../AGENTS.md#分支与交付)。未经授权不另建分支、不提交、不推送。仅项目负责人可在获准推送后[直接快进更新主线](documentation-workflow.md#更新主线)。
- 其他贡献者须通过 PR。采用 PR 流程时，先取得授权，核对[检查及合并条件](documentation-workflow.md#通过-pr-交付)，不把其他任务的提交带入 PR。遇到检查失败、基线变化或需要维护者确认时，保留 PR 并说明原因。不要跳过检查、擅改仓库保护或发布版本。
- 交接时给出基准和当前提交（未提交则标明工作区）、改动文件、实际通过和未运行的检查、下一个可独立验证的步骤。不要把上次构建结果写成本次验收。
