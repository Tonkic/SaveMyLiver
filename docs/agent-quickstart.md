# 护肝酱 (SaveMyLiver) Agent 快速操作手册

本手册专为 AI Agent（Codex、Claude Code、Antigravity、Pi 等）编写。收到用户发送的本文件或仓库地址后，先确认用户的实际诉求，按最轻量的路线自动完成环境准备与 MCP 接入，不要让用户安装用不到的组件或手敲繁琐的终端命令。

普通使用者先看 [Windows 桌面预览](windows-desktop.md)。以下两条路线用于手动接入、开发和排障。

## 一句话任务（开发版）

仅新构建或本分支源码支持。源码建议 `uv sync --locked --extra vision`，MCP 用 `uv run --locked --extra vision savemyliver mcp --root .`。`uv run savemyliver demo` 会在空索引首次建立索引；旧索引失效时显式 `index` 后检查。安装版不要把数据写入运行包。

1. 读[日常技能](../.agents/skills/savemyliver-daily/SKILL.md)，`game_setup(action="guide")` 只读检查首次接入，按 `next` 处理并重查；队列或通道响应损坏时先检查主控/连接，不当成未安装。完成安装或登录须由本人核实；通道在线不能证明游戏已安装。用 `game_setup()` 扫描；缺包用 `download → inspect`，缺任务 `create`，先预览再经授权确认。复用脚本也要检查实际任务和游戏路径。`bind` 只更新选择的绑定，不用 `setup --games` 覆盖已有配置。若旧版 Yomori 缺脚本目录接口，先升级或使用原有专用脚本，不能凭显示名自动授权。
2. `daily_plan(games=["hsr","zzz","ef","ww"])` 是总览。依次规划队列和鸣潮，可执行的单阶段计划 180 秒有效且只能提交一次。兼容主控默认提供条件队列。按 `channel_groups` 逐组调用 `daily_plan(games=[...], scope_channel="实际通道ID")`。若提示 `task_ids_unavailable`，经本人确认后调用 `game_setup(action="prepare_queue", confirmation="本次 prepare_confirmation 的值")`，仅为脚本任务保存稳定 ID，再重新预检。确认本组全部已启用任务、预算及 Keep 收尾后才调用 `daily_run(plan_id="本组计划号", confirm_scope=true, confirm_finish=true)`。先查原回执并确认释放，再规划下一组。前三游当 `preflight_ready=true` 而 `execution_supported=false` 时只有预检，不会生成启动计划。本人在 Yomori 核对任务、资源预算和全部收尾后才能手动启动；手动任务没有护肝酱受管回执。`daily_scope` 仅预览范围，不会更改任务。需要缩小范围时，在 Yomori 空闲且脚本释放后，经本人授权在界面核对并修改；有旧恢复日志必须先人工核对，不能自动重放。`daily_report` 读取本次日志信号和运行状态，不能证明游戏目标达成。开发者可在宿主进程设置 `SAVEMYLIVER_SCRIPT_ROOT` 指向含 `SRA`、`OneDragon`、`OK-EF` 的本机目录，默认 `third_party`。也可在本机 `local/script-root.json` 保存 `{"third_party":"D:/Games/third_party"}`，作为日志和默认工坊的共同根；只能指定可信本机目录，不从活动包或对话参数执行任意程序。脚本商店的其他布局需核对其独立报告。
3. 鸣潮在本机主会话安装工坊，宿主进程的 `SAVEMYLIVER_OKWW_ENGINE` 可指定可信的本机 `workshop-engine` 绝对路径；默认使用数据根下 `third_party/OKWW-DualPC-beta175/workshop-engine`。不要在 MCP 传任意进程路径。确认游戏已在大世界、Qt 等客户端已退出，才监督执行。详情见[专用适配器](../adapters/okww-dualpc/README.md)。
4. 仅活动用 `event_journey`，按[活动技能](../.agents/skills/savemyliver-event/SKILL.md)执行。`plan` 不连接游戏，`draft` 在可写活动目录创建新包，`checkpoint` 消费新鲜帧并将遮罩截图和最近 50 条本轮备注存入 `runs/activity-progress`，`resume` 仅供对照。只记录当前范围内的关卡和奖励，不声称已全部通关。安装版新增模板保存在 `local/drafts`，需审阅后纳入本地包再审计和批准，不能直接共享或覆盖受管包。

### 失败后保留其他游戏的执行机会

查看 `daily_report` 的 `review_flags` 和脚本汇总。未处理、已消耗、执行器退出与领奖分别记录。对最近一次单游戏失败，先核实本轮曾观察到的消耗风险，并确认队列空闲且脚本已释放。运行中或状态不明时不做终态诊断。若已启用星铁和终末地，且仅终末地刚失败、星铁尚未执行，可用 `daily_plan(games=["hsr","ef"], defer_from=原计划号)` 查看建议。核对 `deferred` 和 `remaining`；这只是建议，不能用于自动隔离或恢复。本人在 Yomori 界面核对调整后可重新规划，确认收尾。隔离项不算完成。若跨队列周期、超过 24 小时、已急停或缺少完整终态，停止并人工核对。不要修改脚本设置或补跑已消耗的任务。

## 0. 先选最轻量路线（按需安装）

| 路线 | 适用场景 | 需要安装什么 | 能力边界 |
| --- | --- | --- | --- |
| **路线 A：极简零 Python（推荐起步）** | 崩铁 / 绝区零 / 终末地日常队列 + AI 看图单步摸索新活动 | **仅安装 Yomori**（自包含安装包，内置日常脚本下载器与本机 HTTP MCP） | **无需安装 Python、`uv`、Git 或克隆 `third_party/`**；不支持本地毫秒级 `event_run` 状态图快跑、防闪烁模板提取与鸣潮本机任务引擎 |
| **路线 B：完整统一 MCP** | 需要跑社区沉淀的 `event_packs/` 限时活动快跑器、沉淀模板与反思、或操作鸣潮本机脚本 | Yomori+ SaveMyLiver 轻量 5 核心包（`uv` 自动同步或 `uvx`） | 统一活动 MCP 工具、毫秒级 `event_run`（内置纯 NumPy 模板匹配，**默认不强制装 OpenCV**）、4:4:4 JPEG 省 Token 预览与跨进程窗口锁 |

> **跨机器通用前提**：
> - **操作系统**：实机连接 Yomori 需在 Windows 10/11 上运行；仅做离线开发与测试不限系统。
> - **游戏分辨率**：现有活动包模板与鸣潮脚本面向游戏内原生 **`1920×1080` 窗口化（系统 100% DPI 缩放）**；若显示器为 2K/4K 或开启了高倍缩放，请先在游戏设置中切为 `1920×1080` 窗口化后再跑活动包。

---

## 路线 A：极简零 Python 接入（直连 Yomori MCP）

如果用户只需要 **AI 调度日常任务** 与 **看游戏画面单步辅助活动**，按以下三步即可，不需要在本地安装 Python 或搭建 SaveMyLiver 虚拟环境：

1. **安装 Yomori**：已有主控就复用。确认缺失后，经本人同意从 [Gitee 发行版](https://gitee.com/AITNR/Yomori/releases)选择标为最新正式版的 `Yomori-X.Y.Z-setup.exe`，不要把示例版本、测试归档或源码包当作安装器。按[安装指南](../INSTALL.md#yomori-安装与授权)核对大小与可信 SHA-256，由本人完成向导。
2. **在 Yomori 界面内直接下载并编排日常脚本**：
   - 打开 Yomori 的 **「任务编排 → 添加脚本」**，直接选择对应游戏的官方脚本包（如绝区零一条龙、终末地 OK-EF、崩铁三月七支持直接从 GitHub Release 或 Mirror 酱下载更新；崩铁 SRA 支持勾选 Mirror 酱程序内下载或打开官方发布页获取成品包并检查更新），无需手动克隆 `third_party/` 源码或搭建多套 Python `.venv`。
   - 在 **「通道」** 页完成副会话通道连接，并在 **「设置 → 开发者」** 开启 **「本机 MCP 控制服务」**（默认监听 `http://127.0.0.1:23100/mcp/`，本机免密直连）。
3. **在 Agent 宿主直接挂载 Yomori Streamable HTTP MCP**：
   ```json
   {
     "mcpServers": {
       "yomori": {
         "url": "http://127.0.0.1:23100/mcp/"
       }
     }
   }
   ```
   接入后即可直接调用 `yomori_status`、`yomori_tasks`、`yomori_connect`、`yomori_screenshot`、`yomori_input` 与 `yomori_stop`，并按需参考本仓库 `game_packs/<game>/index.md` 中的快捷键与界面知识。

> 需要运行沉淀好的限时活动包（`event_run`）、制作抗闪烁模板或操作鸣潮本机脚本时，再按下方 **路线 B** 启用统一 SaveMyLiver MCP。

---

## 路线 B：完整统一 MCP 与活动包快跑器

### 1. 获取仓库并挂载统一 SaveMyLiver MCP

1. 若当前不在 SaveMyLiver 仓库目录内，克隆仓库并进入目录：
   ```powershell
   git clone https://github.com/Tonkic/SaveMyLiver.git
   cd SaveMyLiver
   ```
2. 检查本机是否已有 `uv`（若未安装，先向用户说明或按官方方式安装 `uv`）。将仓库内置的 `stdio` MCP 配置接入你的 Agent 宿主（参考配置位于 [`.agents/servers/savemyliver.json`](../.agents/servers/savemyliver.json) 与 [`.pi/mcp.json`](../.pi/mcp.json)；若宿主从其他工作目录启动，请把 `.` 替换为实际克隆目录绝对路径）：
   - **Command**: `uv`
   - **Args**: `["run", "--project", ".", "--locked", "savemyliver", "mcp", "--root", "."]`
   - 若不想在本地维护仓库 `.venv`，也可用 `uvx` 按需直接启动（注意：发行的 wheel 仅含框架代码、不含 `event_packs/` 与 `game_packs/`，使用社区活动包时 `--root` 仍需指向已克隆的 `SaveMyLiver` 仓库目录）：
     ```powershell
     uvx --from git+https://github.com/Tonkic/SaveMyLiver.git savemyliver mcp --root .
     ```
   - 首次启动时 `uv` 会自动同步 5 个轻量纯轮子核心包（`pydantic`、`PyYAML`、`mcp`、`numpy`、`Pillow`，**不再强制安装 OpenCV 或任何深度学习重包**；内置纯 NumPy 模板匹配即可运行 `template_check`、`event_run` 与 `savemyliver audit`）。如需手动预同步纯运行依赖并自检，可运行：
     ```powershell
     uv sync --locked --no-dev
     uv run --no-sync savemyliver doctor
     ```
     > 仅在运行显式依赖 `cv2` 的高频自定义微技能（如星铁欢闹厨房 `event_packs/hsr/ruffy-kitchen/skills/kitchen.py`）或需要 OpenCV 加速时，再按需执行 `uv sync --locked --extra vision` 补装 `opencv-python-headless`（若运行此类活动包时未安装 `cv2`，`event_run` 会在发任何输入前提前报错提示）。可先运行 `uv run savemyliver demo` 自检离线闭环。

同时按需阅读仓库内置的两个技能说明：
- [`savemyliver-event`](../.agents/skills/savemyliver-event/SKILL.md)：运行已有活动脚本或探索陌生活动
- [`savemyliver-skill-author`](../.agents/skills/savemyliver-skill-author/SKILL.md)：编写、修补并沉淀可复用的活动脚本包

> 可选桌面伴侣：如需在桌面以毛玻璃浮窗展示多 Agent 实时思考与下一步动作（支持无焦点直接拖动、一键鼠标穿透、折叠胶囊与防截屏），或由沙盒化 Agent 通过本地白名单拉起桌面程序，可按需构建并接入独立的 Rust 托盘与 HUD MCP 服务（见 [`adapters/hud-companion/README.md`](../adapters/hud-companion/README.md)）。

### 2. 按游戏选择载体与可选动态配置

- **Yomori 用户可免预配 `local/profile.yaml` 起步**：完成路线 A 中的 Yomori 安装、脚本下载与 MCP 开启后，直接调用 `game_targets` 核对在线通道并用 `game_observe(target="<通道名>")` 确认目标通道内运行的游戏画面，`daily_tasks` 可直接操作 Yomori 日常队列，`event_run(event_id, target="<通道名>")` 传入已核对的目标即可运行（未配置 `local/profile.yaml` 时 `event_run` 不会猜测通道，防止将输入误发到其他游戏会话）。
- **固定按游戏绑定 / 鸣潮本机脚本 / 计划任务拉起 / 单游戏脚本 MCP**（按需配置）：
  不同设备的通道映射 与私有覆盖配置统一存放在已被 `.gitignore` 忽略的 `local/` 目录（模板见 [`profile.example.yaml`](examples/profile.example.yaml)）：
  - `local/profile.yaml`：游戏开关、多通道 映射、游戏 `exe` 路径、自定义 MCP 端点与计划任务名
  - `local/notes.md` 与 `local/scripts/`：本机备忘与第三方脚本私有覆盖配置（可选）

  > **`local/` 与 `runs/` 的分工**（两者均已 `.gitignore`，不提交到 GitHub）：
  > - `local/` 只放**长期保留的轻量本机配置与笔记**（几 KB，方便备份）；
  > - `runs/` 只放**程序生成的运行期产物与服务部署包**（如 `evidence/`、`observations/`、`locks/`、`reports/`、`services/`）。

  先向用户确认**玩哪几款二游**与**对应通道名 / 通道 ID**，再运行动态配置命令生成 `local/profile.yaml`（向后兼容旧路径 `runs/profile.yaml`）：

  ```powershell
  # 示例 1：多通道 Yomori 用户显式绑定星铁和绝区零（可选附加单游戏脚本 MCP 地址）
  uv run savemyliver setup --games hsr,zzz --target "hsr=<你的星铁通道名>" --target "zzz=<你的绝区零通道名>" --script-mcp "zzz=http://127.0.0.1:23001/mcp"

  # 示例 2：仅做限时活动（不绑定日常脚本），并补充本机游戏路径
  uv run savemyliver setup --games hsr --no-daily --target "hsr=<你的通道名>" --game-exe "hsr=C:/Games/Star Rail/Game/StarRail.exe"

  # 示例 3：仅配置鸣潮；用同一条已核验通道的实际 ID 替换占位符
  uv run savemyliver setup --games ww --target "ww=yomori:<channel>" --channel-id "ww=<channel-id>"

  # 查看当前配置与就绪清单
  uv run savemyliver setup --show
  ```

  > **配置更新提示**：当前 `savemyliver setup` 会按本次传入的 `--games` 重建游戏条目；后续补充单个参数（例如新增 `--yomori-launch-task` 或添加一款游戏）时，请一并传入完整的 `--games` 与已有 `--target` 参数，或直接编辑 `local/profile.yaml`。

- **各游戏载体分工**：
  - **星穹铁道（`hsr`）/ 绝区零（`zzz`）/ 终末地（`ef`）→ Yomori**：日常脚本优先在 Yomori 内置脚本目录直接下载/更新并由 `daily_tasks` 调度，**不需要**把上游仓库克隆到 `third_party/`（仅开发者需要私有补丁或动态任务解析时才按需克隆，见 [第三方后端清单](../third_party/README.md)）。若脚本提供本地回环 MCP（如 SRA / OneDragon），可按需通过 `--script-mcp <game>=<URL>` 登记后由 `script_mcp_tools` / `script_mcp_call` 调用高层能力（默认过滤底层截屏与点击原语）。
  - **鸣潮（`ww`）**：使用同一 Yomori 通道和[本机 OKWW-DualPC 引擎](../adapters/okww-dualpc/README.md)，不加入其他三款的内置队列。

配置完成后，调用 `uv run savemyliver doctor` 与 MCP 工具 `game_targets` 核对在线通道（详见[多游戏活动 MCP 路线](operations/game-mcp.md)）。若希望沙盒内的 AI Agent 在载体离线时也能自动在主桌面可见地拉起 Yomori，可在管理员 PowerShell 中预先登记按需运行的交互式 Windows 计划任务，并在 `savemyliver setup` 中连同你的 `--games` 与 `--target` 一并传入 `--yomori-launch-task <任务名>`（或直接写入 `local/profile.yaml` 的 `endpoints` 段），之后调用 `game_launch(carrier="yomori" | "all")` 即可一键拉起。

### 3. 执行任务的准备与闭环

1. **优先查已有活动包与 L1 索引**：先阅读对应游戏的精简索引 `game_packs/<game>/index.md`（按需深入 `knowledge.md`），再用 `uv run savemyliver search` 或 MCP 工具 `event_context(event_id)` 查看已有活动包、自动附带的 `game_index` 与历史反思经验（`reflections`）。
2. **有现成脚本直接快跑**：调用 `event_run(event_id, target)` 在本地毫秒级运行 `graph.yaml` 状态图与 `skills/*.py` 微算子（已在 `local/profile.yaml` 为该游戏绑定目标时可省略 `target`，否则先通过 `game_targets` + `game_observe` 确认目标通道内的游戏画面后再显式传入 `target`）：
   - 返回 `status="completed"`：检查附带的结算截图，向用户汇报完成；
   - 返回 `status="handoff"`：说明遇到未知弹窗、连续无变化或新分支，查看返回的现场截图（`frame_id`）与按字符预算召回的 `relevant_reflections`，用 `game_act` 解围后增量补全 `graph.yaml` / `skills/*.py`，调用 `event_reflect` 提纯经验（可用 `supersedes_id` 合并旧条目，自动遮罩账号 UID 且不覆写同名切片），再继续调用 `event_run`。
3. **新限时活动边玩边沉淀脚本**：
   - 用 `game_observe` 获取实时画面与一次性 `frame_id`（检查局部按钮时优先传 `xywh` ROI），用 `game_act`（`click` / `double_click` / `wheel` / `key`，Yomori 通道另支持 `drag`，支持 `"Esc"`、`"Enter"`、`"F8"` 等键名）摸清玩法，并关注回执中的 `frame_diff` 与 `advisory` 提示；
   - 运行 `uv run savemyliver new <game> <slug> --name "活动名"` 创建草稿包，调用 `template_save(..., in_pack=True, verify_static_ms=350)` 提取无闪烁静态模板，编写 `graph.yaml` 与 `skills/*.py`，运行 `uv run savemyliver audit <event_id>` 核对离线交付质量后再通过 `event_run` 实机复核。
4. **安全准则**：每次输入必须基于最新观察到的画面并核对操作后返回的新图；`frame_diff` 仅作变化诊断，不替代目标验真。若窗口或分辨率变化、连续无像素变化且原因不明、遇到账号安全提示或不确定界面，立即调用 `game_stop` 并询问用户，绝不盲目连点。详细工程规范见[开发指南](developer-guide.md)与[架构说明](design.md)。
