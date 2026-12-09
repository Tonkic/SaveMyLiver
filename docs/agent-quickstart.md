# 护肝酱 (SaveMyLiver) Agent 快速操作手册

本手册专为 AI Agent（Codex、Claude Code、Antigravity、Pi 等）编写。收到用户发送的本文件或仓库地址后，请由你自动完成环境准备、MCP 接入与游戏操作，不要让用户手动敲繁琐的终端命令。

## 1. 获取仓库并初始化环境

1. 若当前不在 SaveMyLiver 仓库目录内，克隆仓库并进入目录：
   ```powershell
   git clone https://github.com/Tonkic/SaveMyLiver.git
   cd SaveMyLiver
   ```
2. 检查本机是否已有 `uv`（若未安装，先向用户说明或按官方方式安装 `uv`），然后一键同步轻量依赖并初始化活动索引：
   ```powershell
   uv sync
   uv run savemyliver index
   uv run savemyliver doctor
   ```
   > 说明：`uv sync` 仅安装 6 个纯轮子轻量核心包（含 `mcp`、`numpy`、`Pillow`、`opencv-python-headless`），无需安装任何深度学习重包。可先运行 `uv run savemyliver demo` 自检离线闭环。

## 2. 挂载统一 SaveMyLiver MCP 与技能

将以下 `stdio` MCP 服务接入你所在的 Agent 宿主（仓库内参考配置位于 [`.agents/servers/savemyliver.json`](../.agents/servers/savemyliver.json) 与 [`.pi/mcp.json`](../.pi/mcp.json)，默认使用相对路径 `.`；若宿主从其他工作目录启动，请把 `.` 替换为实际克隆目录绝对路径）：

- **Command**: `uv`
- **Args**: `["run", "--project", ".", "--locked", "python", "-m", "savemyliver.interfaces.game_mcp", "--root", "."]`

同时按需阅读仓库内置的两个技能说明：
- [`savemyliver-event`](../.agents/skills/savemyliver-event/SKILL.md)：运行已有活动脚本或探索陌生活动
- [`savemyliver-skill-author`](../.agents/skills/savemyliver-skill-author/SKILL.md)：编写、修补并沉淀可复用的活动脚本包

> 可选桌面伴侣：如需在桌面以毛玻璃浮窗展示多 Agent 实时思考与下一步动作（支持无焦点直接拖动、一键鼠标穿透、折叠胶囊与防截屏），或由沙盒化 Agent 通过本地白名单拉起桌面程序，可按需构建并接入独立的 Rust 托盘与 HUD MCP 服务（见 [`adapters/hud-companion/README.md`](../adapters/hud-companion/README.md)）。

## 3. 按游戏选择载体与日常脚本（动态配置）

不同设备游玩的二游、Yomori 通道名、游戏安装路径与日常脚本配置各不相同，仓库**不预设固定通道名**，也不打包上游框架。所有本机私有文件统一存放在已被 `.gitignore` 忽略的 `local/` 目录（模板见 [`profile.example.yaml`](examples/profile.example.yaml)）：

- `local/profile.yaml`：游戏开关、Yomori 通道名 / RustDesk 设备 ID、游戏 `exe` 路径、自定义 MCP 端点与日常脚本绑定
- `local/notes.md`：本机专属备忘与恢复命令（可选）
- `local/scripts/`：各第三方脚本的本机私有覆盖配置（如 `sra_daily_tasks.json`）

> **`local/` 与 `runs/` 的分工**（两者均已 `.gitignore`，不提交到 GitHub）：
> - `local/` 只放**长期保留的轻量本机配置与笔记**（几 KB，方便备份，不混入日志和二进制）；
> - `runs/` 只放**程序生成的运行期产物与服务部署包**（如 `evidence/`、`observations/`、`locks/`、`reports/`、`services/`），清理运行日志或截图时不会误删 `local/` 里的配置。

先向用户确认**玩哪几款二游**、**各自对应的通道名 / 设备 ID** 以及**是否需要挂日常脚本**，再运行动态配置命令生成 `local/profile.yaml`（同时向后兼容旧路径 `runs/profile.yaml`）：

```powershell
# 示例 1：玩星铁和绝区零，显式指定各自的 Yomori 通道名（可选附加单游戏脚本 MCP 地址，无 MCP 的游戏无需填）
uv run savemyliver setup --games hsr,zzz --target "hsr=<你的星铁通道名>" --target "zzz=<你的绝区零通道名>" --script-mcp "zzz=http://127.0.0.1:23001/mcp"

# 示例 2：仅做限时活动（不装日常脚本），并补充本机游戏路径
uv run savemyliver setup --games hsr --no-daily --target "hsr=<你的通道名>" --game-exe "hsr=C:/Games/Star Rail/Game/StarRail.exe"

# 示例 3：鸣潮用户（走本机 RustDeskMCP，不装 Yomori）
uv run savemyliver setup --games ww --target "ww=rustdesk:<你的远端设备ID>"

# 查看当前配置与缺失载体/脚本清单
uv run savemyliver setup --show
```

然后只按 `readiness.checks` 提示安装你勾选的载体与脚本：

- **星穹铁道（`hsr`）/ 绝区零（`zzz`）/ 终末地（`ef`）→ 安装 Yomori**
  1. 从 [Yomori Releases](https://github.com/AITNR/Yomori/releases/latest) 下载最新版压缩包并解压（新设备无需从源码编译）。
  2. 打开 Yomori，在 **「设置 → 开发者」** 开启 **「本机 MCP 控制服务」**，并在 **「通道」** 页点击对应副会话账户 **「连接」**。
  3. **日常脚本推荐直接通过 Yomori 内置脚本目录下载/更新并在任务页编排**，SaveMyLiver 的 `daily_tasks` 工具可直接查询与启停该队列（无需强制克隆 `third_party/` 源码；仅需动态任务解析/私有补丁时才按需克隆至 `third_party/`，见 [第三方后端清单](../third_party/README.md)）。若脚本提供本地回环 MCP（如 SRA / OneDragon），可按需通过 `--script-mcp <game>=<URL>` 登记后由 `script_mcp_tools` / `script_mcp_call` 调用高层能力（默认过滤底层截屏与点击原语）。
- **鸣潮（`ww`）→ 本机 OKWW-DualPC + RustDeskMCP**
  - 在本机运行 OKWW-DualPC 与 [RustDeskMCP](operations/rustdesk-mcp.md)，目标标识格式为 `rustdesk:<设备ID>`（不需要安装 Yomori）。

配置完成后，调用 `uv run savemyliver doctor` 与 MCP 工具 `game_targets` 核对在线通道（详见[多游戏活动 MCP 路线](operations/game-mcp.md)）。若希望沙盒内的 AI Agent 在载体离线时也能自动在主桌面可见地拉起 Yomori 或 RustDeskMCP，可在管理员 PowerShell 中预先登记一条按需运行的交互式 Windows 计划任务，并通过 `savemyliver setup --yomori-launch-task <任务名> --rustdesk-launch-task <任务名>` 写入 `local/profile.yaml`，之后 Agent 调用 `game_launch(carrier="yomori" | "rustdesk" | "all")` 即可一键拉起。

## 4. 执行任务的准备与闭环

1. **优先查已有活动包与 L1 索引**：先阅读对应游戏的精简索引 `game_packs/<game>/index.md`（按需深入 `knowledge.md`），再用 `uv run savemyliver search` 或 MCP 工具 `event_context(event_id)` 查看已有活动包、自动附带的 `game_index` 与历史反思经验（`reflections`）。
2. **有现成脚本直接快跑**：调用 `event_run(event_id, target)` 在本地毫秒级运行 `graph.yaml` 状态图与 `skills/*.py` 微算子：
   - 返回 `status="completed"`：检查附带的结算截图，向用户汇报完成；
   - 返回 `status="handoff"`：说明遇到未知弹窗、连续无变化或新分支，查看返回的现场截图（`frame_id`）与按字符预算召回的 `relevant_reflections`，用 `game_act` 解围后增量补全 `graph.yaml` / `skills/*.py`，调用 `event_reflect` 提纯经验（可用 `supersedes_id` 合并旧条目，自动遮罩账号 UID 且不覆写同名切片），再继续调用 `event_run`。
3. **新限时活动边玩边沉淀脚本**：
   - 用 `game_observe` 获取实时画面与一次性 `frame_id`（检查局部按钮时优先传 `xywh` ROI），用 `game_act`（`click` / `double_click` / `wheel` / `key`，Yomori 通道另支持 `drag`，支持 `"Esc"`、`"Enter"`、`"F8"` 等键名）摸清玩法，并关注回执中的 `frame_diff` 与 `advisory` 提示；
   - 运行 `uv run savemyliver new <game> <slug> --name "活动名"` 创建草稿包，调用 `template_save(..., in_pack=True, verify_static_ms=350)` 提取无闪烁静态模板，编写 `graph.yaml` 与 `skills/*.py`，运行 `uv run savemyliver audit <event_id>` 核对离线交付质量后再通过 `event_run` 实机复核。
4. **安全准则**：每次输入必须基于最新观察到的画面并核对操作后返回的新图；`frame_diff` 仅作变化诊断，不替代目标验真。若窗口或分辨率变化、连续无像素变化且原因不明、遇到账号安全提示或不确定界面，立即调用 `game_stop` 并询问用户，绝不盲目连点。详细工程规范见[开发指南](developer-guide.md)与[架构说明](design.md)。
