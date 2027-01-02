# 编码 Agent 开发指南

这份指南面向修改护肝酱源码、测试和工作流的开发者。要让 Agent 操作游戏，请看[接入与工具手册](agent-quickstart.md)。开发不需要连接游戏。仓库权限、实机边界和归档规则以 [AGENTS.md](../AGENTS.md) 为准。

## 接手项目时先读什么

1. 读[一页看懂护肝酱](design.md#一页看懂护肝酱)。先说清请求由谁接收、谁能执行、什么情况下要停，不必先读所有驱动实现。
2. 查[开发路线图](roadmap.md#在线图)。分层开发图只说明运行时职责。开发新功能时，先按可独立交付和验证的模块[拆分工程 DAG](roadmap.md#拆分新功能)，列出要复用的前置能力、可并行的开发项和最后的联调验收。不要把架构连线直接当成开发顺序。
3. 选下面最相关的一行，读实际入口、调用方、失败分支和对应测试。实现与文档不一致时，标出差异和证据，不把计划当成现有接口。
4. 对照分层图检查新增调用。业务通过抽象接口使用能力，同层模块不互相调度。由组合入口装配具体实现，不让实现反向调用业务。跨模块新增接口时，把允许和禁止的依赖方向写进[架构检查](../tools/check_architecture.py)和[反例测试](../tools/test_architecture.py)，不要增加历史例外。

| 要改什么 | 从哪里读起 | 至少保留的行为 |
| --- | --- | --- |
| CLI、MCP、工具参数 | [入口](../src/main.rs) → [分派](../src/service.rs) `dispatch`、`invoke` | 校验失败不派发；回执未写完不能切换版本。 |
| 分身、活动包、交接证据和攻略 | [能力声明](../src/service/ports.rs) → [查询提供方](../src/service/adapters/queries.rs)；[路由选择](../src/service/routing.rs)与[后端装配](../src/service/adapters/routes.rs)分开 | 离线查询不启动控制器，显式路由失败不改派。 |
| 脚本和窗口共用的目标定位 | [通道选择](../src/channel/selection.rs) → [只读定位](../src/binding.rs) `observe` 与[窗口探测](../src/binding/probe.rs)；[就绪判断](../src/channel/readiness.rs)另查队列 | 已绑定的通道消失不能改投同名通道。用[只读替身](../src/binding/tests.rs)验证定位不连接；脚本不能经辅助模块调用窗口执行器。 |
| 一键每日 | [规则](../src/daily.rs) `launch` → [任务提供方](../src/scripts/daily_start.rs) → [共用提交](../src/scripts/submission.rs) | 锁内复核原顺序和摘要，未决回执不重提。不要从每日入口调用活动或接管业务。 |
| 活动判断与导航 | [授权限制](../src/modules/activity.rs)、[同帧匹配](../src/modules/scene.rs)、[转向计算](../src/steering.rs)和[跟踪适配器](../src/window/tracking.rs) | 策略不打开窗口。前后帧不能拼凑锚点，检测到歧义不移动。 |
| 活动包与执行 | [目录](../src/packs.rs)或[归档](../src/bundle.rs)提供图数据 → [模块解析器](../src/modules.rs)和[单图校验](../src/event.rs) → [执行游标](../src/modules/cursor.rs)，供[离线回放](../src/modules/simulation.rs)与[活动编排](../src/modules/execution.rs) `drive` 使用 | 子图共享上层预算。用[替身测试](../src/modules/execution/tests.rs)检查演练停止点、派发顺序和断点续跑。编排不选择后端。 |
| [探索记录](exploration.md) | [编排](../src/exploration.rs)、[受限事件](../src/exploration_evidence.rs)、[合成测试](../src/exploration/tests.rs) | 记录许可不传递到输入。未订阅不额外取帧，写入不得阻挡释放。 |
| 操作示教 | [记录契约](../src/demonstration.rs) → [本机存储](../src/demonstration/store.rs)、[证据转换](../src/demonstration/draft.rs)和[合成用例](../src/demonstration/tests.rs) | 不接管输入，不从诊断日志反推操作；无法核对的步骤阻断整条草稿。 |
| 窗口输入与交接 | [窗口入口](../src/window.rs) → [运行上下文](../src/window/runtime.rs) `Bound::lock` → [目标复核](../src/window/lifecycle.rs) `checked_window_ref`、[身份规则](../src/window_identity.rs) `same_window` → [输入会话](../src/window/input.rs)和[交接收尾](../src/window/handoff.rs) | 拿[派发锁](../src/dispatch.rs)后按[输入权规则](../src/queue/state.rs)复核。不能借用巡检预检，不能只凭类名重新绑定。释放不明不重试。 |
| 分身定向输入 | [一次性许可](../src/window/native/control.rs) → [输入契约](../src/input_control.rs) `deliver`；[分身宿主](../src/native_host/worker.rs)装配 [Windows 投递器](../src/window_delivery.rs) | 标准按钮与点击、按键分开授权。尝试按下后只向原窗口清理一次。回执不明不重放，不根据消息送达推断游戏进度。 |
| 观察、识别与导航 | [只读分析](../src/window/observe.rs)和[帧提供方](../src/window/screens.rs)、[活动双帧复核](../src/window/runtime/observation.rs)、[识别](../src/recognition.rs)、[导航](../src/window/navigate.rs) | 观察不授权输入。多个区域共用一对帧，图像输出不得为同一次 OCR 另取一帧。 |
| 输入后恢复帧流 | [动作派发](../src/window/runtime/dispatch.rs)、[窗口生命周期](../src/window/lifecycle.rs) `restart_capture`、[帧源](../src/frames.rs) `retire_stream`、`accept_reopen` | 用 `RetiredCapture` 替身检查关闭、复核、重开顺序。帧源不选窗口，重开失败也要保留派发证据，不重放输入。 |
| 锚点与 OCR | [像素锚点](../src/anchors.rs) `validate_mask`、`anchor`， [文字行](../src/ocr_text.rs) `OcrLine::new`， [引擎选择](../src/recognition.rs) `recognize_ocr_with_engine` | 保留旧摘要、遮罩边界和文字坐标。离线分析不调用窗口执行器，ONNX 引擎不依赖上层识别代码。 |
| AI 接管 | [接管规则](../src/service/takeover.rs) `Handoff` → [提供方](../src/service/adapters.rs) | 用原批次或[活动断点](../src/window/checkpoint.rs)。不重放输入，不猜测第三方程序进度。 |
| 脚本创作 | [创作规则](../src/service/author.rs) `Scripts` → [提供方](../src/service/adapters.rs) | 复用图校验和离线推演；本机配置只生成待审副本，不授予输入权。 |
| 脚本交接与巡检 | [脚本](../src/scripts.rs) → [队列判断](../src/scripts/queue_policy.rs) `observe_queue`、`can_recover`；[协议和日志](../src/scripts/patrol.rs) `sample` → [进展判断](../src/scripts/patrol/policy.rs) `Progress::observe` | 分通道确认进展。未知不等于空闲，空闲不证明完成，结束不代表奖励到账。参见[运行证据](evidence-memory.md)。 |
| 管理器、桌宠、更新 | [界面准则](ui-design.md)、[管理器](../src/desktop.rs)、[更新协调](../src/update_gate.rs)、[版本切换](../src/desktop/update/switch.rs) | 不打断输入和任务，不改用户开关；立即更新也要检查安全条件。 |
| PR 与构建 | [交付流程](documentation-workflow.md)、[合并条件](../tools/pr_gate.py)、[产品工作流](../.github/workflows/windows-product.yml) | PR 只验证，不发布。自动审阅不是合并回执，合并也不是安装验收。 |

## 先选阅读方式

- **用户**：打开[用户图解](user/index.html)，按安装、每日任务、活动包、运行活动或故障现象查找步骤。
- **开发者**：看职责用[分层开发图](developer/developer.html)，排先后用[工程 DAG](developer/engineering.html)。两图均可[离线预览](roadmap.md#离线开发者图)。实施细节、源码入口和测试统一查 `llmdoc/`。
- **编码 Agent**：从[项目总览](../llmdoc/architecture.mdx)按需查 `runtime/`、`daily/`、`events/`、`desktop/`、`engineering/`。没有 Node.js 时直接读 `.mdx` 文本。索引不是运行依赖，也不替代源码、测试和 [AGENTS.md](../AGENTS.md) 的授权规则。

## 用 llmdoc 检索和检查覆盖

如需检索，可在仓库根目录使用 [llmdoc 官方 CLI](https://github.com/TokenRollAI/llmdoc)（Node.js 18+，首次运行需确认下载）。不必全局安装或配置 Git 钩子。

```powershell
npx.cmd @tokenroll/llmdoc@3.9.0 tree --docs
npx.cmd @tokenroll/llmdoc@3.9.0 search "一键每日"
npx.cmd @tokenroll/llmdoc@3.9.0 context --files src/queue/state.rs
npx.cmd @tokenroll/llmdoc@3.9.0 show runtime/input-authority.mdx
```

变更时用同一命令前缀运行 `delta`，核对实现、调用方和回归入口，按需更新 `.mdx`、`code.paths`、前置关系及受影响的 HTML。新增手写主题用 `adopt` 登记。`validate` 检查结构，`eval` 检查关键词、路径和误匹配反例。仅对已提交并复核的文档用 `fingerprint --update` 刷新版本，检查并单独提交生成的 `llmdoc/meta.json`。不手改版本记录，不提交 `.llmdoc-tmp/`。

要检查新增文件是否漏掉，用 PowerShell 在仓库根目录运行以下命令。`unmappedFiles` 应为空；否则按真实职责补充主题和检索用例。路径命中只说明能找到阅读入口，不代表逐函数审阅、测试通过或已有游戏攻略。

```powershell
$paths = @(git ls-files -c -o --exclude-standard -- src tests tools build.rs .github/workflows event_packs examples catalog)
for ($i = 0; $i -lt $paths.Count; $i += 80) {
    $batch = $paths[$i..([Math]::Min($i + 79, $paths.Count - 1))]
    $report = npx.cmd @tokenroll/llmdoc@3.9.0 context --files $batch --json | ConvertFrom-Json
    if ($LASTEXITCODE -ne 0 -or $null -eq $report.unmappedFiles) { throw '无法检查文档覆盖' }
    if ($report.unmappedFiles.Count) { $report.unmappedFiles; throw '存在未映射文件' }
}
```

## 做一次小改动

1. 在仓库根目录运行 `git status -sb -uall`，记录基准提交，保留已有改动。首次开发修改前，按[归档规则](../AGENTS.md#开发提示词自动归档)执行 `begin`、`goals`、`plan`。只读检查、纯文档和单纯同步不建开发记录。
2. 用一句话写出**输入 → 业务决定 → 可观察结果**，再列出一个必须停止的反例。例如：乙通道出现新进展，甲通道的进展时间应保持不变。先为这个判断补回归测试，再改实现。
3. 一个改动解决一个问题。业务规则接收业务数据，入口装配实现；RPC 字段、文件、系统调用留在适配代码中。能用纯函数或读取函数就不新建一套接口。迁移时核对协议、配置、历史证据和兼容性，不为目录整齐而批量搬文件。
4. 按[文档规范](documentation-standard.md)同轮更新受影响的入口、示例和限制。改动模块归属时核对[路线图索引](../tools/roadmap/seed.py)，不改写历史请求中的旧文件名。

## 更新游戏名录

要让已支持在线名录的客户端发现新名称，编辑 [catalog/games.json](../catalog/games.json)。`format` 为 `1`，每个 `games` 条目只填 `name` 和可选的 `aliases` 字符串数组。不要写入启动路径、脚本、命令、图标或用户数据。大小写、空格和部分标点归一化后，同一个别名只能指向一款游戏。名称收录与 Yomori 适配是两回事。

桌面版将[图标清单](../catalog/game-icons.txt)单独编入程序。每行依次填写游戏正式名、TapTap 条目编号、图片文件名和原图 SHA-256，用空格分隔。先核对 `www.taptap.cn/app/<编号>` 的游戏名与发行方，再核对其 `og:image` 对应的图标。只接受 `img-tc.tapimg.com/market/images/<文件名>/_tap_appicon.jpg` 返回的 270 × 270 PNG，最多 256 KiB，不跟随重定向。不要提交图片本身。清单与开发版本一起更新，在线名录不能指定图标地址。

运行 `python -B -m unittest tools.test_mail_pack_intake -k game_directory` 检查格式。合入主线后，社区工作流把名录单独发布为 `community/games.json`，不改变原活动包索引。国内源码镜像随正式发布同步。桌面端使用 `windows-sys` 读取本机安装线索和图标；离线测试使用模拟清单，不需要安装游戏。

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

`--show` 列出显式引用和首个位置。遇到 `new reciprocal dependency`，读两个方向的引用。遇到 `remove obsolete exception`，确认引用已移除后删除相应例外。`forbidden dependency` 会列出越过受保护边界的路径，逐跳核对读取方是否只需要一个更小的能力。

`POLICIES` 按生产文件列出业务可引用的模型、规则和接口。新增规则同时登记父模块声明并补违规样例。`forbidden policy dependency` 表示业务越过了这条边界。先把文件操作、网络请求或设备构造放回提供方，不要把提供方加入业务白名单。

`multi-hop cycle` 表示去掉双向引用后仍有环，必须解除。`cycle:` 列出包括双向边在内的多跳环路示例，便于复核。每条边只找一条最短的非直接返回路径，不枚举所有环。检查只识别常见 Rust 路径和分组导入，不解析所有宏、别名或条件编译；不能代替代码审阅和编译。

按改动补跑相关 Python 测试。只在 GitHub Actions 运行 Rust 编译、Clippy、Rust 测试、打包和隔离安装。需要实机验证时另行确认权限，按仓库规则核对官方产物和摘要；不要运行本地构建或用模拟结果代替实机证据。

## 交付和交接

- 成功且有开发文件净改动时，用同一个基线 `finish`，只列本次开发文件，核对公开快照和敏感信息。已还原或取消的工作用 `cancel`。不要读取其他会话或把本机资料放进 PR。
- 所有项目代码开发任务都要[交付到 GitHub](../AGENTS.md#分支与交付)，不能止于工作区修改或本地提交。个人使用、配置和运行脚本无需提交或提 PR，不上传个人数据。
- 核对 GitHub 身份、仓库和分支。项目负责人 `Tonkic` 在 `main` 提交并[快进推送主线](documentation-workflow.md#更新主线)。其他贡献者将本任务提交推送到独立分支，创建或更新[非草稿 PR](documentation-workflow.md#通过-pr-交付)。只交付本任务的差异和配套文档。
- 回读远端提交或 PR 头，核对相应 Actions，修复本次引入的失败并重新验证。交接时给出提交或 PR、改动范围、实际检查及尚未验收的内容。权限不足、基线冲突或需人工确认时说明阻塞，不跳过检查、擅改保护或发布版本。
