# Yomori 会话适配层

本目录记录 SaveMyLiver 对 `AITNR/Yomori` 的接入说明与适配边界。

> **普通用户提示**：只需从 [Yomori Releases](https://github.com/AITNR/Yomori/releases/latest) 安装成品包、在界面内下载日常脚本并在「设置 → 开发者」开启「本机 MCP 控制服务」，**不需要**克隆 `third_party/Yomori/` 或使用下方维护者专用的 `tools/*-gamer.cmd` 包装脚本（上手步骤见 [Agent 快速操作手册](../../docs/agent-quickstart.md)）。

Yomori 是[独立上游项目](https://github.com/AITNR/Yomori)，源码参考可按需克隆到 `third_party/Yomori/`，不随仓库分发。SaveMyLiver 的适配代码位于 [`src/savemyliver/backends/yomori/observe.py`](../../src/savemyliver/backends/yomori/observe.py) 与 [`src/savemyliver/backends/yomori/region.py`](../../src/savemyliver/backends/yomori/region.py)，通过主控内置的无状态 HTTP MCP 与副会话内的 `Yomori.Agent` 获取原生像素画面并派发受控输入。

## 编排第三方程序任务（维护者可选源码包装）

若你自行克隆了 `third_party/` 下的上游源码并希望通过 SaveMyLiver 包装脚本编排，可用 [`yomori_task_catalog.py`](../../tools/yomori_task_catalog.py) 生成 Yomori 的 `script` 任务清单（普通用户优先使用 Yomori 内置脚本目录，不必使用此生成器）。生成器只写一份新的 JSON，所有任务默认停用，不覆盖正在使用的配置，也不自动启动程序。运行 `uv run python tools/yomori_task_catalog.py --help` 查看选项。

每个本机通道绑定一个独立的 Windows 本地账户（默认按账户名派生 `C:\ProgramData\Yomori\rdp\<user>` 指令桥），同一账户不能复用于多条本机通道。使用双通道并行布局时，可传入 `--channel-id` 与 `--secondary-channel-id` 搭配 `--savemyliver-wrappers` 生成「最多两路并行、2+1 通道内串行」的四项配置（主通道串行运行完整一键日常 `ok-ef-gamer.cmd --close-game --daily` 与 `onedragon-gamer.cmd -c`，仅领活跃度/通行证奖励时可传 `--daily-reward`；副通道先错峰等待 8 秒避免冷启动并发登录冲突，再运行 `sra-gamer.cmd`）：

```powershell
uv run --no-sync python tools/yomori_task_catalog.py `
  --channel-id "<主通道ID>" --secondary-channel-id "<副通道ID>" `
  --savemyliver-wrappers --output "$env:TEMP\yomori-dual-daily.json"
```

请替换实际通道 ID，输出文件必须不存在。**不要直接导入正在使用的配置：设置页导入非空任务列表会替换现有任务，而非追加。** 可对照 JSON 在目标通道手工新增单项，或先加 `--preflight-only` 生成只读 `--check` 预检。各 `.cmd` 入口先经 [`_resolve_venv_python.cmd`](../../tools/_resolve_venv_python.cmd) 解析 `pyvenv.cfg` 直接启动基础 `python.exe`（通过 `__PYVENV_LAUNCHER__` 保留虚拟环境，跳过 Windows `venvlauncher.exe` 跳转壳）；高权限 Yomori 会话下 `sra-gamer.cmd`、`onedragon-gamer.cmd` 与 `cwagent-gamer.cmd` 直接跳过提权包装（单层 Python），`ok-ef-gamer.cmd` 则由 [`yomori_okef_runner.py`](../../tools/yomori_okef_runner.py) 在进程内调用 [`yomori_elevated_exec.py`](../../tools/yomori_elevated_exec.py)（保持 runner + `OK-EF/main.py` 2 层 Python）；非管理员会话下仍通过 `yomori_elevated_exec.py` 在目标管理员账户内提权执行、回传子进程退出码并在代理停止或退出时连带终止提权进程树。不要在已有另一个输入后端时启动自动化。

Yomori 主线（已合入上游 `AITNR/Yomori` `main` PR #6 / #7）在唯一默认部署的 Rust `yomori-agent`（`>= 3.1.0`）会话代理中提供轻量 `mcp_call` 桌面观察与输入原语。控制端与目标账户的代理须同步部署；首次升级后在主控运行 `--deploy-agent` 或在「设置 → 环境预检」点击「部署会话代理」。

升级主控目录到新版 `AITNR/Yomori` 后的连接与配置要点：

- 主控默认并推荐使用上游的 `client_mode="mstscax"`（一通道一 `--rdp-host` 宿主进程，支持多通道并行连接）。新版进程内 MCP 不再依赖 FreeRDP 离屏帧缓冲或 `ycn_rdp` 逐包回执，而是经已鉴权的本地 TCP 通道委托目标 Windows 副会话内的默认 Rust 会话代理（`>= 3.1.0`）直接执行原生物理像素 `BitBlt` 抓屏与 `SendInput` 受控输入，兼容 `mstscax`、`mstsc` 与 `embedded`。
- 新版主控通过程序目录下的 `init-wizard.json` 判断首次启动向导；升级已有主控目录时需完成一次向导或预置已完成状态的 `init-wizard.json`（含 `version=1`）。2026-12-04 `mstscax` 双通道实测：`Gamer`（Session 3，`rdp-tcp#0`）与 `Gamer2`（Session 2，`rdp-tcp#1`）同时在线时，主控常驻内存 `private_mib ≈ 189 MiB`、空闲回收后 `working_set_mib ≈ 72 MiB`（较旧版双路 FreeRDP 内嵌 `734 MiB` 下降约 `545 MiB`）。

2026-12-04 本机双通道（长期主控目录 `runs/services/yomori/controller/`，`decode_backend=software`、`render_backend=software`、`uu_session_fix_enabled=true`）实机核验结果：

- `Gamer`（Session 3）与 `Gamer2`（Session 2）同时保持 `1920×1080` 内嵌连接，`Yomori.Agent 2.1.5` 在线，`GameViewerServer` 保持在控制台 Session 1；三套 `--check` 预检并行返回退出码 `0`。
- `Gamer2` 运行 `sra-gamer.cmd --bootstrap-safe-defaults --run-config SaveMyLiverDaily`（当时版本 `SRA v2.25.1`；同日升级到 `v2.27.1` 后已通过 `--check` 预检）：自动启动 `StarRail.exe`、进入游戏、完成签证/派遣/邮件/每日实训合成与领奖/无名勋礼并退出游戏，耗时 `02:33`，代理回执「正常结束，退出码：0」。
- `Gamer` 运行 `onedragon-gamer.cmd -c`（`OneDragon v2.6.1`）：自动启动 `ZenlessZoneZero.exe`、完成登录与月卡确认、执行日常队列与「实战模拟室 · 赏金专项」体力战斗、领取丽都周纪与活跃度奖励后关闭游戏并释放按键，耗时 `05:55`，代理回执「正常结束，退出码：0」。
- `Gamer` 运行 `ok-ef-gamer.cmd`（当时版本 `OK-EF v2.0.27` `-t 17 -e`；同日升级到 `v2.0.33` 后改用 `--daily-reward` 动态解析为任务 `16` 并通过 `--check` 预检，`yomori_okef_runner.py` 同时对 `OK-EF` 打印 `TaskExecutor:Successfully Executed Task, Exiting Game and App!` 并关游后在 Qt/OpenVINO 析构阶段偶发 `-1` 退出做零码归一，真实任务异常与手动停止不归一）：软件解码下内嵌 `1920×1080` 画面全程保持在线未断连；完成首次协议与鹰角账号登录持久化后，实机自动进入游戏、按 `F8` 领取「日常·寻机启事」奖励与额外礼盒、核对通行证并关闭游戏（耗时 `01:04`，退出码 `0`），随后从干净桌面冷启动复验免登录进入游戏、核对日常与退游闭环通过（耗时 `01:44`，退出码 `0`）。

## 通过 Yomori 启动目标会话

Yomori 是 SaveMyLiver 的会话载体。按[上游通道说明](https://github.com/AITNR/Yomori/tree/main/winui3)选择已有账户的本机通道。只有同时保留主桌面和目标账户的环境才可继续；开启 RDP 本身不等于支持并发。SaveMyLiver 不安装 RDP 解锁组件、不改 Windows 登录策略。

在主控的「通道」页选择目标账户并点「连接」。**界面连接不需要 MCP 令牌**，它使用通道已保存的 Windows/RDP 凭据。连接后可在主控「设置 → 开发者」开启本机 MCP 服务，或通过 `yomori_status` 核对在线通道。

如果主控窗口在启动命令结束时消失，先用资源管理器交互式启动主控端，或由管理员通过独立的交互式 Windows 任务启动，再从另一个终端检查窗口和 `qwinsta`。不要用普通权限终端的 `Wait-Process` 判断管理员主控端是否退出：访问被拒绝不代表进程已结束。验证时应让启动命令和连接命令都先返回，再复查窗口和目标会话。

鸣潮使用 [RustDeskMCP 和 OKWW-DualPC](../okww-dualpc/README.md)，不走 Yomori。

## 备份和恢复通道

Yomori 将通道保存在该主控程序目录对应的 `config.json` 中，Windows 凭据由凭据管理器另存。同一电脑启动不同便携版或测试版时，可能读到不同通道清单。通道突然消失时，先核对当前主控的启动路径和其中的 `rdp.channels`，再判断是否确实删除。日常固定从同一个长期保留的目录启动，不把会话临时目录当唯一副本。

1. 在 Yomori 选择「设置 → 导出配置」。只勾选「远程用户设置」，**取消「一并导出密码」和「任务设置」**，再保存到不会随会话清理的本地目录，例如 SaveMyLiver 的 `runs/yomori-config-backups/`。新增通道或换主控前，另存一份带日期的备份。
2. 恢复前先导出当前通道。导入带有远程用户设置和非空通道列表的文件会**替换整份通道清单**，同时应用文件中的远程设置，不会逐条合并。只缺一条且想保留现有通道时，优先在界面补建，并核对任务绑定；补建会生成新 ID。
3. 确认备份包含要保留的全部通道，再用「设置 → 导入配置」恢复。备份中的空任务列表不会清掉现有任务。恢复后核对账户、通道 ID、连接模式和任务绑定；若界面提示未保存 RDP 凭据，在通道页处理，不填写 MCP 令牌。导入不代替实机复连验证。

## 从主桌面读取目标通道画面

每个 Yomori 通道对应一个独立的 Windows 账户，不绑定某款游戏。可以在同一会话里切换游戏，不需要为每款游戏新建通道。每次切换后，重新核对所用游戏的进程、窗口、尺寸和后端；不要复用上一款游戏的观察或输入目标。

### 为 AI 生成局部识别帧

`yomori_screenshot` 默认返回完整的 `1920×1080` 原始 PNG。拼图等局部任务应保留完整帧用于坐标核验，再使用模块入口生成局部输入。

```powershell
uv run python -m savemyliver.backends.yomori.observe `
  --channel-id "<你的通道名>" `
  --output-dir "$env:TEMP\yomori-observe" `
  --crop 990 155 860 860 `
  --scale 2
```

脚本会校验通道状态、PNG 尺寸和坐标边界，并输出 `full.png`、`focus.png`、`focus-2x.png` 和 `metadata.json`。`focus.png` 是源帧的真实像素裁剪，放大图只改善输入占比，不增加采集细节。拖动坐标仍使用源帧坐标，裁剪原点和尺寸记录在元数据中。

## 主控进程内 MCP 服务

新版 Yomori 主控内置仅绑定本机回环（`127.0.0.1` / `localhost`）的通用无状态 Streamable HTTP MCP 服务（拒绝携带浏览器 `Origin` 请求头或非本机回环 `Host` 的请求；对无状态 `GET` 探测按规范返回 `405`，兼容 `2025-06-18` / `2025-03-26` / `2024-11-05` 协议协商与 JSON-RPC 批处理），通过目标 Windows 副会话内提权运行的默认 Rust 会话代理（`yomori-agent >= 3.1.0`）直接截取原生物理像素画面并注入键鼠/Unicode 文本事件，原生支持默认的 `mstscax` 连接模式。因为操作完全发生在独立副会话（Session 2 / Session 3）自带焦点的交互式桌面上，主控在本机主桌面（Session 1）失焦、被覆盖或切换页面时均不抢占本机键鼠焦点。

主线配置默认关闭 MCP 监听（`mcp_enabled=false`），开启后默认本机免密直连；外部用户（Claude Desktop、Cursor、Cherry Studio 等）可在「设置 → 开发者 → 本机 MCP 控制服务」一键开启并点击「复制地址」，勾选或取消「允许控制」随时切换读写/纯只读模式，直接填 `http://127.0.0.1:23100/mcp/` 即可使用，无需预配令牌或申请短期租约。仅在有本地隔离需求时，才可按需设置环境变量 `YOMORI_MCP_TOKEN`（同时兼容 `Authorization: Bearer <token>`、`X-Yomori-Mcp-Token` 与 `?token=<token>`）；**设置后仅对写工具校验令牌**（`yomori_connect`、`yomori_input`、`yomori_tasks` 的 `start`/`stop`/`enable`/`disable`、`yomori_stop`），只读工具（`yomori_status`、`yomori_screenshot`、`yomori_tasks(list)`）依然免密。若希望本机免令牌直连，请确保 Windows 环境变量及启动脚本中未残留旧 `YOMORI_MCP_TOKEN`（旧版 `yomori-mcp 2.0.0` 强制要求写令牌且不识别 `Authorization: Bearer`，遇到「MCP 写令牌无效」请先升级主控并清理旧环境变量）：

```powershell
$env:YOMORI_MCP_ENABLE = '1'
$env:YOMORI_MCP_PORT = '23100'
$env:YOMORI_MCP_TOKEN = '<可选 Bearer 令牌>'
```

设置 `YOMORI_MCP_DISABLE=1` 可强制关闭服务。

Yomori 面向通用客户端暴露 6 个带安全注解（`readOnlyHint` / `destructiveHint`）的无状态工具，其中 `channel` 参数支持通道显示名（如 `"<你的通道名>"`）、用户名或 ID，仅单通道在线/配置时可省略 `channel` 自动匹配：

- `yomori_status`：查看日常队列运行状态、各通道与代理在线详情（含 `agentImpl`、`agentVersion`、`agentIntegrity`）及最近日志摘要（支持 `log_lines` 指定行数）。
- `yomori_screenshot`：截取整帧 `1920×1080` 或代理端直接裁剪 `xywh` 区域 PNG（可选 `max_width` 等比缩放预览，默认保持 1:1 物理像素），返回 `frameSeq`、`capturedAtMs`、`state` 与 `clientMode`（兼容旧名 `yomori_observe`）。
- `yomori_connect`：无阻塞弹窗发起或断开指定远程通道连接（`disconnect: true/false`）。
- `yomori_input`：无状态桌面输入，支持 `click`、`double_click`、`move`、`drag`、`wheel`、`key`、`type`（中英文 Unicode 文本输入）；必填坐标缺失时直接拦截报错（不回退 `(0,0)`），按键直接接收直观键名或组合键（如 `"Esc"`、`"Enter"`、`"F8"`、`"+"`、`"Ctrl+C"`，同时兼容硬件 `scancode`），`hold_ms` 最长 6 秒并在结束或中止时自动松开。
- `yomori_tasks`：查看任务清单（`list`），直接启动（`start`）/停止（`stop`）Yomori 日常任务队列，或按任务名/序号启用与禁用单项任务（`enable`/`disable`）。
- `yomori_stop`：紧急中止通道当前输入动作并立即松开鼠标键与修饰键，可选 `stop_queue=true` 一并停止任务队列。

在 SaveMyLiver 内部，Agent 不直接裸调底层工具，而是统一接入 [`src/savemyliver/interfaces/game_mcp.py`](../../src/savemyliver/interfaces/game_mcp.py)（配置见 [`.agents/servers/savemyliver.json`](../../.agents/servers/savemyliver.json)），由 SaveMyLiver 自动完成跨游戏路由、`frame_id` 单次消费、`WindowLease` 窗口互斥锁与动作后画面重采；Python 脚本底层辅助封装见 [`src/savemyliver/backends/yomori/observe.py`](../../src/savemyliver/backends/yomori/observe.py)。

2026-12-04 `mstscax` + `Yomori.Agent 2.4.0` 历史实机核验（维护者双通道参考记录）：

- 在主桌面（Session 1）保持其他前台窗口激活的情况下，将两条测试通道（`Gamer` 与 `Gamer2`）接入 `mstscax`（`qwinsta` 均呈 `Active`），8 秒双向 TCP 心跳保持代理持续在线（`mcpReady=true`）。
- 连续完成双通道 `1920×1080` 整帧抓屏（约 `272–362 ms`，含本地落盘校验）与代理端 `400×300` `xywh` 局部裁剪取帧（`49.1 ms`）。
- 在 `Gamer` 通道经 MCP 执行单次左键点击打开开始菜单、再发送 `Esc` 关闭菜单，前后两次抓屏（`frameSeq` `3 → 4`）画面核对一致，本机 Session 1 焦点与鼠标未受影响。各游戏内的复杂活动交互仍须按游戏分别做端到端验图确认。

### 不经过浏览器获取图像

Yomori 原生 `yomori_screenshot` 直接返回 MCP `image/png` 内容块；SaveMyLiver 统一入口 `game_observe` 对整帧默认返回原分辨率 4:4:4 `image/jpeg`（局部 `xywh`、`lossless=True` 或原 PNG 更小时返回 `image/png`）。支持原生 MCP 图像的客户端可以直接接收，不需要保存 HTML 或再截图。

1. 通用外部客户端可直接添加 `http://127.0.0.1:23100/mcp/`（Streamable HTTP）；在 SaveMyLiver 工作区中则直接加载 [`.agents/servers/savemyliver.json`](../../.agents/servers/savemyliver.json) 统一操作四款游戏。
2. 多通道同时在线时显式指定你在 Yomori 中配置的通道名，不要混用两个账户的画面与输入目标。
3. 确认会话收到可查看的图像，而不是文件路径或纯成功回执。工具未出现时先检查宿主的服务器接入和开关状态，不重复截图或盲发输入。

标准 Python MCP 客户端已从运行中的 Gamer 通道连续接收三张 1920×1080 PNG，单次 69–99 ms（含调用、接收和 PNG 校验，不含模型处理）。

### 使用鼠标点击并检查结果

1. 确认目标通道会话在线，并核对游戏账户、PID、路径、前台窗口和新画面。本机 Yomori 预览不必获得焦点；远端窗口若被遮挡、最小化或身份不明，先观察，不盲点。
2. 在 SaveMyLiver 中先调用 `game_observe` 取得最新 `frame_id`，再调用 `game_act`（`action="click"`）；外部客户端直接调用 `yomori_input`（`channel="<你的通道名>", action="click"`）。坐标使用远程桌面原生像素，不使用本机预览缩放后的坐标。
3. 检查操作后的新画面，确认实际游戏反馈。

回执中的 `dispatched=true` 仅表示副会话代理已完成 `SendInput` 派发，调用方必须独立验图。按下并保持的按键在完成、`yomori_stop`、TCP 断连或满 6 秒上限后均由代理在 `finally` 中自动补发松开事件。

以下为早期 FreeRDP 路线的历史实机记录（按原样保留备查）：

2026-11-25 实机验证：本机 Yomori 不在前台，Gamer 内绝区零位于前台；一次鼠标点击使标题页进入登录流程，后续画面显示游戏内签到活动页。没有使用 Enter。该结果不涵盖远端游戏失焦、最小化、会话锁定/断开，也不授予活动自动重放权限。MCP 服务本身尚未集成完整游戏身份守卫，调用方仍须执行身份核验。

### 主控最小化时停止输入

主桌面失焦与最小化不是同一状态。2026-11-25 后续签到操作发现，主控最小化后会暂停全局解码；MCP 可能继续返回旧帧，连接仍显示 `Connected`，重连后也可能没有首帧。`capturedAt` 是复制帧的时间，不能证明原始画面新鲜。不要依据不变的截图连续点击，也不要把无画面变化直接判断为输入失败。

当前操作要求主控保持普通窗口状态，可以失焦，但不能最小化或收进托盘。发现停帧时先调用 `game_stop` / `yomori_stop` 停止输入并恢复主控；如仍无新帧，在核验目标进程后重启同一主控并重连原通道，不建立第二条 RDP 连接。2026-11-25 历史演练通过该恢复流程确认先前的单次签到点击已经生效，随后只关闭奖励确认框，没有重复领奖。

现行无状态 6 工具版 `YomoriMcpServer`（`mstscax` + Rust 会话代理）已移除早期 `yomori_acquire_control` 租约机制，直接通过副会话代理取帧并返回原生帧序号 `frameSeq` 与 `capturedAtMs`；实机最小化长时连续控制的端到端验收仍须按次独立核对 `frameSeq` 递增，不省略后置画面确认。

### 排查主控退出与断线后的停帧

先用 `qwinsta` 检查目标会话，再检查主控进程和 `23100` 监听端口。若游戏进程仍在、Gamer 显示 `Disc` 且端口无监听，查阅便携版 `logs/` 与 Windows 的 Application、RdpCoreTS 事件。保留日志和对应的 Windows Error Reporting 转储，便于定位崩溃。

2026 年 11 月 27 日本地时间（UTC+08:00）的历史故障中，RDP 环回连接在 04:06:58 首次中断。随后重连继续使用自动解码策略，并进入 `software-recovering`。04:07:05、04:07:13 两次因等待关键帧超时而断开。第三次重连到同一阶段时，Windows 在 04:07:23 记录主控 `Yomori.exe` 在 `CoreMessagingXP.dll` 中以 `0xc000027b` 崩溃。Gamer 会话断开，原游戏进程仍在。首次连接中断的触发点及主控异常的具体调用栈尚待确认。

主控仍在线且其他通道正常时，先只重连出现停帧的 Gamer 通道，不重启主控或游戏。若反复等待关键帧超时，可在主控配置切换软件解码（`decode_backend=software`、`render_backend=software`）；2026-12-04 终末地实测软件解码下全程保持内嵌帧稳定不断连。恢复输入前仍须取得新帧并核对前台游戏。

2026 年 11 月 28 日，终末地 `Endfield.exe` 在 Gamer 会话启动后，主控日志记录 `software-recovering` 和连续 5 秒无帧；随后 Gamer 因等待关键帧超时断开，Gamer2 仍连接。游戏进程在断开后继续运行。不要用停住的启动器截图判断启动失败。

## 身份校验要求

Yomori Agent 的心跳只能证明代理在线。真实输入前仍需核对目标通道连接状态、分辨率与新帧画面，并在操作后通过后续截图独立确认结果。

## 许可证

Yomori 本体为 GPL-3.0。FreeRDP、WinPR、OpenSSL、FFmpeg 等运行库的许可证由上游 `THIRD-PARTY-NOTICES.txt` 和 `winui3/tools/gen_third_party_notices.py` 管理。SaveMyLiver 分发这些组件前必须保留对应许可证和源码提供方式。
