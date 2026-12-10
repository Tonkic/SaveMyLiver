# 开发与验证 SaveMyLiver

如果只想快速安装试用，请从[首页的 Quick Start](../README.md#quick-start)开始。本页面向活动包贡献者、Agent 技能开发者和维护者。除非另有说明，命令都在项目根目录的 PowerShell 中执行。

## 单一轻量开发环境

项目默认使用单一轻量 `.venv` 环境（仅含 5 个运行核心包 `pydantic`、`PyYAML`、`mcp`、`numpy`、`Pillow`，外加开发工具 `pytest` 和 `ruff`，不再强制安装 `opencv-python-headless` 或任何 GB 级深度学习库；模板匹配内置纯 NumPy 实现，可在无 OpenCV 环境下完成全部离线测试与 `savemyliver audit`）：

```powershell
uv sync
```

若需要运行显式调用 `cv2` 的高频微技能（如 `event_packs/hsr/ruffy-kitchen/skills/kitchen.py`）或启用 OpenCV 模板匹配加速，按需安装可选 `vision` 扩展（未安装时运行依赖 `cv2` 的活动包会在发输入前由 `graph_runner` 提前拦截提示）：

```powershell
uv sync --extra vision
```

开发、校验活动包和运行全部离线测试均不需要本机安装四款游戏。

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

运行 `uv run savemyliver audit <event_id_or_path>` 或 `uv run savemyliver audit --all` 可离线检查实际包目录内的契约、状态图可达性、微技能静态语法与符号（基于 AST，不动态执行包内代码）、模板隐私元数据、脱敏切片命中与黑/白/错分辨率对抗帧误报，输出 `PASS`、`PARTIAL` 或 `FAIL`（加 `--strict` 将 `PARTIAL` 也视为非零退出码）。离线审计仅验证静态与回归完整性，始终返回 `replay_allowed=false`，不授予 `verified` 状态。

修改已索引的包后，查询与 `show` 会自动将其标记为 `stale`；重新运行 `uv run savemyliver index` 后会更新已存摘要并保持 `stale` 状态，待重新核验。

## 接入统一 MCP 与实机后端

在 AI 宿主（Codex / Claude Code / Antigravity / Pi）中加载 [`.agents/servers/savemyliver.json`](../.agents/servers/savemyliver.json)（内部调用 `savemyliver mcp --root .`），即可使用全部 13 个工具（详见[多游戏活动 MCP 路线](operations/game-mcp.md)与[模板与区域取帧](operations/ui-templates.md)）：

- **四游戏路由**：星铁、绝区零、终末地传入用户在 Yomori 中配置的通道名（可在 `local/profile.yaml` 绑定，不预设固定名称）；鸣潮在本机运行 OKWW-DualPC 并传入 `target="rustdesk:<设备ID>"`。每个游戏窗口同一时刻只保留一个实际输入方。
- **快慢双系统闭环**：先调 `event_context` 读取已有结构与反思经验；再用 `event_run` 启动本地毫秒级状态图执行，若返回 `status="handoff"`，用返回的 `frame_id` 调 `game_act` 解围、增量更新 `graph.yaml` / `skills/` 并调用 `event_reflect` 记录经验。
- **辅助诊断命令**：
  ```powershell
  uv run savemyliver doctor
  uv run savemyliver demo
  uv run savemyliver evidence history --limit 20
  uv run savemyliver sra probe --url http://127.0.0.1:5073/mcp  # CLI 默认端口为 5000，SRA 2.25+ 默认监听 5073
  ```
  第三方日常脚本与上游目录说明见[上游项目说明](../third_party/README.md)与[工具索引](../tools/README.md)。

## 独立拆出的扩展项目

为保持主仓整洁，星铁遗器离线评分（`savemyliver-hsr-relics`）与本地视觉小模型实验（`savemyliver-gamescaling`）已迁出为独立外部项目，各自自带独立的 `pyproject.toml` 与 MCP 服务入口；需要时在 Agent 宿主中与 SaveMyLiver MCP 并联挂载即可。

## 按改动运行离线测试与校验

```powershell
uv run python tools/test_impact.py            # 按当前 Git 改动选测
uv run python tools/test_impact.py --plan     # 预览选测范围
uv run python tools/test_impact.py --full     # 全部 Python 和 Node 离线测试
uv run savemyliver policy                        # 检查活动包契约、L1 索引长度与内部链接
uv run savemyliver audit --all                   # 对所有活动包运行离线交付审计与对抗回归
uv run ruff check .
uv run python tools/docs_sync.py links --root .
```

新增模块时在 `tools/test_impact.py` 的 `RULES` 中登记源码与对应测试文件。文档修改遵循[写作规范](documentation-standard.md)与[同步工作流](documentation-workflow.md)。
