# SaveMyLiver 架构与执行边界

SaveMyLiver 是一个基于 MCP 和 Agent Skills 的**多游戏活动探索与可进化脚本框架**。现成 AI Agent（Codex / Claude Code / Antigravity / Pi）在顶层负责理解新活动画面、因果反思与编写脚本；SaveMyLiver 在中层提供统一 MCP、声明式状态图与微算子高速执行器（`event_run`）、双帧防闪烁模板质检与记忆演进；游戏截图和键鼠派发由底层独立载体（Yomori）完成，底层载体零反向依赖。

发行包、命令和 Python 模块统一使用 `savemyliver`（含 `savemyliver mcp` 统一 MCP 启动子命令），源码位于 `src/savemyliver/`，默认仅依赖 5 个纯轮子轻量核心包（模板匹配内置纯 NumPy 回退，OpenCV 为可选 `--extra vision` 扩展）；仅需日常队列与 AI 单步探索的用户也可零 Python 直连 Yomori 内置 HTTP MCP。安装与入口检查见 [Agent 快速操作手册](agent-quickstart.md)。

## 架构概览

SaveMyLiver 采用领域驱动设计（DDD），以一个 Python 包、一个 CLI 和一个统一 MCP 服务交付模块化单体。AI 帮玩家完成每日任务和限时活动：成熟日常交由底层载体运行既有专用脚本，新活动由 AI 通过统一 MCP 探索并沉淀为 `graph.yaml + skills/*.py` 高速活动包。遵循[多游戏活动 MCP 标准](operations/game-mcp.md)。

| 业务边界 | 当前实现入口 | 由谁决定 |
| --- | --- | --- |
| 活动目录 | `catalog/manifest.py`、`catalog/registry.py`、`catalog/scaffold.py`、`catalog/audit.py`、`catalog/policy.py` | 校验活动包契约、文件摘要、兼容条件与 L1 索引长度，生成 `graph.yaml + skills/` 骨架，执行离线交付审计与对抗回归。 |
| 知识、模板与反思 | `knowledge/`（含 `ui_templates.py`、`reflections.py`、`evidence.py`、`memory.py`） | 保存抗闪烁模板、UID 遮罩切片、跨用户因果反思（`reflections.jsonl`）与原始证据。 |
| 运行编排与快跑引擎 | `orchestration/graph_runner.py`、`orchestration/simulation.py` | 本地毫秒级执行 `graph.yaml` 状态图与 `skills/*.py` 算子，遇未知画面热移交回 Agent；`simulation.py` 提供离线 `demo`。 |
| 执行控制 | `execution/` | 维护 `runs/locks/` 跨进程窗口互斥锁、帧时效与动作预算。 |
| 统一接口与后端适配 | `interfaces/game_mcp.py`、`backends/` | 向上暴露统一 MCP 工具（含 `game_launch`、Yomori 日常队列 `daily_tasks` 及按游戏过滤的脚本 MCP 桥接 `script_mcp_tools`/`script_mcp_call`），向下将动作路由至 Yomori 或可选的单游戏脚本回环 MCP。 |

新增行为由负责该规则的模块维护。比如新活动要识别领奖按钮，应在活动包定义目标和领奖成功条件，复用知识模块匹配模板，不在后端适配器添加游戏分支。以上是职责边界，不要求每个边界建一个服务或目录；每项功能只有一个实现位置。

### 实现与迁移规则

- 根包只保留 `__init__.py` 和 `__main__.py`。CLI 命令放在 `commands/`，供外部客户端调用的 MCP 工具放在 `interfaces/`。两者调用领域模块，不复制业务规则。暂停开发的实验拆出到独立仓库管理，不放入 `src/savemyliver/`。
- 替换设计时，在同一变更中迁移实现、仓库内调用方、启动配置、测试和文档。删除旧实现、转发模块和失效示例，不为过去的导入路径维护第二个入口。
- 模块改名不等于数据迁移。SQLite 表、历史证据、活动记忆和窗口锁协议不随源码目录移动。活动包内容变化时重新索引并复核摘要，不改写历史证据。

目录维护按三条规则验收：

- **找得到：** 用业务概念命名模块；在下方职责表中给出入口，不为尚未实现的功能建空目录。
- **读得少：** 总览说明模块的关系；只在实现旁的 README 写该模块的使用条件、失败行为和限制，不复制整套调用流程。
- **不牵连：** 保持数据协议稳定。迁移模块时，用新路径运行调用方测试，验证原有行为；需要改变行为的工作单独进行。

```text
用户目标
   |
   v
Agent（Codex）：理解活动、查看画面、提出下一步
   |
   +--> 活动知识：game_packs + event_packs
   |       |
   |       +--> registry：索引和生命周期；按 catalog 规则筛选活动
   |
   +--> 离线分析入口：commands.offline
   |       +--> evidence：保存和回看原始证据
   |       +--> memory：维护带证据引用的活动工作记忆
   |       +--> rule_validation + grid_route：比较预测与人工标注
   |       （这三个入口不连接游戏后端）
   |
   +--> 内置模拟任务：orchestration.simulation --> GameContext --> MockAdapter
   |       +--> run_history：保存已结束的运行，不分发任务
   |
   +--> 实机高速状态图与单步探索：interfaces.game_mcp
           --> orchestration.graph_runner (graph.yaml + skills/*.py)
           --> Yomori MCP（四款游戏的通用会话接口）
           --> 未知画面热移交回 Agent + reflections.jsonl 记忆演进
```

MCP、原生后端和 Maa 是执行接入方式，不是必须串联的处理流水线。MaaMCP 仍是后续可选执行器，当前未执行其 Pipeline。项目不实现新的 OCR、底层输入框架、Pipeline 解释器、Gateway 或 GUI。

游戏映射、队列交接和窗口身份校验属于 SaveMyLiver。`execution/frame_session.py` 负责单次授权与取消排空；`knowledge/preview.py` 处理图片；`orchestration/event_context.py` 和 `catalog/preflight.py` 共享静态检查。只复用内容相同的解析和模板编译结果，不缓存匹配结论。Yomori 不接收游戏规则或活动包参数。详见[操作指南](operations/game-mcp.md)。

## 一句话任务边界

旧 Yomori 的任务开关、隔离和恢复在本项目仅可预览；自动写入依赖[稳定任务和条件更新契约](operations/yomori-task-contract.md)。

`daily_guidance.py` 根据主控现状推导首次接入步骤，不用本地路径证明安装或登录。故障隔离只读历史单游终态，绑定端点、计划、队列周期、当前任务快照和证据摘要；预览不签发改动许可，旧恢复记录仅供人工核对。共享日志不授权重试，不能推导对第三方配置的写权限。

`orchestration/onboarding.py` 通过 Yomori 公开脚本目录核对通道与任务引用；`routines.py` 在队列锁下复检计划，用一次性回执防重发，`daily_evidence.py` 仅处理本次脚本日志增量。停止不等日志采集；中断后只展示该计划此前已观察到的消耗风险，不把其他周期的日志当成本次证据。鸣潮由本机工坊解释器加载专用适配器，并与活动共用窗口锁目录。`journey.py` 使用活动包摘要、通道、版本和分辨率隔离现场进度；阶段性结算不授予活动完成或无人值守重放权限。

## 组件职责

每个组件只负责一类信息，避免把“记住了”“预测正确”和“允许执行”混为一谈。

| 组件 | 当前职责 | 不负责的事项 |
| --- | --- | --- |
| Agent 与 Agent Skills | 阅读活动知识、理解画面、规划探索步骤、整理活动包 | 不因历史成功记录而跳过实时检查 |
| `catalog/manifest.py`、`catalog/audit.py` | 校验活动包契约、入口、路径与文件摘要；`savemyliver audit` 对绑定目录内的模板隐私、状态图可达性、微技能静态语法与符号、脱敏切片回归与合成对抗空帧执行独立离线审计（输出 `PASS`/`PARTIAL`/`FAIL`） | 不把自定义 manifest 当作后端原生格式；不动态执行包内 Python；离线审计通过不授予 `verified` 或重放权限 |
| [活动目录](../src/savemyliver/catalog/registry.py) | 索引、搜索和标记失效；[草稿生成](../src/savemyliver/catalog/scaffold.py)和[兼容性判断](../src/savemyliver/catalog/compatibility.py)各有独立入口 | 匹配版本、分辨率和后端不等于授权输入 |
| [模拟任务](../src/savemyliver/orchestration/simulation.py)与[运行历史](../src/savemyliver/orchestration/run_history.py) | 模拟任务核对包摘要、持锁执行内置策略；运行历史保存已结束的运行摘要，沿用 `Registry.history()` 查询 | 不调度第三方任务，不把模拟成功计为实机验证 |
| `knowledge/evidence.py` | 原图归档、帧与步骤关联、历史检索、裁剪、像素和差异 | 不从像素变化推断目标达成 |
| [活动记忆](../src/savemyliver/knowledge/memory.py) | 校验修订和证据引用；与证据库共用[记录格式](../src/savemyliver/knowledge/records.py)。清理预览向[记忆文件模块](../src/savemyliver/knowledge/memory_files.py)查询当前及历史引用 | 不自动跨活动合并知识，不授权重放 |
| `knowledge/grid_route.py` | 网格求解和单步纯状态转移 | 不从任意截图自动生成棋盘 |
| `knowledge/rule_validation.py` | 比较规则预测与带来源的观测标注 | 不进行独立视觉验真，不自动修正规则 |
| `knowledge/ui_templates.py`、`interfaces/game_mcp.py` | 提供四游戏统一观察、绑定 `frame_id` 与窗口互斥锁的受控单步输入、前后帧像素差分诊断与探索防空转提示（`frame_diff` / `advisory`）、只读模板匹配与保存 | 模板匹配、像素差分或输入派发回执不等于活动目标达成；归档帧不能授权实时输入 |
| [窗口控制权](../src/savemyliver/execution/README.md) | 在统一的 `runs/locks/` 目录内按窗口标识互斥 | 不拦截不使用此锁的输入，不确认键鼠已释放 |
| `execution/context.py` 和[模拟后端](../src/savemyliver/execution/mock_adapter.py) | 检查帧、动作预算与模拟挑战完成场景 | 仅用于离线 `demo` 自检 |
| `backends/yomori/`、`backends/script_mcp.py`、`backends/sra/client.py` | 前者通过 Yomori 进程内无状态 MCP 取帧、派发输入与调度 `yomori_tasks`；`script_mcp.py` 为配置了 `script_mcp_url` 的单游戏提供按需回环 MCP 发现与调用（默认过滤底层截屏/键鼠原语并持锁保护）；`sra/client.py` 提供只读 SRA MCP CLI 采样 | `script_mcp.py` 默认屏蔽底层截屏/点击原语；`sra/client.py` 不发送输入 |
| `backends/okww/`、`tools/okww_yomori_task.py` | 本机 OKWW-DualPC 读取绑定窗口的新帧并使用同一租约操作 | 禁止桌面兜底和并发写入 |


## 数据布局与权威记录

活动定义、运行证据和可变工作记忆分别存放。修改工作笔记不应改变活动包摘要。

| 路径 | 保存内容 | 权威性与用途 |
| --- | --- | --- |
| `game_packs/<game>/index.md` | 游戏级精简 L1 触发索引（限 ≤30 个非空行，由 `savemyliver policy` 校验） | `event_context` 自动随包返回的低 token 路由指针 |
| `game_packs/<game>/knowledge.md` | 游戏知识、上游来源、接入状态 | Agent 按需阅读的游戏级背景 |
| `game_packs/hsr/ui-guide.md`、`ui-reference.md` | UI 速查、来源与验证记录 | 显式阅读的游戏知识；未逐项实机验证，未接入模型或导航执行器 |
| `event_packs/<game>/<slug>/` | `event.yaml`、`SKILL.md`、规则、入口和资源 | 活动包定义；所有包内文件参与 SHA-256 |
| `data/events.sqlite` | 活动索引、状态和运行摘要 | registry 数据，不是工作记忆正文 |
| `data/evidence-settings.json` | 证据归档容量上限配置 | 本地容量设置，不影响包摘要 |
| `data/ui_templates/<game>/<slug>/` | 原生像素候选 UI 模板 PNG 及元数据标签 | 视觉匹配素材，不直接授权输入 |
| `runs/locks/` | 跨进程协作式窗口互斥锁文件 | 运行期瞬态锁，进程退出后自动释放 |
| `runs/traces/<uuid>/trace.jsonl` | 模拟执行中的观察、动作和判定 | 通用运行日志 |
| `runs/observations/<uuid>/` | SRA 原图和观察记录 | 原始只读采集来源 |
| `runs/onedragon/` | OneDragon 历史原图、观察和动作记录 | 历史实测来源 |
| `runs/evidence/<run_id>/` | 统一帧、步骤、原图副本和派生图 | 可追溯的分析证据 |
| `data/event_memory/<game>/<slug>/<package_digest>/memory.json` | 条目、证据引用、修订号和历史 | 包外活动记忆记录 |
| 同一记忆目录下的 `GUIDE.md`、`WORKING.md` | 知识与工作进度的可读快照 | 仅导出视图；编辑它们不会更新 JSON |
| `runs/reports/grid-<uuid>.json` | 显式导出的网格回测结果 | 离线报告，不是执行授权 |

活动包内任意文件变化都会改变摘要，并使已有索引失效为 `stale`。运行产物放在包外，不参与包摘要。索引事务先校验全部包；重复 ID 或无效入口会使整批索引不写入。独立拆出的实验项目（如星铁遗器评分与 GameScaling 本地视觉动作实验）以独立仓库和并联 MCP 服务方式维护，不打包进主仓。

## 分析数据流

一次分析循环可以使用以下步骤。它不是自动执行流水线；Agent 或用户需要显式提供来源、标注和判断。

1. **取得观察。** 使用已有 SRA 或 OneDragon 观察文件。离线命令本身不启动截图服务。
2. **保存证据。** 导入原始图像字节，记录来源、上下文、UTC 时间、运行内序号和 SHA-256。
3. **查看画面。** 通过历史、原图、裁剪、像素或差异找到相关信息。`inspect` 返回路径后，调用方仍需实际打开图像。
4. **记录判断。** 将活动知识、进度、失败或假设写入工作记忆，并附证据引用。
5. **检查规则。** 对已明确的网格棋盘提供动作和前后状态标注，再比较预测与标注。
6. **决定下一步。** 规则矛盾时复核标注或规则；证据不足时重新观察。任何真实操作都必须通过单独的实时保护。

证据记录使用 UTC 时间和序号检索。进程内的 monotonic 时间只用于实时控制，不作为跨进程历史时钟。裁剪和差异图是派生产物，不能替代原图。

## 活动记忆的适用性

工作记忆按活动 ID 和包摘要隔离，并检查游戏版本和分辨率。默认兼容条件来自活动包声明，不代表已探测到实际游戏版本。

| 条目状态 | 含义 |
| --- | --- |
| `hypothesis` | 尚待确认的假设；允许没有证据引用 |
| `observed` | 记录人判断已经观察到的事实；必须附证据 |
| `supported` | 记录人判断得到支持的结论；必须附证据 |
| `refuted` | 记录人判断受到反驳的结论；必须附反驳证据 |

这些状态由记录人显式选择。程序校验证据是否存在、图像哈希及上下文是否一致，不替代人的视觉判断。未知游戏版本不能支持已确认条目。

读取或导出时，程序重新核对包摘要、兼容条件和证据。变化或证据失效会使结果显示 `needs_review`；`context_matches` 仅表示所检查的上下文相符。长期持有的实例不能继续把旧包记忆标为适用，写入前也必须检查包是否变化。

更新使用协作式 OS 锁、修订号比较和同目录原子替换。旧条目保留在历史中，原证据继续受到清理预览保护。不同活动或版本不会自动合并。

## 网格规则验证

首个离线模型是现有网格规则，不是通用世界模型。棋盘由人工或已有识别结果明确提供；程序不新增 OCR，也不猜测未标注的画面状态。

`grid_route.advance` 预测一次按键及其触发的自动移动。规则包括简单路径、全部或顺序收集、通道端口、全局顺时针旋转、快速通道和同色传送。原有 `solve` 与 `actions_for` 接口保持不变，求解仍有节点预算。

| 结果 | 含义 | 下一步 |
| --- | --- | --- |
| `match` | 当前规则预测与输入标注一致 | 保留报告；真实操作前仍需观察 |
| `mismatch` | 预测与标注存在字段差异 | 复核标注、规则或采集时机 |
| `insufficient_evidence` | 缺图、缺标注、重复来源、未知规则或上下文不符 | 补充独立证据或暂不使用模型 |

同一原始观察重复导入，或同一多图观察内的两张图片，不构成独立的前后观察。独立采集的图片即使像素相同仍可用于检查。

报告保留模型标签、棋盘摘要，以及求解器和验证器源码哈希。`success` 只表示本次离线检查是否全部匹配；报告始终返回 `replay_allowed=false` 和 `goal_status=not_evaluated`。代码或规则变更后需要重新回测。

## 活动包生命周期

生命周期与记忆条目状态是两套不同概念。支持某条结论，不会把活动包提升为可重放状态。

| 包状态 | 含义 | 当前处理方式 |
| --- | --- | --- |
| `draft` | 策略尚未完成 | 新建活动包的初始状态 |
| `candidate` | 存在候选流程，实机验证尚不完整 | 可索引和分析，不授权无人值守执行 |
| `verified` | 设计中用于已完成证据审核的包 | 尚无晋升入口；YAML 中的声明按 `candidate` 索引 |
| `stale` | 包变化或被主动标记失效 | 保留失效状态，重新索引不会清除 |

兼容性目前只检查精确游戏版本和分辨率，不推断版本范围。模拟结果标记为 `simulation`。未来若开放晋升，必须绑定包摘要、兼容性、后端能力和重新进入关卡后的实机成功证据。

## 执行路径与安全边界

SaveMyLiver 采用**快慢双系统协作**与**本地自动运行、共享 PR 审阅**的演进模式：

### 状态图与微技能快跑（`event_run`）及单步探索（`game_observe` / `game_act`）

- **单步探索**：`game_observe` 返回最新画面与一次性 `frame_id`；`game_act` 校验实时帧未过期并持 `WindowLease` 窗口互斥锁执行输入，默认在操作后自动重采新画面并附带前后帧像素差分诊断（`frame_diff`：`full_diff_ratio`、`action_roi_diff_ratio`、`likely_no_effect`）与连续无变化/长手动步骤提醒（`advisory`），供独立验真并防止盲目连点。
- **高速脚本执行（`orchestration/graph_runner.py`）**：`event_run` 在同一窗口互斥锁下直接加载 `event_packs/<game>/<slug>/graph.yaml` 状态图与 `skills/*.py` 微技能算子，在本地毫秒级循环匹配模板并派发动作；
  - 命中 `terminal: true` 节点后，另采一帧并使用同一模板、区域与阈值复核；仅唯一命中才标记 `completed`。未确认时移交现场，不重发输入。若动作会切换画面，请将动作与无输入的终点验证拆成两个节点；
  - 连续未命中候选节点、触发可选的连续无变化动作上限（`max_unchanged_actions`，默认 `0` 表示禁用，执行 `skill` 节点会重置计数）、超出触发上限或算子主动调用 `ctx.handoff(...)` 时，立即停机返回 `status="handoff"`、当前现场 `frame_id` 及按字符预算召回的相关历史反思，由在线 Agent 当场解围并增量修补脚本。
- **跨进程 Yomori 日常队列与交互输入互斥**：旧 Yomori 无法原子核对范围和隐藏收尾，本项目禁止通过无条件 RPC 启动。客户端默认通过本机 MCP 查询身份、读取同一主控的 `conditional-queue-v1` 快照，不按版本号或工具名放行。任务 ID 迁移是单独授权的 `prepare`，不在预检中进行。按通道核对完整有序任务及 Keep 收尾并通过条件启动契约后，预留全部 Yomori 通道租约并持久化计划操作号、队列周期和待交接守卫；响应丢失只查原回执，不重发。即使回执报告运行，仍保留输入保护，以防全局队列短暂空闲。只有原主控、原操作和已知运行号匹配的持久终态或明确拒绝才能解除；通用急停不解除未决保护。输入仍须在目标租约内验证队列明确空闲、未跨周期且无待交接守卫。
- **跨用户隐私、记忆提纯与离线审计门禁**：`event_reflect` 导出回归切片（`fixtures/*.png`）时自动调用 `mask_uid` 遮罩画面角落的账号 UID 水印且不覆盖已有同名切片，并支持通过 `supersedes_id` 就地合并压缩历史反思避免流水账膨胀；`savemyliver audit` 对指定活动包目录执行离线契约、微技能静态语法与符号、模板隐私、切片匹配与合成对抗帧零误报审计（始终返回 `replay_allowed=false`、`live_verification_required=true`）；跨用户脚本合入仓库通过 Git PR Review 与 `pytest` 回归测试把关。
- **离线模拟（`savemyliver demo`）**：`GameContext` 与 `MockAdapter` 仍保留用于无需游戏的快速安装自检。

### SRA 只读探测与外部实验并联扩展

`savemyliver sra probe` 与 `savemyliver sra observe`（`backends/sra/client.py`）只做只读状态探测与原图保存，不调用输入接口。

星铁遗器离线评分（`savemyliver-hsr-relics`）与本地视觉小模型实验（`savemyliver-gamescaling`）已拆分为独立实验室项目，通过标准 MCP 与主框架并联挂载，不再放入主仓源码树。

## 验证状态与后续工作

历史实测记录显示，OneDragon 已完成绝区零活动前四案 16 关及奖励领取，其中第二至第四案使用隐藏的独立 Windows 会话。这些历史结果不等于升级后或新增记录链路的重新实机验收。

第一案候选策略已保存，但重新进入只显示“已完成”，尚未取得完整重放证据。证据归档、活动记忆和网格规则验证目前只完成离线验收。

后续工作按以下依赖顺序推进：

1. 核验实际后端的窗口身份、分辨率、坐标、OCR、停止和按键释放行为，并补充契约测试。
2. 将通过验证的独立工具接入通用适配器，同时补齐真实输入所有权和停止失败隔离。
3. 在可重复进入的关卡取得重放证据。
4. 实现证据绑定的 `verified` 晋升与真实重放分发，再扩展其他执行器。

这些工作不属于当前离线命令的能力，也不会在文档示例中自动执行。

## 文档编写约定

项目采用[文档编写规范](documentation-standard.md)，遵循 Microsoft Writing Style Guide 的任务导向、主动表达和事实约束。每轮修改都检查文档影响；确无影响时，在本轮交付说明记录检查范围、原因和实际验证，不强行为用户指南增加流水账。

活动包、历史实测和活动证据跟随 `event_packs/<game>/<event>/`，不放在全局 `docs/`。不属于单个活动的游戏运行记录放在对应 `game_packs/<game>/`。`savemyliver policy` 和 pytest 对活动包结构、目录归属、状态和包内链接执行静态检查。

### 文档同步工作流


文档同步是独立的开发维护路径，不参与游戏执行。工作流位于 `.github/workflows/docs-sync-tonkic.yml`，通过 TonKic 的 OpenAI 兼容接口审阅文档，不再依赖 GitHub Copilot 或 gh-aw 编译文件。

```text
推送到 main → 固定 before/after 提交范围 → TonKic 静态分析
    ├─ 无影响：带理由的报告，不创建空 PR
    ├─ 缺少必要证据：受阻报告，不猜测
    └─ 有影响：白名单内最小修改 → 后置检查 → 独立发布 job 创建草稿 PR → 人工审阅
```

- 工作流仅在推送到 `main` 时按队列串行处理，不把一次 push 等同于一次本地 commit。Agent 分支不再触发生成；人工文档修改仍接受检查。
- `tools/docs_sync.py` 对新分支优先相对默认分支取 `merge-base`（`new_branch_merge_base`），无共同祖先时才回退整棵当前树（`new_branch_full_tree`）；普通或强推使用明确的前后提交。缺少基准对象时停止，不用父提交替代。
- TonKic 审阅 job 只有 `contents: read`；发布 job 才拥有创建分支和草稿 PR 所需的写权限。API Token 只从 `TONKIC_API_KEY` Secret 注入。
- 工作流将 `TONKIC_API_MODEL` 固定为 `gpt-6.2-sol`，不读取同名仓库变量。可用 `TONKIC_API_BASE` 指定兼容服务的根路径，默认是 `https://tonkicapi.xyz/v1`。脚本使用 Bearer Token 请求 `/chat/completions`。
- Agent 只能返回 `README.md`、`docs/design.md`、`docs/evidence-memory.md`、`docs/agent-quickstart.md` 的完整文本；后置检查继续验证提交范围、文件大小、报告字段和本地链接。
- 工作流、检查程序和写作规范不在白名单内；不自动合并或直接推送目标分支。文档内容仍需人工对照具体 PR diff，静态检查不替代语义审阅。
- 工作流不执行项目测试或游戏代码，也不采集 CI 测试结果；报告必须标明项目测试和实机未验证。未来如接入测试证据，必须绑定完整 SHA，并单独审阅权限及检查逻辑。

仓库变量、Secret、启用开关和已验证的发布路径见[工作流配置与验证记录](documentation-workflow.md#当前状态)。

## 相关内容

- [项目入门与当前状态](../README.md)
- [回看证据、维护活动记忆和验证网格规则](evidence-memory.md)
- [绝区零活动历史](../event_packs/zzz/cyber-healer/references/history-background.md)
- [按游戏选择实机后端](operations/game-mcp.md)
