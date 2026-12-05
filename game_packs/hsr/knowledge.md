# 崩坏：星穹铁道 / SRA

通用活动按[多游戏活动 MCP 标准](../../docs/operations/game-mcp.md)选择窗口、截取区域并确认动作结果。SRA 是星铁专用后端，不是公共服务的前置条件。

后端来源：[StarRailAssistant](https://github.com/Shasnow/StarRailAssistant)。
契约来源：[官方 MCP 文档](https://starrailassistant.top/server/mcp/)，核验日期 2026-10-31。

早期公开地址为 `http://localhost:5000/mcp`；本项目只读客户端为兼容已有配置仍默认使用 `http://127.0.0.1:5000/mcp`。SRA `2.25.x`–`2.27.x` 服务端默认端口为 `5073`，按实际启动端口传入 CLI 的 `--url`，不自动改写运行配置。
`sra_screenshot` 无参数。2026-11-13 更新后，CLI 通过 tools/list 核验工具，验证内联 PNG/JPEG，并按真实格式保存原始字节；不依赖 MIME 声明决定扩展名。
原生工具另有 sra_ocr、sra_ocr_match、sra_click_point_rel、sra_press_key、sra_task_stop。
这些名称用于发现线索；调用前检查运行中的 inputSchema，不能猜测返回 JSON。

当前接入：工具探测、图片读取。未接入：窗口身份验证、OCR 归一化、按键、任务分发、停止确认。
截图尺寸可能与游戏客户端尺寸不同；相对点击仍需确认目标和当前窗口。不要假设 720p 坐标等于桌面坐标。
不调用 sra_startup 自动启动后端。后端安装与运行由独立 SRA 项目管理。

## 游戏界面导航

查看[星铁 UI 速查](ui-guide.md)：快捷键、菜单入口和返回操作。[来源与验证](ui-reference.md)记录 SRA、三月七、StarRailCopilot 的依据及实机检查状态。知识页由用户或 Agent 显式阅读，不开启输入或自动导航。

## Yomori 每日链路

星铁每日专用任务可通过 [`tools/sra-gamer.cmd`](../../tools/sra-gamer.cmd) 调用 [`tools/yomori_sra_runner.py`](../../tools/yomori_sra_runner.py)，使用共享目录下的 `third_party/SRA/.runtime/cpython-3.12.0` 解释器，在目标账户内初始化不含凭据的 `SaveMyLiverDaily` 配置并按 `AppContext` 实际完成状态返回退出码。2026-12-04 已在 Yomori `Gamer2` 通道（Session 2，`1920×1080`，当时版本 `v2.25.1`）完成自动启动 `StarRail.exe`、签证/派遣/邮件/每日实训合成与领奖/无名勋礼领取及退游闭环（退出码 `0`）；同日将 `third_party/SRA` 升级到正式版 `v2.27.1` 后已通过 `sra-gamer.cmd --check` 与 `uv pip check` 预检。

## 货币战争专用 MCP（cwagent）

「货币战争」玩法在 Yomori `Gamer2` 通道中使用独立后端 [`third_party/hsr-currency-wars-agent/`](../../third_party/README.md#在-gamer2-运行-hsr-currency-wars-agent货币战争) 与启动脚本 [`tools/cwagent-gamer.cmd`](../../tools/cwagent-gamer.cmd)（默认监听 `http://127.0.0.1:8770/mcp`）。同一 `StarRail.exe` 窗口只保留一个实际输入后端：先确认 SRA 进程已退出，再启动 `cwagent serve`。2026-12-04 已在 `Gamer2`（Session 2，`1920×1080`）完成标准博弈 1-1 至 3-7 全胜通关实测（100 生命值、`SSS` 评价）。
