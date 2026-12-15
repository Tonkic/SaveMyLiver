# 开发与验证 SaveMyLiver

如果只想快速安装试用，请从[首页的 Quick Start](windows-desktop.md)或 [Agent 快速操作手册](agent-quickstart.md)开始。本页面向活动包贡献者、Agent 技能开发者和项目维护者。除非另有说明，命令都在项目根目录的 PowerShell 中执行。

## 文档分层导航

按当前角色进入对应文档，避免安装用不到的组件：

| 角色与目标 | 推荐入口 | 是否需要 `third_party/` 源码 |
| --- | --- | --- |
| 普通玩家 / AI 零配置上手（日常 + 看图单步） | [Agent 快速操作手册（路线 A）](agent-quickstart.md#路线-a极简零-python-接入直连-yomori-mcp) | 不需要（仅装 Yomori，在界面内下载官方脚本） |
| 跑限时活动包 / 鸣潮本机脚本 / 统一 MCP | [Agent 快速操作手册（路线 B）](agent-quickstart.md#路线-b完整统一-mcp-与活动包快跑器) | 不需要（主仓 5 核心包即可） |
| 开发活动包、MCP 工具或框架源码 | 本页 + [架构与执行边界](design.md) | 不需要 |
| 维护第三方源码补丁或 `*-gamer.cmd` 包装入口 | [工具索引](../tools/README.md) + [第三方源码清单](../third_party/README.md) | 按需克隆对应上游 |

## 前置条件与单一轻量开发环境

- **离线开发与测试**：只需 Python `>=3.11` 与 `uv`（可选 Node.js 用于运行 `tests/pi_visual_memory.test.mjs`），**不需要**本机安装四款游戏，也**不需要**克隆 `third_party/`。
- **实机运行与活动包录制**：需要 Windows 10/11；涉及像素模板匹配的活动包与鸣潮脚本默认面向游戏内 **`1920×1080` 窗口化（系统 100% 缩放）**。

项目默认使用单一轻量 `.venv` 环境（仅含 5 个运行核心包 `pydantic`、`PyYAML`、`mcp`、`numpy`、`Pillow`，外加开发工具 `pytest` 和 `ruff`，不强制安装 `opencv-python-headless` 或任何深度学习重包；模板匹配内置纯 NumPy 实现，可在无 OpenCV 环境下完成全部离线测试与 `savemyliver audit`）：

```powershell
uv sync
```

仅在需要运行显式调用 `cv2` 的高频微技能（如 `event_packs/hsr/ruffy-kitchen/skills/kitchen.py`）或启用 OpenCV 模板匹配加速时，再按需安装可选 `vision` 扩展（未安装时运行依赖 `cv2` 的活动包会在发输入前由 `graph_runner` 提前拦截提示）：

```powershell
uv sync --extra vision
```

## 跨机器适配与可移植性约定

SaveMyLiver 面向不同电脑、不同游戏组合与不同 AI Agent 宿主设计。所有合入主仓的代码、活动包与文档都应遵守以下约定：

- **不写死本机环境**：禁止在共享代码、测试、活动包或通用操作命令中硬编码个人盘符或用户目录、固定 Yomori 通道名（如 `Gamer`）、个人设备 ID、非通用宿主环境变量（如 `$env:PI_SCRATCH_DIR`）或账户凭据；设备相关参数统一来自 `local/profile.yaml`（已被 `.gitignore` 忽略）、CLI 参数或标准环境变量（如 `$env:TEMP`）。
- **保持低门槛默认路径**：不要把克隆 `third_party/`、搭建多套上游 `.venv` 或手动编译补丁变成普通用户的必经步骤。星铁/绝区零/终末地日常默认推荐在 Yomori 界面内直接下载官方成品脚本；`tools/*-gamer.cmd` 等源码包装脚本仅作为维护者可选入口。
- **最小依赖与跨宿主兼容**：核心功能与新活动包优先使用内置纯 NumPy 模板匹配与 5 核心包，不无故引入强制 `cv2` 或重型模型依赖；MCP 接口与 CLI 保持对 Codex、Claude Code、Antigravity、Pi 及通用 MCP 客户端一致。
- **隐私脱敏与兼容声明**：随包共享的模板须通过双帧静态检查（`verify_static_ms=350`）且自动剥离通道/设备等私有元数据；共享回归切片（`fixtures/*.png`）须经 `mask_uid` 遮罩账号 UID 水印；活动包在 `event.yaml` 中明确声明适用分辨率与游戏版本，版本或界面变动后重新验证。

## 创建并演进活动包

```powershell
uv run savemyliver new hsr my-event --name "我的活动"
uv run savemyliver validate event_packs/hsr/my-event
uv run savemyliver audit hsr.my-event
uv run savemyliver index
uv run savemyliver show hsr.my-event
```

新生成的活动包位于 `event_packs/<game>/<slug>/`，包含：
- `event.yaml`：活动元数据、适用分辨率与入口声明；
- `graph.yaml`：声明式状态转移图（定义界面模板匹配、点击/按键动作、可选 `max_unchanged_actions` 连续无变化急停守卫、恢复节点与 `terminal` 终点）；
- `skills/`：限时小游戏或复杂求解逻辑使用的 Python 微技能算子（通过 `SkillContext` 读帧与发键，遇未知分支调用 `ctx.handoff(...)` 移交回 Agent）；
- `templates/`：随包共享的静态原生像素模板 PNG（通过 MCP `template_save(..., in_pack=True, verify_static_ms=350)` 提取，双帧差分自动拦截流光/倒计时动态噪点）；
- `references/reflections.jsonl` 与 `fixtures/`：通过 `event_reflect` 沉淀的因果反思经验（支持传入 `supersedes_id` 就地合并压缩旧条目，按字符预算召回）与已自动遮罩 UID 且不覆写同名文件的脱敏测试切片。

运行 `uv run savemyliver audit <event_id_or_path>` 或 `uv run savemyliver audit --all` 可离线检查实际包目录内的契约、状态图可达性、微技能静态语法与符号（基于 AST 与静态编译，不动态执行包内代码）、模板隐私元数据、脱敏切片命中与黑/白/错分辨率对抗帧误报，输出 `PASS`、`PARTIAL` 或 `FAIL`（加 `--strict` 将 `PARTIAL` 也视为非零退出码）。离线审计仅验证静态与回归完整性，始终返回 `replay_allowed=false`，不授予 `verified` 状态。

修改已索引的包后，查询与 `show` 会自动将其标记为 `stale`；重新运行 `uv run savemyliver index` 后会更新已存摘要并保持 `stale` 状态，待重新核验。

## 接入统一 MCP 与实机后端

在 AI 宿主（Codex / Claude Code / Antigravity / Pi）中加载 [`.agents/servers/savemyliver.json`](../.agents/servers/savemyliver.json)（内部调用 `savemyliver mcp --root .`），即可使用统一工具（详见[多游戏活动 MCP 路线](operations/game-mcp.md)与[模板与区域取帧](operations/ui-templates.md)）：

- **四游戏路由**：统一使用用户配置的 Yomori 通道。鸣潮另需本机 OKWW-DualPC 工坊引擎。每个窗口只允许一个输入方。
- **配置注意**：运行 `uv run savemyliver setup --games ...` 会按本次传入的 `--games` 重建 `local/profile.yaml` 的游戏条目；修改单项参数时请一并传入完整的在玩游戏与目标映射，或直接编辑 `local/profile.yaml`。
- **快慢双系统闭环**：先调 `event_context` 读取已有结构与反思经验；再用 `event_run` 启动本地毫秒级状态图执行，若返回 `status="handoff"`，用返回的 `frame_id` 调 `game_act` 解围、增量更新 `graph.yaml` / `skills/` 并调用 `event_reflect` 记录经验。
- **辅助诊断命令**：
  ```powershell
  uv run savemyliver doctor
  uv run savemyliver demo
  uv run savemyliver evidence history --limit 20
  uv run savemyliver sra probe --url http://127.0.0.1:5073/mcp  # CLI 默认端口为 5000，SRA 2.25+ 默认监听 5073
  ```
  维护者源码补丁与可选包装脚本说明见[上游项目说明](../third_party/README.md)与[工具索引](../tools/README.md)。

## 独立拆出的扩展项目

为保持主仓整洁，星铁遗器离线评分（`savemyliver-hsr-relics`）与本地视觉小模型实验（`savemyliver-gamescaling`）已迁出为独立外部项目，各自自带独立的 `pyproject.toml` 与 MCP 服务入口；需要时在 Agent 宿主中与 SaveMyLiver MCP 并联挂载即可。

## 离线测试、校验与 PR 提交流程

提交前在项目根目录运行对应检查：

```powershell
uv run python tools/test_impact.py            # 按当前 Git 改动选测
uv run python tools/test_impact.py --plan     # 预览选测范围
uv run python tools/test_impact.py --full     # 全部 Python 和 Node 离线测试
uv run savemyliver policy                     # 检查活动包契约、L1 索引长度与内部链接
uv run savemyliver audit --all                # 对所有活动包运行离线交付审计与对抗回归
uv run ruff check .
uv run python tools/docs_sync.py links --root .
```

PR 贡献约定：

1. **一 PR 一功能**：每个 PR 聚焦一项独立改动（功能、修复、活动包或文档优化），便于审阅与回滚；并在同一 PR 内同步更新受影响的文档。
2. **登记测试影响**：新增源码模块时在 `tools/test_impact.py` 的 `RULES` 中登记源码与对应测试文件。
3. **区分离线与实机结论**：PR 描述中如实列出实际执行的命令与结果，未连实机验证时明确标注“仅离线验证”，不将离线测试写成实机验收。
4. **Fork 与外部贡献者说明**：外部贡献者只需确保本地检查与 GitHub `Offline tests` 通过即可，**不需要**在自己的 Fork 仓库中配置维护者专用的 TonKic API 密钥或自动审阅工作流（相关工作流默认关闭，详见[写作规范](documentation-standard.md)与[同步工作流](documentation-workflow.md)）。

### 验证非编辑式 Linux wheel 安装

在有 Git、uv 和 Python 3.12 的 Linux 开发机上，从仓库运行
`uv run --no-project --python 3.12 python tools/release/smoke_linux_wheel.py`。
它构建普通 wheel，只安装锁定的核心依赖和该 wheel，在空工作目录验证实际导入位置、只读资源整理、
诊断和无输入演示。需限制联网时先准备 uv 的解释器和依赖缓存，再给命令加 `--offline`。
脚本不发布产物，不是 Linux 玩家安装器，也不验证 Yomori、桌宠或游戏；**Linux runtime and wheel** 工作流
在 PR 及相关主线变更中运行同一检查，维护者也可手动运行。它也运行 `uv run --no-sync pytest -q tests/test_mcp_stdio.py`：
从空工作目录启动真实 MCP 子进程完成握手与工具发现，用另一个进程运行无输入演示，再在 MCP 上读取该运行终态。
