# SaveMyLiver 工具索引

本目录保存 SaveMyLiver 的维护检查工具、鸣潮双机控制脚本以及**可选的第三方源码日常包装入口**。

> **普通用户提示**：星铁、绝区零、终末地日常任务推荐直接在 Yomori「任务编排 → 添加脚本」中下载官方成品脚本包，**无需克隆 `third_party/`，也无需使用下方 `*-gamer.cmd` 包装脚本**。下表中的 `*-gamer.cmd` 与 `yomori_task_catalog.py` 仅面向自行克隆上游源码（[`third_party/`](../third_party/README.md)）或应用本地补丁的高级开发者与维护者。

| 要做什么 | 从哪里开始 |
| --- | --- |
| 让 AI Agent 统一操作四款游戏 | 工作区默认加载 [SaveMyLiver 统一 MCP](../.agents/servers/savemyliver.json)（实现见 [`src/savemyliver/interfaces/game_mcp.py`](../src/savemyliver/interfaces/game_mcp.py)），覆盖观察、受控动作、`event_run` 状态图快跑、模板质检与反思记忆。Yomori 主控同时内置通用无状态 MCP 服务（`http://127.0.0.1:23100/mcp/`，在「设置 → 开发者」开启），详见 [Yomori 适配说明](../adapters/yomori/README.md#主控进程内-mcp-服务)。 |
| 一键启动多游戏日常并同步到 HUD 面板 | 不同玩家的账号、游戏组合与通道配置各不相同，仓库不内置固定日常编排脚本；首次可由你的 AI Agent 按 `local/profile.yaml` 在 `local/scripts/` 生成专属离线日常脚本，并登记到 `local/companion.json` 供 [`savemyliver-hud`](../adapters/hud-companion/README.md) 面板 0 Token 一键触发。 |
| 在 Yomori 通道运行第三方日常入口 | [`ok-ef-gamer.cmd`](ok-ef-gamer.cmd)（调用 [`yomori_okef_runner.py`](yomori_okef_runner.py)，支持 `--check`、`--close-game`、`--daily` 与 `--daily-reward`）、[`onedragon-gamer.cmd`](onedragon-gamer.cmd)（配套 [`yomori_onedragon_preflight.py`](yomori_onedragon_preflight.py)，支持 `--check`、`--gui` 与 `-c`）、[`sra-gamer.cmd`](sra-gamer.cmd)（配套 [`yomori_sra_runner.py`](yomori_sra_runner.py) 与 [`yomori_sra_preflight.py`](yomori_sra_preflight.py)，支持 `--export-tasks-from` / `--task-overlay` 同步主机非凭据日常配置）、[`cwagent-gamer.cmd`](cwagent-gamer.cmd)（星铁货币战争专用后端入口）。各入口通过 [`_resolve_venv_python.cmd`](_resolve_venv_python.cmd) 跳过 Windows `venvlauncher.exe` 跳转壳；已提权会话下 `sra`/`onedragon`/`cwagent` 直接运行单层 Python，`ok-ef` 在进程内调用 [`yomori_elevated_exec.py`](yomori_elevated_exec.py)（保留 runner + `OK-EF/main.py` 2 层），非管理员会话下仍通过 `yomori_elevated_exec.py` 同会话提权并回传退出码；可用 [`yomori_task_catalog.py`](yomori_task_catalog.py) `--savemyliver-wrappers` 生成双通道任务清单。 |
| 操作鸣潮远程双机后端 | [OKWW-DualPC 部署指南](../adapters/okww-dualpc/README.md)：[`okww_rustdesk_combat.py`](okww_rustdesk_combat.py) 在已核验的 RustDeskMCP 连接上执行观察、单局战斗、每日、每周乐园或内置活动任务；[`okww_dualpc_native.py`](okww_dualpc_native.py) 提供只读采集预检与安装包校验；[`okww_safety.py`](okww_safety.py) 提供共享安全停止哨兵检查；[`okww/daily.py`](okww/daily.py) 提供 OKWW 每日任务辅助包装；[`rustdesk_dualpc.py`](rustdesk_dualpc.py) 提供[受监督单步操作](../docs/operations/rustdesk-mcp.md#执行已授权的单次点击)。 |
| 管理与测速 UI 模板 | [UI 模板使用说明](../docs/operations/ui-templates.md)：运行 `uv run python -m savemyliver.backends.yomori.observe` 生成保留坐标的局部识别图；[`template_mvp.py`](template_mvp.py) 提供模板匹配基准与归档帧扫描 CLI。 |
| 按改动选测与维护文档 | [`test_impact.py`](test_impact.py) 按 Git 改动选择离线回归范围；[文档同步与 PR 审阅工作流](../docs/documentation-workflow.md)由 [`docs_sync.py`](docs_sync.py) 检查范围和链接、[`tonkic_docs_sync.py`](tonkic_docs_sync.py) 调用文档审阅、[`tonkic_pr_review.py`](tonkic_pr_review.py) 执行 PR 自动审阅与白名单自动合并门禁。 |
