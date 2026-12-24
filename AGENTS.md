# 护肝酱 (SaveMyLiver) 开发约定

SaveMyLiver 是通用的 Rust 游戏 Agent 框架。现成的 Agent 理解目标、编写和审阅活动包。CLI 与 stdio MCP 共用应用层；Yomori 负责独立副会话、窗口截图、输入租约和条件队列。参见[架构与执行边界](docs/design.md)和[使用指南](docs/agent-quickstart.md)。

开发前先读[编码 Agent 开发指南](docs/development.md)。从业务用例和停止条件定位实现，修改前核对调用方和测试。运行 `python -B tools/check_architecture.py`，不新增反向依赖，不通过扩充历史例外绕过检查。经授权交付时用短期分支和非草稿 PR，文档随代码提交，不直接推送 `main`。需要维护者确认的改动不得自行合并。

- 仓库只共享声明式活动包这一种业务扩展。不得加入游戏专用适配器、脚本预设、程序路径、账号、设备标识、私有截图或个人运行记录。用户数据只保存在仓库外的用户目录。
- `event_packs/<id>/graph.json` 是数据，不执行代码。按摘要审阅，不从名称推断授权。日常只提交本机已审阅的完整条件队列，不改用活动工具接管。未知画面、未决回执或存疑的输入释放均停止。
- 模块按目录、识别、编排、证据和传输职责划分。替换设计时同步调用方、配置、测试与文档，不改写历史证据。不要自建底层输入驱动或重复包装聊天客户端。
- 窗口只允许一个输入方，完整释放，不能回退到主桌面、前台或全局键鼠。
- **实机只用宿主直接暴露的 SML MCP 工具，禁止回退。** 观察、识别、等待、输入和脚本交接均由 SML 完成，图片只接收原生 MCP `image` 内容块。先核实 `game_view` 可用且本轮实收副会话 `d3d11` 图片；工具缺失、只有文本、显存链路不可用时停止实机操作并报告，修复直连后重新核验。禁止用 CLI、临时 MCP 客户端、脚本或管道转发，禁止 HTML、浏览器、文件回读、桌面截图、外部录屏、直连 Yomori 或透传截图/输入替代。离线配置诊断不能替代宿主验收。
- **活动留档**：保留原有分轮性能计量。用户授权留素材时，在入口、关键识别、操作前后、关卡成功、领奖等节点用 SML 原生工具保存去隐私截图；连续操作可按时序保留关键帧，有原生短片能力时才录制。素材只存仓库外用户目录，按活动、时间和节点归档，不上传、不制作宣传片，不把素材作为输入依据。无法留档时报告缺口，不改用外部工具补录或重放输入。
- 本机制作工程及其开发记录不属于共享项目。不要强制跟踪忽略目录、提交制作文件或公开相关记录；确需归档时只保存在本机，使用 `--private`。
- 独立副会话的分身查看器默认保持可见，便于用户查看；除非用户明确要求，不发送 `hide` 或主动隐藏窗口。仅通过已核验的副会话后端操作游戏，不把显隐窗口等同于切换或注销 Windows 会话。
- Yomori 主控界面的通道「连接」不需要 MCP 令牌；使用已配置的 Windows/RDP 凭据。主控进程内 MCP 默认关闭，可在「设置 → 开发者」开启。找不到通道时先核对当前主控及其 `config.json`，不要假定通道已删除；通道重建后用 `yomori_status` 或 `game_targets` 确认实际通道。
- 实际输入前确认窗口身份、尺寸、最新帧和目标位置；每次操作后重新观察。静态区域须用递增的新帧双帧复核，不用固定延时替代。显存帧归还确认后才可使用控制帧绑定，不以源序号授权输入。模块仅按包名和摘要调用其他活动包，共享父级预算、目标和帧流。
- 活动包按实际跑通的范围整理，随时可上传。可在当前阶段收尾，不要求全通、领完奖励或等待后续解锁。说明覆盖范围和停止点；模拟不等于实机完成。游戏版本、资源、规则或脚本变动后重新验证。
- 独立活动在根图填写核实过的中文 `activity_name`。自动生成的辅助脚本、示例和内部模块默认省略该字段，不按大小或节点数判断。整理旧包用 `event_organize` 设置本机名称或传空字符串收起，不为改显示名重写旧图。
- 按游戏公告核实根图的 `game_name` 和 `start_date`（`YYYY-MM-DD`）。不能核实的字段省略，不用安装、打包或上传时间替代活动开始日期。
- 不绕过反作弊，不读取账户凭据，不打包上游游戏脚本。
- 子代理仅作探索和核验，使用 default 角色、fork_turns=none；实现与最终验证由主代理负责。
- 禁止本地编译与本地打包：不在本机运行 `cargo build`、`cargo check`、`cargo clippy`、`cargo test`、`cargo run`、`tools/package-windows.ps1`、`ISCC` 等任何编译或打包命令，也不使用 `target/` 产物覆盖本机运行程序。全部编译、Clippy、测试与 Windows 安装包构建均交给 GitHub Actions（`.github/workflows/windows-product.yml` / `.github/workflows/offline-tests.yml`）；实机验证统一从 GitHub Actions 产物（`savemyliver-windows-x64-dist`）或 GitHub / Gitee Release 下载 `SaveMyLiver-Setup.exe`，核验 SHA-256 后安装到本机（`%LOCALAPPDATA%\SaveMyLiver`）实测。
- 本地轻量检查（无编译）：`cargo fmt --check`、`python tools/docs_sync.py links --root .`、`python tools/release/domestic_publish.py check-links`、`python tools/build_community_catalog.py --root . --check`、`python -m unittest tools/release/test_release_pipeline.py tools/test_mail_pack_intake.py`。Rust 编译、Lint 与单元测试交由 GitHub Actions 完成。

- 桌面管理器和桌宠遵循[桌面界面设计准则](docs/ui-design.md)。优先精简常驻文字，保留风险提示；后台刷新不得打断交互。

## 开发提示词自动归档

- 所有编码 Agent 均由主代理按用户开发请求执行一次，无需用户另行提醒或打开网页。首次修改前运行 `python -B tools/roadmap/record.py begin`，保留返回的本轮 ID；运行 `python -B tools/roadmap/record.py goals` 查找所属开发项。不要读取聊天库或其他会话。
- 选定长期目标后，以 UTF-8 标准输入向 `python -B tools/roadmap/record.py plan <本轮ID> --goal <开发项ID>` 登记本机短计划。跨功能时在 plan 和 finish 加 `--related <其他目标ID...>`，不要复制记录或把关联写成依赖。
- 归档前一起检查提示词质量和安全。用户放权、请求依赖上下文或需要改写时，由执行开发的 Agent 结合已确认意图和本轮实际范围拟写简洁、可复用的开发请求，去除闲聊、隐私和无关细节，使用 `--ai-summary`（最多 300 字）替代下面的原文输入方式。不得把 AI 整理当作原文，不虚构需求或验证结论。明确完整且无需改写的请求保留原文。
- 整理提示词时，把它写成可以直接发给下一位开发者的请求。用朋友聊天时的短句说清楚：哪里不方便？希望它怎么做？哪些事别打断？不懂技术的人也应该看得懂。别写“我已完成……”或列改动清单，文件、实现细节和测试结果留在关联记录与复核栏。只整理 AI 摘要，不替用户改原话。
- 成功交付且有开发文件净改动时，交付前执行 `python -B tools/roadmap/record.py finish <本轮ID> --agent <客户端名称> --goal <开发项ID> --files <本轮实际改动的开发文件相对路径...>`，通过 UTF-8 标准输入传入本轮用户开发请求原文。没有对应开发项时以 `--feature <功能名> --title <开发项名>` 替代 `--goal`。不要按技术层或每次请求重复建项。仅传本人本轮变更，排除他人改动和文档。详见[记录范围与示例](docs/roadmap.md)。
- 仅同步 `main`（拉取、合并、提交、推送已有成果及核对同步结果）不建基线、不记录提示词。若同时开发新功能或修复问题，仅记录独立的开发需求，不记录同步指令。
- 不归档问答、讨论、只读检查、单纯复核、仅文档、失败、已还原或用户要求不记录的工作；已建基线时运行 `python -B tools/roadmap/record.py cancel <本轮ID>`。不记录凭据、个人信息、系统指令、工具输出或推理；仅有脱敏概述时加 `--summary`，不得虚构原文或由 Git 反推。通过敏感词、密钥、本机用户路径与个人邮箱校验的记录会自动同步至 `tools/roadmap/public.json` 并在 GitHub Pages 在线路线图公开展示；需仅留本机时传 `--private`，触发敏感过滤的记录绝不写入仓库。缺少基线、无权限或归档失败须如实说明。

## 文档同步

- 每次修改都必须在同一轮检查文档影响并同步对应文档，不等待用户提醒。内部重构或测试修改确无文档影响时，在本轮交付说明中记录检查范围、理由和实际验证结果；不强行为用户指南制造改动。缺少必要同步或检查说明时，任务不得标记为完成。
- 功能、命令、参数、数据格式、依赖、架构或安全边界变化时，更新受影响的 README 和专题文档。区分已实现、已验证、历史实测和计划；缺少证据标记未验证，不把离线测试写成实机结论。
- 遵循 `docs/documentation-standard.md` 的 Microsoft 风格写作规范。用户指南面向人类任务，不记录 Agent 思考过程或工具调用流水账。
- 开发 Agent 同轮更新受影响的文档，获准提交时与代码一起提交。云端 `.github/workflows/docs-sync-tonkic.yml` 只做二次审阅，按 `docs/documentation-workflow.md` 核对 TonKic 审阅、白名单守卫、链接检查和报告。
- 云端文档 Agent 只能在临时工作区验证白名单内的文档建议，不能改代码、依赖、历史证据、活动包或自己的规则、workflow 和校验程序；禁止创建分支或 PR、推送或合并。普通贡献 PR 的审阅流程独立。
- 本地准备和编译不代表已在 GitHub 启用。未经明确授权，不初始化项目 Git、不创建远端、不提交、不推送、不配置线上凭据。
- 交付前核对说明与实现、示例和链接；最终回复列出同步文档、实际检查及剩余限制。

## 版本与发布

- 正常开发不推进项目版本号；版本号变更、发布标签和 GitHub Release 由项目负责人明确决定，不得自行发布。发布非草稿 GitHub Release 后，由 `.github/workflows/gitee-mirror-on-release.yml` 自动触发 Gitee 源码、标签与 Release 附件同步。
