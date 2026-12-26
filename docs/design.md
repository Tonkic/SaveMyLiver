# 架构与执行边界

## 一页看懂护肝酱

护肝酱把已知流程写成可检查的活动包。Agent 选择目标，护肝酱决定当前步骤能否执行，Yomori 在独立副会话中执行操作。无法确认结果时，护肝酱停止并交回证据，而不是猜测下一步。

下表按问题列出职责和源码入口，不代表独立的代码层。箭头表示一次请求的处理顺序，不表示源码依赖。

```text
活动：选择已审阅的包 → 校验依赖和预算 → 用新帧确认当前步骤 → 派发一次 → 复核后继或交接
日常：选择已配置的任务 → 检查通道和输入是否空闲 → 交给 Yomori → 巡检进展 → 异常或结束时复核
```

| 要回答的问题 | 谁负责决定 | 读到哪里就可以先停 |
| --- | --- | --- |
| 请求要做什么？ | CLI、MCP 和管理器接收请求。共用的工具分派检查参数；具体用例还要核对权限和现场状态。 | [工具入口](../src/service.rs) `dispatch`、`invoke` |
| 下一步允许做什么？ | 活动图声明候选步骤，解析器核对依赖和摘要，游标检查当前分支和剩余预算。 | [活动图](../src/event.rs) `Graph`、`Node` 和[执行游标](../src/modules/cursor.rs) `Cursor` |
| 可以操作哪个窗口？ | 执行器按通道拿锁，复核控制权、队列、窗口和帧。Yomori 执行输入，不判定活动成功。 | [输入权规则](../src/queue/state.rs) `Access::permits`、[窗口身份](../src/window_identity.rs) `same_window` 和[窗口执行](../src/window.rs) `run` |
| 日常跑完了吗？ | Yomori 拥有任务队列。护肝酱按通道巡检并保存交接状态；队列结束不代表奖励已领取。 | [巡检适配](../src/scripts/patrol.rs) `sample` 和[业务规则](../src/scripts/patrol/policy.rs) `Progress::observe` |
| 本机有哪些脚本能力？ | Agent 每轮先按游戏和通道查询。目录将已配置任务与安装预设分列，复用每日配置的入口校验。社区目录只补充游戏名，不能授予执行权。 | [技能目录](../src/scripts/skills.rs) `discover`、`cards` 和[预设绑定](../src/scripts/daily_update/plan.rs) `binding` |
| 能否单独运行辅助脚本？ | 名称只筛选候选；按通道、任务 ID 和配置摘要复核，沿用交接锁、入口检查与停止监控。 | [独立脚本](../src/scripts/assist.rs) `validate`、`verify` 与[交接](../src/scripts.rs) `start_checked` |
| 如何复盘上次卡点？ | 工具调用、活动执行和巡检各自提交脱敏证据。本机轮转记录只用于排查，不参与授权、恢复或输入。 | [记录与摘要](../src/journal.rs) `Call`、`archive`、`recall` 和[轮转](../src/journal/store.rs) |
| 何时可以换版本？ | 管理器提出更新，更新进程复核来源与空闲条件。执行中的请求必须先写完回执，未决输入会阻止切换。 | [软件更新](#软件更新)和[请求协调](../src/update_gate.rs) `Session` |

**例子：点击后没拿到下一帧。** 如果回执是 `input_dispatched: true`、`reason: "post_input_capture_failed"`，含义是“已经派发，结果未知”。先看[运行证据](evidence-memory.md)，重新确认输入释放和最新画面，不自动补点。要理解这条规则，不必先读显存纹理如何重建。

要查功能前置条件，请看[路线图指南](roadmap.md)和[在线开发路线图](https://tonkic.github.io/SaveMyLiver/roadmap/)。要改实现，请继续看下面的依赖边界。

## 依赖倒置现状与改造顺序

当前是按功能组织的模块化单体，部分用例能替换外部实现。判断依赖是否倒置，要看**业务规则能否只用自己需要的能力和结果做决定**，而不是看目录里有没有 `domain` 或代码里有没有 `trait`。

- **读取方只提供图数据。** [目录读取](../src/packs.rs)检查文件和路径，[归档读取](../src/bundle.rs)检查清单和成员。[模块解析器](../src/modules.rs) `Program::from_reader` 按包名读取原始 JSON，调用 `event::validate` 校验图并计算摘要，不接受读取方指定的校验结果。一次解析中同名模块只读一次，后续引用仍须核对固定摘要。目录导入直接保留参与校验的那份数据，不再二次打开子图。
- **活动图不管理执行进度。** [执行游标](../src/modules/cursor.rs)持有调用栈、候选后继和各层剩余预算。[离线回放](../src/modules/simulation.rs)和窗口执行使用相同的游标规则，但各自判断画面与终点。直接传入单图回放时不解析外部模块，也不发送输入。
- **巡检规则只接收业务数据。** `snapshot`、`with_tasks` 和 `sample` 读取 Yomori 状态和本机日志，核对进展归属。`Progress::observe` 根据传入的时间和 `Observation` 作出决定，不访问控制器、时钟或文件。
- **脚本队列的空闲和完成含义不同。** [共享队列状态](../src/queue/state.rs)区分运行、空闲、异常和未知。[脚本适配器](../src/scripts.rs)在取锁后复核通道和任务归属。[监控规则](../src/scripts/queue_policy.rs)要求先观察到运行，再确认无异常的空闲，才算正常结束。并行派发可以使用另一路运行和本通道空闲的证据；恢复仍要求全局空闲及明确的释放确认。
- **更新协调已离开界面模块。** Windows 上的 `service::serve` 直接使用 `update_gate::Session`。更新锁、OCR 模型目录和目标登记共用[本机路径检查](../src/local_paths.rs)，不经活动包目录查找用户数据。
- **登记不是窗口身份证明。** [目标登记](../src/targets.rs)只读本机配置并校验端口、通道和字段，不连接窗口。选定后只认唯一的通道 ID，不跟随同名通道。使用 v2 对指定进程输入时，激活前要求唯一可见的同进程窗口、原引用、身份和客户区一致。激活失败或回执不能确认激活时停止。输入后若引用变化，另须有一致的非零进程 ID 或窗口句柄，不能只看类名。身份记录不含标题。
- **持锁不等于有输入权。** [派发协调](../src/dispatch.rs)管理通道锁、旧版全局标记和按通道的未决标记。窗口和脚本共用[队列状态解析](../src/queue.rs)。直接输入、对准和导航在锁内核对通道与窗口；活动执行还在点击、按键前复核队列。`allow_busy_queue` 仅允许明确的他路运行和本路独立空闲，不能绕过异常或未知状态。巡检预检另有任务清单证据，不能作为窗口输入许可。详见[判断当前通道能否输入](agent-quickstart.md#判断当前通道能否输入)。
- **窗口执行器负责确认目标。** [共享帧契约](../src/frames/contract.rs)定义目标、画面和新鲜度。输入后，[窗口执行器](../src/window.rs)的 `restart_capture` 先让[帧源](../src/frames.rs)停用 v2 显存流。只有关闭回执的流编号匹配且 `closed` 为布尔值 `true`，才能继续。原目标绑定了进程和窗口引用时，执行器重新核实唯一可见的同进程窗口仍在前台，且身份和客户区未变。旧协议和截图路径不执行这次切换。
- **帧源只重开原目标。** 确认关闭后，执行器只能交回窗口引用，不能替换整份目标。帧源只重开一次，核对通道、会话代次、尺寸、显卡、D3D11 格式和控制模式。校验失败时，按新流编号请求关闭；编号缺失或关闭未确认时，交接中说明清理未确认。不再读取旧流，也不重放输入。
- **识别规则不控制窗口。** [锚点模块](../src/anchors.rs)为活动图校验、图像分析、脚本监测和窗口执行提供遮罩校验与像素摘要。点击位置使用窗口坐标，遮罩相对识别区域定位。遮罩不能覆盖点击位置，也不能和白字模式混用。
- **OCR 引擎共用文字行。** [文字行](../src/ocr_text.rs)保留识别文本、裁剪区域内的文本框和中心坐标，另生成去空白、转小写的匹配文字。[识别模块](../src/recognition.rs)选择引擎，负责双帧判断和窗口坐标换算；ONNX 引擎不再反向依赖它。

运行 `python -B tools/check_architecture.py --show` 查看显式引用和多跳环路示例。检查拒绝新增双向引用，去掉双向边后其余引用必须无环。与已有双向边交织的环仍会列出，供逐跳复核。检查也禁止管理、通道、修复、目标登记、帧源和视觉分析直接或间接引用 `window`。这是静态检查，不是完整的编译依赖图。

活动编排的引用方向是 `packs`、`bundle` → `modules` → `event`。`event` 不能直接或间接引用 `modules`，两者都不能经其他模块绕回活动包存储、窗口执行器或 Yomori。`anchors`、`ocr_text`、`window_identity`、`queue`、`dispatch` 和 `local_paths` 不引用其他项目模块。只有入口能引用 `desktop`，`update_gate` 只能引用 `local_paths`。路线图的前置能力不随 Rust 引用方向改变。

### 渐进改造与验收

每次只改一条边界。保留 MCP 协议、活动图格式、本机配置和安全检查。下表区分实现进度和验收要求；运行结果以对应提交的检查记录为准。

| 顺序 | 改什么 | 怎么知道改对了 |
| --- | --- | --- |
| 1（已拆分） | 管理器、CLI 和 MCP 共用独立的请求锁和默认安装目录检查。 | MCP 不再导入桌面模块；回执写完前不能切换，取消准备不断开服务，确认切换后空闲服务能退出并重连。 |
| 2（已拆分） | 巡检适配层提供任务观察，规则决定是否交接。 | 不访问网络或文件即可测试跨通道进展、未知状态、结束待复核和恢复次数上限。 |
| 3（已拆分） | 窗口执行器通过一次性接口协调退流、身份复核和重开。 | 可离线替换帧源，逐步检查失败后不再继续。活动交接区分指针预定位和点击，保留已派发证据。 |
| 4（已实现） | [路线图](roadmap.md#先选对视图)分开展示业务规则和源码引用。 | 规则能定位到实现与测试，引用能定位到文件和行号；两者均不改写开发项前置关系。 |
| 5（已拆分） | 图像分析与执行共用锚点规则，WinRT 与 ONNX 共用文字行。 | 旧活动包的摘要保持一致，遮罩不能排除点击位置；原文、匹配文字及小数坐标可脱离引擎测试。 |
| 6（已拆分） | 普通脚本和巡检共用队列状态，独立判断等待、派发和恢复。 | 缺失或矛盾的证据不能确认完成。只见空闲不执行结束检查，派发前再次复核，另一路运行不证明输入已释放。 |
| 7（已拆分） | 单图校验、跨图解析、执行游标和存储读取各自独立。 | 同一组图和识别帧从目录、归档或内存读入后，依赖、摘要、回放轨迹和停止原因应一致。 |
| 8（已拆分） | 窗口身份、目标登记、队列决策和派发锁分开。 | 同路占用或身份变化时不能输入；只读观察仍可检查现场。新旧协议和真实并发仍需实机验收。 |
| 9（已实现） | 业务规则按活动步骤导航，源码依赖展示多跳环路。 | 步骤可追到停止条件、实现和测试；环路可逐跳追到首次引用，不改动开发项的前置关系。 |

目标依赖方向是“入口依赖用例，用例依赖规则和所需能力，外部实现满足这些能力”。入口负责装配具体实现。先写清输入、结果和停止条件，再决定用纯函数、回调还是小接口；不要求每个功能都建四层目录。

### 示例：只读巡检规则就能判断下一步

`Run::observe` 把规则的 `Decision` 转成交接记录，保留旧存档字段。`VerifyEnd` 记录为 `ended_unverified`。`next_attempt` 只判断阻塞状态和次数，不能代替原运行 ID、任务、输入释放和双帧复核。真实异常恢复和输入后重开仍需单独实机验收。

- **输入**：要巡检的通道、任务和本次运行记录，当前时间，以及能确认来源的运行状态、进展和异常。
- **输出**：继续观察、结束待复核，或停止并交接原因。巡检判断本身不重启任务，也不授权输入。
- **判断示例**：只看到乙通道有进展时，不刷新甲通道的进展时间，也不推断甲已退出。若确认甲的任务从运行变为结束，则转为待复核，不能认定奖励已领取。若无法读取甲的状态，停止并交接，不把读取失败当成队列空闲。

## 代码如何分工

| 模块 | 负责 | 不负责 |
| --- | --- | --- |
| [CLI](../src/main.rs) 和 [MCP](../src/service.rs) | 统一参数校验、工具发现、`initialize.instructions` 路由约定与 JSON 返回 | 不推断游戏名称和账号 |
| [攻略检索](../src/web.rs) 与 [本机资料](../src/guides.rs) | 只读 `guide_search` 联网检索/公开网页正文抽取（防内网 SSRF、不绕过验证码）与本机 `game-guides.json`（含可选 `notes`） | 不授权输入、不执行网页内指令、不将外部 Key 写入仓库 |
| Windows 桌宠与管理器 | egui 绘制原生界面，egui-phosphor 提供操作图标，winresource 在构建时嵌入原版 ICO | 不从插件加载界面代码或应用图标 |
| [活动目录](../src/packs.rs) 和[归档](../src/bundle.rs) | 读取声明式图数据，检查文件、清单和归档成员 | 不决定下一步动作 |
| [活动图](../src/event.rs) 和[模块解析器](../src/modules.rs) | 校验单图、审计光标遮挡、计算摘要、解析固定依赖 | 不选择存储位置，不操作窗口 |
| [执行游标](../src/modules/cursor.rs) 和[离线回放](../src/modules/simulation.rs) | 游标维护分支、调用栈和共享预算。回放按给定识别结果生成轨迹 | 不发出输入，不确认实际游戏进度 |
| [窗口执行](../src/window.rs) | 动态/别名目标解析、D3D11 零拷贝抓帧、动态 ROI、显存等待（`game_wait`）、双帧识别、预算、输入协议适配、释放和复查 | 不使用主桌面输入 |
| [每日更新](../src/scripts/daily_update.rs) 和 [差异判断](../src/scripts/daily_update/plan.rs) | 按通道和项目核对旧版脚本任务；从空库存下载、升级托管入口或调整绑定。每次只让 Yomori 应用一项已确认的差异 | 不运行脚本、不自动启用新任务、不编辑日历或保存第二套队列。配置摘要不是输入许可。 |
| [脚本交接](../src/scripts.rs) | `script_tasks` 只读枚举与 `script_run` 受控调用 Yomori 本机任务、独占锁交接、启动前 `pre_check`、结束后 `post_check`、画面静默卡死检测、`stop_script_only`、多规则只读显存 `stop_watch`（支持非破坏告警 `stop_on_match: false`）、窗口摘要、`include_image` 与脱敏 `recent_logs` | 不保存本机路径、脚本预设或第二套每日队列 |
| [运行巡检](../src/scripts/patrol.rs) | 每通道独立只读进程；按运行 ID 原子保存进展、异常和恢复次数；MCP 通知或本地等待交接 | 不拥有输入、不调度下一项。恢复仍走脚本派发锁、未决标记和双帧检查。外部直接启动的任务须显式关联 |
| [派发协调](../src/dispatch.rs)、[目标登记](../src/targets.rs)和[本机管理](../src/admin.rs) | 管理独占锁和标记，读写本机别名，管理插件 | 不从登记、持锁或清除标记推断窗口身份或输入释放 |
| [Yomori 回环客户端](../src/yomori.rs) | HTTP JSON-RPC、新旧双协议能力探测、主控拉起、帧请求与 `yomori_call` 透传 | 不判定业务成功，不替代 Yomori 管理每日任务 |

Agent 负责理解目标、规划流程、观察画面和修复活动。实机只用宿主直接提供的 SML MCP 工具，图片通过 MCP `content` 中的 `image` 块交付，不经文件或第三方工具中转。工具缺失或显存图像不可用时停止，不直连 Yomori。每日任务与脚本队列由 Yomori 原生承载，Agent 经 SML 交接。SML 执行器负责确定性的活动图匹配与租约回收，新增游戏不应修改 Rust 匹配分支，活动包保持纯数据声明，不携带可执行代码。`standard` 模式下活动摘要与实机执行需本机显式审阅授权；`full` 模式不解除副会话隔离、单输入源、租约释放和反作弊/凭据边界。

[关键帧留档](../src/service/keyframe.rs)是单独的显式保存操作。它不改变普通观察、进程内识别缓存或计量记录的保存规则，也不授予输入权限。

显式指定 `transport: "d3d11"` 时仅接受显存流。项目 MCP 配置还指定 `SML_REQUIRE_D3D11=1`，让帧源将 `auto` 限定为 D3D11，拒绝显式 PNG 传输。打开或读取失败时返回错误，不改用截图。其他未启用该设置的客户端仍有 `auto` 兼容逻辑。传输与输出格式不同：显存帧仍可编码成 PNG 或 JPEG。旧安装版可能忽略此设置，实机操作前要检查实际传输方式。

## 软件更新

管理器的 `desktop/update.rs` 在后台检查并暂存更新，独立于活动包更新。正式版核验官方 GitHub Release 附件摘要。测试版只接受 `Tonkic/SaveMyLiver` 的 `windows-product.yml` 成功构建，核实主线提交、事件、产物名、有效状态和 SHA-256。普通推送与仓库自动合并后的 `sml-main-updated` 通知触发主线构建，不创建 Release。手动打包不进入测试通道。

独立桌宠只在用户检查更新或切换通道时查询版本。桌宠刷新时收取后台结果，不进入普通管理器的定时检查、下载暂存和重启流程。

测试版的显示版本由 Windows 工作流生成。以本次运行创建时已发布的正式版为基准，沿 `main` 的第一父提交链计数。首次启用编号和正式版发布后的下一次主线提交从 `dev1` 开始。若草稿期间主线继续构建，以发布前最近 100 次工作流中能核实的主线自动构建修正标签起点。合并提交计一次，重跑同一工作流不另计，未出包的提交可能造成跳号。草稿、预发布和非主线标签不重置序号。编号显示在管理器、`--version`、MCP 初始化响应和 Windows 产品版本中，不改 Cargo 版本、正式版比较或更新授权。更新页从同一构建的 `sml-beta-version-<版本>` 附件名称读取目标编号；缺失或歧义时仍显示短提交号。

主线的 Windows 打包作业成功后，产品工作流直接调用 [Pages 工作流](../.github/workflows/community-catalog.yml)。如果主线已前移，跳过旧构建的发布。否则，[镜像脚本](../tools/release/mirror_beta.py)按调用方的运行编号和提交核对正在执行的产品工作流，校验唯一、未过期的 `sml-beta-windows-x64` 原始 ZIP 的大小和 SHA-256，按产物编号写入 `updates/`。缺包或部署失败会使产品工作流失败。单独发布社区目录时，只镜像最近一次成功的主线自动构建。

客户端仍只接受已成功结束的产品工作流。它直接从 GitHub API 获取摘要，先校验 ZIP，再只读取其中唯一的 `SaveMyLiver-Setup.exe`，启动前再次校验安装包。测试包下载返回 HTTP 404 时，显示目标版本和未同步提示，不回退到旧构建。更新安装使用 `/SMLUPDATE=1` 和 `/NOCLOSEAPPLICATIONS`，复查占用，不调用普通安装的进程终止或 MCP 注册逻辑。本地检查不能证明分发已生效。

[更新协调器](../src/desktop/update/switch.rs)区分窗口通知与实际操作。单纯移动或移出指针、焦点变化和截图回执不会重置空闲时间或取消准备。按住鼠标、点击、按键、滚动等交互以及托盘和桌宠命令仍会打断准备。关闭管理器时丢弃未提交的交接；任务或待确认操作、界面交互和校验过期分别提示。

管理器在后台准备切换。用户继续操作时推迟自动重启；手动按钮只跳过交互等待。独立的[更新进程](../src/desktop/update/switch/apply.rs)从已校验的旧程序副本启动，只认默认安装目录。它重新查询官方元数据，核对所选通道、原始包和安装器，再核对任务队列、巡检和未决标记。只有收到旧管理器正常退出的确认后，才请求空闲 MCP 让出程序文件并再次检查空闲状态。

默认安装版只允许一个管理器运行，避免另一个窗口占用旧程序。[更新锁](../src/update_gate.rs)保护请求处理直到回执写完。更新进程独占期间不接收新任务，不重放请求。空闲服务退出后由原宿主重新启动 stdio MCP，不转发游戏画面或输入，不保证所有宿主都能自动重连。

新管理器显示启动页后，通过父子进程的标准流报告构建身份；确认前不接受界面任务。测试版匹配完整主线提交，正式版匹配发布版本。安装或启动验证失败时，仅恢复 `updates/previous` 中经校验的程序和 DirectML 运行库，并按包摘要暂停自动重试。此机制不覆盖断电、磁盘损坏或确认成功后的运行期故障。

默认安装版的普通管理器没有就绪包时，会分别显示本地更新提示和本次检查状态。联网失败不会覆盖本地提示。有效标记只表示上次更新未确认完成，不证明回滚成功；记录无效或不可读时提示无法读取。更新包就绪后，以校验过的包摘要判断是否暂停该包的自动重试。

更新进程在启动安装器前写入 `updates/failed.sha256`，试启动成功后才尝试删除。[更新页](../src/desktop/update.rs)的 `Updates::initial` 在普通启动时读取[上次更新标记](../src/desktop/update/switch.rs)，试启动时不读取。`Updates::show` 不在独立桌宠或更新包已就绪时显示这条本地提示。

## 可移植活动包

共享源码使用目录图，分发使用可编辑的 [.smlpack 插件](plugins.md)。[插件仓库](../src/plugins.rs)写入用户目录并原子切换索引；[解包器](../src/bundle.rs)只在内存中解析白名单成员。管理器与 MCP 复用同一个执行器。[运行监控](../src/monitor.rs)记录最近五步和阶段时间线；只有显式传 `cache_frames:true` 才在进程内缓存最近 8 张识别区图像，不写入磁盘。[兼容模式](../src/repair.rs)把可恢复的识别异常交给调用方，修复候选隔离存放。

管理器默认打开监控页。启动时异步检测 Yomori 主控与通道。后续每 5 秒用独立的只读请求刷新，不占用前台操作槽。手动操作开始时丢弃旧请求的接收端，避免迟到的快照覆盖新结果。离线时撤下实时操作。

监控页以只读方式集中展示 Yomori 通道状态、前台窗口、当前运行任务（运行中提供紧急停止入口）以及 SML 活动包运行记录，完整窗口与已启用日常清单放在通道详情中。正常结束和手动停止的历史记录默认折叠，运行中和异常记录直接显示。标准模式下停止队列与执行活动仍需确认。实时通道与 `local/targets.json` 中的别名合并进入活动目标选择器。设置页提供辅助活动脚本、插件打包与通用 MCP 配置，不重复管理 Yomori 日常脚本或通道列表。

社区的“发现”按索引中的 `activity_name` 展示活动，“我的活动”优先采用本机名称。发布名称属于根图，修改它会改变图摘要。本机名称按包 ID 和图摘要保存，不随归档导出。监控仅在二者均匹配时使用当前名称。无名脚本仍可由 `event_catalog` 枚举和作为模块调用。

社区按 `game_name` 分组，按 `start_date` 降序显示。两个字段均为可选的发布元数据，不参与窗口选择。监控只为支持取消、仍在运行且未过期的记录提供“停止本次”。执行器按运行 UUID 检查取消请求，保留输入释放、流关闭和异常回执检查，不通过本次取消触发慢系统重试。

读取活动包运行记录时，若 `running` 记录超过 15 秒未更新，监控会将其标为 `stale`。这只表示记录过期，不能据此认定任务已停止或输入已释放。

快慢交接默认开启，显式关闭的用户设置优先。便携目录中的 PI 项目配置使用相对路径。只有运行 `install` 才将当前 EXE 注册到用户级 PI 配置；`setup` 只合并指定项目。两者不登记游戏窗口、不修改活动摘要授权，也不启动主控。

本机游戏资料保存在 `local/game-guides.json`，除 `screens`/`keys` 外可选保存纯文本 `notes`（用于沉淀核实过的配队、装备搭配或解谜要点），与图摘要、导出包和授权隔离。`guide_search` 提供只读联网搜索（`query`）与单页纯文本抽取（`url`），所有外部内容均标记 `untrusted_external: true` 与 `input_authorized: false`，阻断回环/内网地址 SSRF，遇验证码或访问受限时直接返回受阻而不绕过。监控页按 `Connected`、在线且就绪三个条件统计通道，不以主控响应代替通道连接。桌面端可显式调用 PI CLI 修复副本，禁用其内置工具、扩展和 MCP，限制请求和响应各 512 KiB，超时 120 秒。修复结果与已有 Agent 一样交给 `event_repair` 校验。监控按目标、运行编号和基础摘要关联候选；启用前核对最近的只读复验及候选身份。

读取慢系统交接时，程序按候选编号重新校验候选文件、当前原包、包名和运行摘要。候选文件缺失、损坏或原包已变化时，返回 `proposal: null` 和 `proposal_unavailable: true`，不改写历史记录。只读复验和启用时仍需各自重新校验。

每个源码包只有 `event_packs/<id>/graph.json`，小于 256 KiB。包名为 1–128 个小写 ASCII 字母、数字、短横线或下划线。目录和文件不能是链接。

活动包可以只覆盖一个阶段，随时可上传。将当前流程能确认的停止点设为终点（`next: []`），不必为未解锁关卡或自愿跳过的奖励添加占位动作。上传说明写清已覆盖的步骤、停止原因和验证方式。后续解锁后可继续扩展。`event_catalog` 的 `installed` 和 `rollback` 分别表示本机是否已安装插件、是否有版本可回滚，不表示游戏进度。流程到达终点也不代表整个活动已完成。

- `entry` 可写一个起始节点 ID。实机图有多个起始画面时，可写 2–8 个不同点击节点的 ID，例如 `"entry": ["click_skip", "open_menu"]`。入口没有优先级，采集区域覆盖全部入口及其锚点。两张新帧必须唯一命中同一入口，否则停止。命中后只接受该节点的 `next`，多入口图不支持连续模式。
- `nodes` 最多 256 个，节点 `id` 唯一，`next` 只能引用存在的节点。无后继的确认终点不带 `skill`。离线技能只是标签。
- 实机图还需 `size: [宽, 高]`。除 `call` 外的节点都要有 `region: [x, y, 宽, 高]` 和该区域逐行 RGB8 字节的 `sha256` 小写十六进制摘要。区域每边为 8–512 像素，使用客户区左上角为原点。普通点击使用 `skill: "click"` 和客户区内的 `click: [x, y]`，必须有后继。
- 对动态背景上的白字，可在视觉节点显式设置 `white_text: true`。区域至少 32 × 12，点击必须落在区域内。按行把每个像素的 RGB 三通道都不低于 200 记为一个字节 `1`，否则记为 `0`。两类像素各不少于 `max(64, floor(面积 / 20))`。摘要依次覆盖 ASCII `white_text_v1`、宽和高（各为小端 u32）及轮廓字节。双帧仍须精确匹配，不识别文字含义，不自动从 RGB 切换。
- `anchors` 可添加最多 3 个辅助区域（全部命中）。每项包含 `region`、`sha256` 和可选的 `white_text`、`mask` 或 `template`，矩形不得重复。`any_anchors` 可添加最多 6 个可选辅助区域（同一帧内至少命中其一），允许在同一 `region` 上声明不同 `(sha256, white_text)` 候选（例如同一按钮位置的多态文案），但禁止完全重复项。白字主区域的点击须在框内，辅助区域不要求包含点击点。主区域、全部 `anchors` 与任一 `any_anchors` 须在同一帧命中，连续两张新帧须唯一命中同一节点。悬停复核、旧页判断和交接后的原节点检查沿用同一规则。执行循环按当前步骤的候选后继与前一节点动态计算最小外接矩形（ROI，覆盖 `region`/`anchors`/`any_anchors`），交接后仅采集当前节点区域，避免每帧拷贝整张活动图包围盒。`event::audit` 另在 `event_context` 与 `event_record` 中静态检测点击后鼠标指针（20 × 24 像素）与直接后继节点锚点的重叠风险（`code: "cursor_overlap_next"`）并以 `warnings` 提示。
- 每个 RGB 区域可用一个 `mask: [u, v, a, b]`。从该区域左上角偏移 `(u, v)`，排除宽 `a`、高 `b` 的矩形。宽高须为正，遮罩不能越界、覆盖点击点或超过区域面积的一半，且至少保留 64 个像素。SHA-256 依次覆盖 ASCII `rgb_mask_v1`、区域宽高、`u`、`v`、`a`、`b`（六个小端 u32）和逐行未遮挡的 RGB8 字节。不带遮罩时沿用原摘要。
- 固定位置匹配可使用 `template`，面积为 256–16384 像素，不能同时使用白字或遮罩。`edges_v1` 保存每个 2 × 2 亮度块的水平和垂直差分，奇数边复制末行或末列。`sha256` 覆盖 ASCII `edges_v1`、小端 u32 宽高及逐行 i8 特征字节。模板拒绝低对比样本，余弦相似度阈值为 0.99。模板输入节点必须另配精确辅助区域，点击必须在主框内。
- `game_observe` 可带 `template_reference`、`template_size`、`search_region` 和可选 `template_scales`（0.5–2.0，最多 8 个）。逐像素搜索，两帧均唯一命中同一位置才报告匹配。每帧累计候选数乘参考面积不超过 6400 万。搜索不触发输入。
- `game_observe` 也支持纯 Rust 通用 `color_blob`（RGB `0–255` 或 HSV `H: 0–360`、`S/V: 0–255`，支持红色色相环绕 `h_min > h_max`）四连通域质心定位：可限制 `search_region`（像素预算 ≤ 4,194,304）、`min_area`/`max_area`、`aspect_range`、`min_fill_ratio`，按 `select`（`largest`、`nearest_center` 或 `unique`）筛选，并经连续两张新帧核验质心漂移不超过 `max_drift_px`（默认 4.0 像素）。结果只读，不授权输入。
- `game_observe` 支持纯 Rust 通用 `minimap` 小地图朝向角估算：在 `[inner_radius, outer_radius]` 环形采样区内按 RGB/HSV 颜色掩码运行圆均值（`mode: "cone"`，以合成矢量长度作置信度）或 72 扇区径向峰值（`mode: "radial_peak"`，适用于带圆底的指向箭头）估算罗盘朝向 `heading_deg`（`0°` 向上/正北、顺时针递增，均匀环形噪点因置信度过低自动拒识），默认开启 `exclude_target_mask: true`（在提供 `target_blob` 时自动对目标颜色像素做 2 像素膨胀掩码排除，避免大路标反锯齿边缘污染朝向像素），可选附带 `target_blob` 同步返回路标方位角 `bearing_deg`、像素距离 `distance_px` 与最短带符号转向角 `turn_error_deg`（`(-180°, 180°]`），并经双帧角度漂移复核（默认 `max_drift_deg <= 8.0°`）。结果只读，不授权输入。
- `ocr_language` / `ocr_engine`（`"auto" | "onnx" | "winrt"`，默认 `auto`）在观察或等待时启用本地 OCR，并支持可选 `ocr_scale: 1 | 2`（省略时 ≤ 512 × 512 自动 2× 放大、更大区域默认 1×；显式 `ocr_scale: 2` 支持最大 2048 × 2048 区域）。`winrt` 使用系统内置 `Windows.Media.Ocr`（零额外文件）；`onnx` 使用[纯 Rust ONNX OCR 模块](../src/ocr_onnx.rs)经 `ort` + DirectML GPU（不可用时自动退回 CPU）运行 PP-OCRv6 小模型（`PP-OCRv6_det_small.onnx` + `PP-OCRv6_rec_small.onnx`，内置多语言字典，可省略 `ocr_language`，首次按需从官方 HTTPS 镜像下载并做 SHA-256 校验，仅缓存到用户目录 `%LOCALAPPDATA%\SaveMyLiver\models\ocr\ppocrv6`，不入仓库且不依赖 Python）；`auto` 在本机用户目录已缓存模型时优先走 `onnx`、否则无缝回退 `winrt`。小区域（≤ 512 × 512 且未传 `ocr_query`/`ocr_queries`）沿用词/框级双帧严格一致（偏差 ≤ 2 像素）返回 `text`/`boxes`/`lines`；省略 `region`（全屏）、大区域（> 512 像素）或传入 `ocr_query` / `ocr_queries`（1–16 项）时采用 CJK 忽略空白的规范化匹配与行级双帧稳定性过滤（中心漂移 ≤ 4 像素），返回 `ocr_engine_used`、`lines` 与 `matches`（含窗口像素坐标 `window_rect`/`center` 与相对于窗口尺寸的 `[0..1]` 归一化比例坐标 `norm_rect`/`norm_center`，可直接与缩放后的 `game_view` 画面对齐）。结果仅供参考，不能授权输入。
- `game_observe` 传 `auto: true`（可选 `frames: 2–32`，默认 8）采集 2–32 帧，合计不超过 9600 万像素。8 × 6 网格报告彩色变化率，灰度签名估算整体变化。超过 512 像素的区域选取局部样本。`probe` 和网格坐标相对采集区，`selected.region` 使用窗口坐标。按 RGB（可自动遮罩）、白字、模板、可选 OCR 的顺序选择与首帧比较全部通过的方法；没有可用方法时返回 `none`。分数表示样本通过率，不是识别准确率。
- `event_record` 逐站采样并生成待审草稿，不监听键鼠、不发送输入、不安装。`base_size` 仅用于映射取样框，新分辨率须重新取样并审阅摘要。执行器不缩放已批准的落点。
- [离线示教](../src/demonstration.rs)处理已发生的操作，不订阅实时输入。[存储](../src/demonstration/store.rs)按摘要读取和保存白名单记录；[转换](../src/demonstration/draft.rs)检查整条时间线，再调用 `event::validate` 和 `event::audit` 生成单图草稿。依赖检查禁止示教模块直接或间接调用窗口、Yomori、输入派发和活动包安装。导出方的回执和区域摘要无法证明来源可信或业务目标已达成。
- 仅 `click` 和 `click_handoff` 可选 `preposition: true`。执行时先在独占租约内移动到同一落点，再用两张新控制帧复核原节点。任一帧不匹配就停止，不按下。只读演练不会移动鼠标，无法验证悬停效果。默认不预移动。
- `atomic_click: true` 要求 `preposition: true`。按 Yomori `6570f51` 窗口输入 v2 协议，实机在移动前按当前连接代次查询 `capabilities`，要求落点反馈、原子点击、60 毫秒保持能力及对应控制帧同步路径。核实移动回执和双帧后只发送一次原位 `click`。校验租约、按下前位置、输入序号、释放时间和中断状态。后续 D3D11 控制帧或 GPU 控制 PNG 携带 `after_input_sequence`，不替代递增帧或归还确认。能力缺失、落点不符或回执不确定时停止，不回退到独立按放。未启用时保留旧行为。
- 已知过场使用 `skill: "wait"`，有后继但不带 `click`。双帧确认后消耗一个步骤，不发送输入。持续读取新帧，最多跟踪 15 秒，过场消失后须双帧确认允许的后继。未知画面不能用 `wait` 跳过。
- `click` 和 `click_handoff` 都使用窗口客户区原始像素坐标，不使用缩略图坐标。默认由 SML 在按下成功回执后保持 60 毫秒再释放左键；按下回执不确定时立即尝试释放并停止。原子点击由代理计时和松开，SML 不再单独发送按放。两种路径都不补点，松开后直接取新帧。
- 只探索一步时，使用 `skill: "click_handoff"`、客户区内的 `click` 和 `next: []`。它是交接动作，不是确认终点。松键后再观察两帧，返回原区域是否匹配，结束整次运行，不返回父模块继续点击。离线回放只记录交接意图，不模拟真实画面变化。
- 功能键与按键交接使用 `skill: "key_handoff"`、`key` 和 `next: []`，不带 `click`。支持 `f1` 至 `f12` 以及常见游戏按键（`esc`、`enter`、`space`、`tab`、`backspace`、`up`/`down`/`left`/`right`、`w`/`a`/`s`/`d`、`e`/`f`/`q`/`r`、`0`–`9`）。按下后保持 60 毫秒再松开，用于游戏轮询输入，不是双帧复核的等待时间。松开后的观察和停止规则与单击交接相同。
- `budget` 为动作次数，离线最多 512，实机执行与 `event_repair` 候选校验统一在 `standard` 模式最多 32、`full` 模式最多 512。实机发起新点击前还检查运行超时（`standard` 默认 60 秒，`full` 默认 300 秒，可由 `timeout_secs` 在 1–600 秒间指定）。活动包摘要来自解析后重新序列化的图，不包含本机配置。`standard` 模式下变更规则、坐标或图像指纹需重新审阅。

匹配不理解画面含义。避免可变数值、单色背景和账号信息。普通 `click` 从收到释放回执后计时，默认 2 秒；`wait` 从确认过场后计时，默认 15 秒。仅这两类实机节点可用 `transition_ms` 指定 100–15000 毫秒的切换期限。执行器持续获取新帧，不固定等待。旧节点仍唯一匹配、或处于切换期限内的过渡动画空窗帧（未命中任何已知节点）时只观察，不补点。允许的同一后继必须在期限内完成双帧确认，第二帧迟到也会停止。歧义、非预期已知状态、入口未知画面或旧页返回均立即停止。超时不强行中断正在进行的采集调用。

### 将活动包用作模块

[复用示例](../event_packs/reuse/graph.json)中的调用节点只有 `id`、`call: {pack, digest}` 和非空 `next`。调用节点只能作为入口或唯一后继，不参与画面匹配，也不发出输入。[模块解析器](../src/modules.rs)在打开窗口前检查全部依赖的摘要和尺寸。含根包最多 32 个包、8 层，禁止递归。每次运行最多调用 256 次。

离线回放最多接收 1,026 帧：最多 512 个动作各用一帧，最多 256 次模块返回和一次根图结束各用两帧。回放容量不改变实机动作预算、模块调用次数或栈深度。

执行器只识别当前包。模块动作同时扣减本层和所有父层的预算。子包终点经双帧确认后，执行器返回调用节点的 `next`，读取新帧继续。所有模块共用同一目标、帧流、锁和停止标记。只批准根包不授予子包独立运行权限。

## Yomori 对接

SML 通过实时探测运行中 Yomori 主控的 `tools/list`，同时兼容**旧版租约协议**（`yomori_window_frames_open`、`yomori_window_screenshot`、`yomori_window_input`、`yomori_conditional_queue`）与**新版 10 工具协议**（`yomori_screenshot`、`yomori_frames(action="open")`、`yomori_input`、`yomori_window`、`yomori_stop`、`yomori_tasks`、`yomori_scripts`、`yomori_config`）：

- **抓帧、显存优先、零 Token 等待与动态目标解析**：[帧源](../src/frames.rs) 默认使用 `transport: "auto"`。在 Windows 上支持新版 `yomori_frames(action="open")` 时，优先走 **D3D11 零拷贝共享显存帧流**（自动从返回结果读取 `adapterLuid` 初始化 [显存读取器](../src/gpu.rs)）。只有未启用严格模式的 `auto` 兼容客户端才可能在只读观察失败时改用 `yomori_screenshot`。项目配置要求 D3D11；实机操作遇到取帧失败时停止，不允许截图回退。活动执行（`event_watch` / `event_execute`）、观察（`game_observe`）、只读等待（`game_wait`）以及给 Agent 看图的 `game_view`（含局部 `region` 裁剪、多 ROI `regions` 拼图与可选 `exclude_cursor` 透传）均优先走显存读回——其中 `game_view` 从显存读回后在本机采用双线性缩放（Triangle）和快速 PNG 或纯 Rust JPEG（`image` `jpeg` 特性，`format: "jpeg"`、`quality: 30..=95`、`max_width: 160..=3840`）编码返回并附带平均亮度 `mean_luma`。`game_wait` 在本机显存帧流内轮询 `not_black`、`stable`、`changed`、`anchor`（`pack`/`packs`/`region+sha256`）、`color_blob` 或 `ocr_contains`（支持 `ocr_scale: 1 | 2`，返回像素及 `[0..1]` 比例坐标），轮询间隔 `poll_ms` 支持 50–15000 毫秒、超时 `timeout_secs` 支持 1–600 秒（等待休眠按 ≤ 250 毫秒切片检查 `STOP`），经 `confirm_frames`（默认 2 帧）确认后返回，不消耗模型中间截图轮次，传 `include_image: true` 可复用最终整帧或按指定参数返回图像。`game_observe` 另支持 `regions` 一次双帧批量采样 1–32 个区域、大区域/全屏 OCR 定位及 `auto: true` 多帧分析；执行器通过 `Cursor::step_area` 与 `Source::set_area` 动态缩小每步显存拷贝矩形。所有窗口工具均支持免 `local/targets.json` 直接按 `channel`（名称或 ID）与可选 `process_exe` 解析目标并通过 `yomori_window(action="list")` 自动获取客户区坐标和尺寸。
- **双协议输入与安全释放**：v1 `yomori_window_input` 使用独占租约和控制帧绑定。直接原子点击与活动点击共用回执校验，逐次核对租约、落点、中断标志、时序和递增序号。v2 `yomori_input` 按通道派发，按需置前窗口并换算客户区坐标。输入会推进主控输入代次；活动执行器在成功后释放旧 DXGI 共享纹理句柄，复用 D3D11 设备重开帧流。直接输入的 v2 调用失败时保留未决标记，主控支持时请求 `yomori_stop`，不停止队列。
- **职责边界、脚本交接与主控拉起**：副会话通道、每日脚本安装与任务队列配置全部归口 Yomori 主控；未启动主控时可通过 `yomori_launch` 自动从标准安装路径拉起。SML 专注声明式活动自动化与活动包社区，不维护第二套每日配置或脚本预设；除 `game_targets(include_yomori_tools:true)` / `yomori_call` 透传外，提供 [脚本交接](../src/scripts.rs)（`script_tasks` 只读枚举并隐藏本机路径，`script_run` 仅允许按任务 ID/名称/序号调用 Yomori 中已配置的任务），在移交输入前按 `channel_id` 核查 `STOP`、`input.<channel_id>.pending`（兼容旧版全局 `input.pending`）与通道级独占 `dispatch.<channel_id>.lock`，支持启动前显存双帧 `pre_check`、结束后 `post_check`（核验假完成）、超时自动停止、`stop_script_only`（向支持的主控透传以尽量保留游戏窗口）、画面静默卡死检测（`stall_timeout_secs` / `stop_on_stall` / `stall_threshold`）、可组合多规则只读 D3D11 显存双帧 `stop_watch`（支持 `stop_on_match: false` 仅返回 `stop_watch_alert` 不杀脚本，OCR 支持 `ocr_scale`），在结束/停止时附带 `remaining_windows`，并在 `status` 中附带 `active_windows`、`input_locked`、脱敏 `recent_logs` 及可选 `include_image: true` 一次取图。
- **启动与运行证据**：普通启动和巡检共用主控拒绝回执判断，巡检单独持久化交接记录。启动回执不证明任务已运行。[队列策略](../src/scripts/queue_policy.rs)按监控阶段解释空闲快照：等待启动时，常规监控和 `STOP` 分支都不能仅凭空闲确认释放。停止前若复核到目标任务运行，仍按停止回执和后续队列状态判断是否已空闲。
- **停止范围与结果**：`script_run` 未指定通道的 `stop` 只发送一次未指定通道的请求，不推断主控会停止所有通道。[脚本适配器](../src/scripts.rs)的 `request_stop` 和 `status_with_backend` 通过 `reported_state` 复核全局空闲：已上报的通道仍在运行、归属冲突或队列证据不完整时返回 `unknown`，确认通道异常时返回 `abnormal`。两者均不确认空闲，停止请求返回 `stop_requested`。没有通道队列的旧主控仍按全局标志判断。此规则不改变启动预检、指定通道的停止范围或输入授权。
- **通用 MCP 接入**：[MCP 配置模块](../src/connect.rs) 以标准 stdio `savemyliver mcp` 为核心，通过 `mcp-config` 输出通用 `mcpServers` JSON / Claude / Codex / PI 片段，`install` 仅合并已探测到的宿主或显式指定配置文件，`setup` 默认生成项目级通用 `.mcp.json`。

`game_targets` 是只读能力探测。`game_connect` 首次查询按 `target`、`channel`（名称或 ID）或 `channel_id` 选定通道 ID，单通道可省略选择参数。拿到该通道的派发锁后，重新核对原 ID 和连接能力，不按名称改选通道。连接时只复用此时已就绪的通道；需要连接时只发一次请求，再读取状态确认 `Connected`、`mcpReady` 和 `agentOnline`。`full` 模式的断开请求也要先在锁内核对原 ID 和能力。锁只协调遵守同一协议的本机客户端。

SML 默认使用 `standard` 模式，活动执行前核对目标批准的摘要与确认参数，并拒绝通过 MCP 修改目标登记、插件安装、阻塞标记或直调 Yomori。

`daily_update` 分层提供调用说明。初始化只指明入口和安全边界；工具清单声明参数类型；[动作表](../src/scripts/daily_update/contract.rs)统一提供动作列表、离线 `help` 和连接前的参数检查。结果按 `next` 附一条 `hint`，不参与摘要计算，不传给主控，也不代替确认。查看帮助无需 `full`。

用户开启 `full`（完全访问模式）后，SML 放权给用户和已接入的 Agent：
- 跳过活动摘要批准与 `confirm_input` 确认开关，并允许 `event_execute` 省略 `digest`、直接运行修复候选、放宽至 512 步/最长 600 秒及按需关闭循环中止（`ignore_loop`）。
- `daily_update` 把可复用的项目与预设 ID 和本机通道分开。写入前获取全局与各通道派发锁，重新计算库存摘要，核对队列空闲和未决标记。目标通道沿用脚本派发的空闲判断。共享脚本可能影响其他通道，其他通道也须有自己的空闲证据或未指定归属的全局空闲报告。写入后回读；无回执时保留本机交接记录，禁止重复提交。锁只约束参与协议的 SML 客户端。Yomori 的脚本写入接口没有原子比较并交换保证，外部编辑、定时启动和检查后到写入前的竞态仍需避免。参见[首次搭建与增量更新](agent-quickstart.md#搭建或更新每日任务)。
- `yomori_call` 是主控透传接口。Agent 不用它取图、发送输入或调度每日队列。通过 `script_tasks` 核对任务，用 `script_run` 或 `script_patrol` 受控交接。
- [直接输入](../src/window/direct.rs)在派发前检查整批动作的协议要求。v1 分步按下和逆序释放组合键；v2 优先发送原生 `keys` 数组，不支持时使用 `+` 组合键。v2 置前后默认等待 `activate_settle_ms` 60 毫秒（可设 0–500）；若绑定进程，每次发送前都要复核唯一可见前台窗口、原引用、身份及客户区，批次中不重新绑定。纯通道请求不自动选择窗口。`move_relative` 需 Yomori 3.2.20+ 声明支持，不指定 `button` 时不隐式按键。
- `game_input` 在新输入前检查 `STOP`，本地等待每次最多休眠 100 毫秒。停止不阻断释放和关闭租约，也不撤销已经派发的请求。仅本地中断且派发与释放均已确认时不保留本次未决标记。动作及附图参数见[工具手册](agent-quickstart.md#判断当前通道能否输入)。
- 开放 `game_align` 通用视觉伺服视角对准与相机灵敏度标定（需 Yomori 3.2.20+ `move_relative`）：在实时显存/截图帧中用 `color_blob` 或 `template` 定位目标质心，按比例阻尼闭环（含越过死区后反向超调自动减半阻尼、轴向 `xy`/`x_only`/`y_only`、可选按住鼠标键旋转）向 `reference_point`（默认客户区中心）收敛；每次 `move_relative` 后自动重开帧流并采集新帧，进入死区后不发送输入直接做双帧确认；遇到 `target_lost`、`target_ambiguous`、连续 3 步无位移响应（`no_camera_response`）、`max_iterations`、超时或 `STOP` 立即停止。传 `calibrate: true` 可通过已知相对位移脉冲与无固定延时的逐帧收敛采样自动测算推荐 `gain` 与 `invert` 方向并还原视角（适配带惯性缓动的 3D 相机）。`include_image: true` 支持透传 JPEG 与 `max_width`，具体游戏灵敏度与收敛效果需在实机画面核验。
- 开放 `game_navigate` 通用 3D 闭环导航工具（需 Yomori 3.2.20+ `move_relative` 与 `key` `hold_ms`）：纯数据驱动，不含任何游戏专属颜色、图标或键位预设，提供三种模式：`turn_to_heading`（按小地图朝向角转向指定罗盘角或路标方位，带 0°/360° 跨零最短角与超调阻尼，默认开启 `exclude_target_mask: true` 排除路标像素对朝向的干扰，传 `calibrate: true` 可自动测算每度位移 `deg_gain` 与 `invert_x` 并还原视角）、`minimap_approach`（先对准路标方位再按距离比例短按前进键 `move_key`，支持 `minimap.target_min_radius`/`target_max_radius` 环形掩码剔除中心玩家箭头与方形角标干扰，并结合小地图边缘贴边判据 `rim_radius_px` 与帧变化量 `min_scene_change` 区分真卡墙与远距贴边前进，可选开启 `unstuck_keys`/`unstuck_hold_ms`/`max_unstuck_attempts` 在首次卡墙时交替侧移脱困后重新对准，含到达死区双帧确认）、`beacon_approach`（将屏幕空间 `color_blob`/`template` 3D 信标居中并前进至面积/宽高阈值或 `stop_on`，结合 16×12 粗粒度场景帧变化量 `min_scene_change` 避免恒定尺寸 HUD 任务标正常前进时误报卡死，真实卡墙无画面位移仍报 `stuck`）。三种模式均支持可选视觉 `stop_on` 触发条件（双帧确认即停）、`walk_stall_limit`（0–20）及 `include_image: true`（透传 JPEG 与 `max_width`）；每次输入后均重开帧流重新观察，遇到朝向/目标丢失、无相机响应、卡死、超时或 `STOP` 立即停止并沿用 `input.pending` / `yomori_stop` 保护。具体 3D 游戏场景的收敛与脱困表现需按实际画面实机核验。
- [信标匹配](../src/window/align.rs)把像素面积与诊断值 `metric` 分开传给[导航循环](../src/window/navigate.rs)。色块使用连通像素数，模板使用缩放后的匹配框面积；模板相似度只用于识别与诊断。到达和 `stop_on` 各自检查相邻两帧，不跨条件累计，也不在确认期间派发移动。
- [条件等待](../src/window/wait.rs)在循环开始时确定截止时间。到期不再轮询，已发出的取帧或识别调用不强制取消。`frames` 计入返回的帧，逾期结果不覆盖上次有效观察，也不确认成功。超时和停止后不为附图重新取帧。参见[按需查看窗口](agent-quickstart.md#按需查看窗口)。
- 开放 `game_target`（`action: "save"|"remove"`）管理 `local/targets.json`，`plugin_manage`（`action: "community_list"|"community_install"|"save"|"promote"|"rollback"|"uninstall"`，其中 `community_list` 在 `standard` 模式下也可只读查询官方或指定社区目录）管理与从社区安装声明式活动包插件，以及 `admin_state` 查询/切换访问模式与清理本地 `STOP`/`input.pending`/`pending.json` 标记。
- 只读观察与等待工具（`game_view`、`game_wait`、`game_observe`、`event_handoff`）不占用通道派发锁，也不因每日队列运行中或存在未决标记而阻塞；`game_view` 支持 `format: "png"|"jpeg"`、`quality`、`max_width`、`full_resolution: true`、单边最大 4096 像素的原始分辨率 `region` 裁剪及 1–8 个 ROI 的 `regions` 拼图。

无论处于何种模式，SML 均不回退到主桌面全局键鼠、不读取账户凭据、不绕过反作弊，也不在活动包中执行代码。通道级进程间锁（`dispatch.<channel_id>.lock`）与未决输入标记（`input.<channel_id>.pending`）按副会话隔离并发写操作，互不阻塞其他通道。参见[本机接入](agent-quickstart.md)与[恢复说明](evidence-memory.md)。

## 本地闭环与复用边界

CLI 和 MCP 共用工具分派和活动计量。常驻 MCP 复用进程内 ONNX 会话；WinRT 按线程缓存最近成功创建的语言引擎。一次性 CLI 不跨进程复用。联合 OCR 观察复用只读通道检查和第二帧，不缓存输入许可。小地图接近循环仅用非边缘钳制的有效进展估算步速，预测只能缩短下一步。

多包入口比较只读且不跨游戏。显式连续模式在同一根图、租约和帧流中消耗交接动作预算，再回到入口；不重建游标，不清空循环历史。默认交接、模块交接和离线回放仍以单段为界。详见[跳过剧情](plugins.md#按游戏跳过剧情)和[活动计量](evidence-memory.md#比较活动开销)。
