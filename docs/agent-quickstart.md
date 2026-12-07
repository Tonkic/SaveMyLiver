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
   > 说明：`uv sync` 仅安装 5 个纯轮子轻量核心包（含 `mcp`、`Pillow`、`opencv-python-headless`），无需安装任何深度学习重包。可先运行 `uv run savemyliver demo` 自检离线闭环。

## 2. 挂载统一 SaveMyLiver MCP 与技能

将以下 `stdio` MCP 服务接入你所在的 Agent 宿主（仓库内参考配置位于 [`.agents/servers/savemyliver.json`](../.agents/servers/savemyliver.json) 与 [`.pi/mcp.json`](../.pi/mcp.json)，请把 `<REPO_ROOT>` 替换为实际克隆目录绝对路径）：

- **Command**: `uv`
- **Args**: `["run", "--project", "<REPO_ROOT>", "--locked", "python", "-m", "savemyliver.interfaces.game_mcp", "--root", "<REPO_ROOT>"]`

同时按需阅读仓库内置的两个技能说明：
- [`savemyliver-event`](../.agents/skills/savemyliver-event/SKILL.md)：运行已有活动脚本或探索陌生活动
- [`savemyliver-skill-author`](../.agents/skills/savemyliver-skill-author/SKILL.md)：编写、修补并沉淀可复用的活动脚本包

## 3. 按游戏选择载体与日常脚本（动态配置）

不同设备游玩的二游组合不同，仓库不打包上游框架。先向用户确认**玩哪几款二游**以及**是否需要挂日常脚本**，再运行动态配置命令生成本机私有配置（写入已被 `.gitignore` 忽略的 `runs/profile.yaml`）：

```powershell
# 示例 1：玩星铁和绝区零，同时使用对应日常脚本（SRA / OneDragon）
uv run savemyliver setup --games hsr,zzz

# 示例 2：仅做限时活动（不装日常脚本），或自定义通道名
uv run savemyliver setup --games hsr,zzz --no-daily --target hsr=Gamer2 --target zzz=Gamer

# 查看当前配置与缺失载体/脚本清单
uv run savemyliver setup --show
```

然后只按 `readiness.checks` 提示安装你勾选的载体与脚本：

- **星穹铁道（`hsr`）/ 绝区零（`zzz`）/ 终末地（`ef`）→ 安装 Yomori**
  1. 从 [Yomori Releases](https://github.com/AITNR/Yomori/releases/latest) 下载最新版压缩包并解压（新设备无需从源码编译）。
  2. 打开 Yomori，在 **「设置 → 开发者」** 开启 **「本机 MCP 控制服务」**，并在 **「通道」** 页点击对应副会话账户 **「连接」**。
  3. 若勾选了日常脚本，按需将对应上游克隆/安装到 `third_party/`（`SRA` / `OneDragon` / `OK-EF`，参见 [第三方后端清单](../third_party/README.md)），不玩的游戏无需安装。
- **鸣潮（`ww`）→ 本机 OKWW-DualPC + RustDeskMCP**
  - 在本机运行 OKWW-DualPC 与 [RustDeskMCP](operations/rustdesk-mcp.md)，目标标识格式为 `rustdesk:<设备ID>`（不需要安装 Yomori）。

配置完成后，调用 `uv run savemyliver doctor` 与 MCP 工具 `game_targets` 核对在线通道（详见[多游戏活动 MCP 路线](operations/game-mcp.md)）。

## 4. 执行任务的准备与闭环

1. **优先查已有活动包**：先阅读对应游戏的 `game_packs/<game>/knowledge.md`，再用 `uv run savemyliver search` 或 MCP 工具 `event_context(event_id)` 查看是否已有现成活动包与历史反思经验（`reflections`）。
2. **有现成脚本直接快跑**：调用 `event_run(event_id, target)` 在本地毫秒级运行 `graph.yaml` 状态图与 `skills/*.py` 微算子：
   - 返回 `status="completed"`：检查附带的结算截图，向用户汇报完成；
   - 返回 `status="handoff"`：说明遇到未知弹窗或新分支，查看返回的现场截图（`frame_id`）与 `relevant_reflections`，用 `game_act` 解围后增量补全 `graph.yaml` / `skills/*.py`，调用 `event_reflect` 记录经验（自动遮罩账号 UID），再继续调用 `event_run`。
3. **新限时活动边玩边沉淀脚本**：
   - 用 `game_observe` 获取实时画面与一次性 `frame_id`，用 `game_act`（`click` / `drag` / `wheel` / `key`，支持 `"Esc"`、`"Enter"`、`"F8"` 等键名）摸清玩法；
   - 运行 `uv run savemyliver new <game> <slug> --name "活动名"` 创建草稿包，调用 `template_save(..., in_pack=True, verify_static_ms=350)` 提取无闪烁静态模板，编写 `graph.yaml` 与 `skills/*.py` 并通过 `event_run` 完成剩余关卡。
4. **安全准则**：每次输入必须基于最新观察到的画面并核对操作后返回的新图；窗口或分辨率变化、遇到账号安全提示或不确定界面时立即调用 `game_stop` 并询问用户，绝不盲目连点。详细工程规范见[开发指南](developer-guide.md)与[架构说明](design.md)。
