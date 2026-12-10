# 鸣潮：OKWW-DualPC

> **前置边界（新用户必读）**：
> - 仅玩星铁 / 绝区零 / 终末地不需要本页；鸣潮走本机 `OKWW-DualPC` + `RustDeskMCP`，不使用 Yomori。
> - 远端游戏机仅运行《鸣潮》（推荐 `1920×1080` 窗口化 / DX11）和 RustDesk；上游 `YaoxinCS/RustdeskMCP` 发行版目前仅覆盖只读取帧与单步操作，完整受监督每日/周常依赖尚未合并进上游的本地 `desktop_input` 客户端构建（见 [RustDeskMCP 指南](../../docs/operations/rustdesk-mcp.md)）。
> - 下文带日期与 `runs/services/...` 路径的段落为维护者历史实测档案，请勿照抄历史路径或设备 ID。

## OKWW-DualPC 默认推荐路线

只在用户本机运行 OKWW-DualPC。远端只运行鸣潮并保留已有 RustDesk 连接，不安装 OKWW；不要使用另一台控制机、虚拟机或 Yomori 副会话运行助手。后台任务的目标链路是：本机 OKWW → SaveMyLiver 的 RustDeskMCP 适配器 → 同一设备的鸣潮。画面从远端读取，输入发给远端，不激活本机 RustDesk 窗口。

早期 beta.56 的只读 `DualPcCaptureChannel` 已随升级到 beta.127 退役移除；当前统一使用 `CombatControl` / `RustDeskMcpControl` 连接指定设备读取 1920×1080 原生帧并受监督派发输入。

[原生每日入口](../../docs/operations/rustdesk-mcp.md#运行一次-okww-每日)默认使用本机 beta.127，通过同一个 RustDeskMCP 会话读取画面和发送输入。先执行只读检查，再在人工监督下运行每日并目视复核奖励结果；无人值守重放仍未开放。

2026-12-03，已校验 beta.127 更新包并复用配套 Python 环境。无界面验证注册了原生每日及其依赖，共 9 个任务。

2026-12-04 至 2026-12-05，beta.127 通过[重建的 RustDeskMCP 客户端](../../docs/operations/rustdesk-mcp.md#运行一次-okww-每日)与目标远端设备（`<目标设备ID>`）的 DX11《鸣潮》客户端完成受监督完整每日、每周乐园与「第二索拉：未名之梦」活动实测：经 `tools/okww_rustdesk_combat.py` 完成 180 点以上结晶波片消耗（模拟领域）、达成 100/100「活跃行迹」积分并领完 5 个每日宝箱及邮件（证据见 `runs/services/rustdesk/dualpc/daily-bc507889e20d459c949e2ccc82c2afeb/`）；升级本机 `RustDeskMCP` 至快速 PNG 编码候选 `desktop-input-fastpng-14dc9f4674bc`（1920×1080 单帧 HTTP 耗时降至 `17.2–37.4` 毫秒、端到端取帧稳态约 `36–47` 毫秒），并通过 `--execute-garden` 从 `0/6000` 跑满 `6000/6000`「周度游历」游历值、领完全部 6 个周度里程碑宝箱（证据见 `runs/services/rustdesk/dualpc/garden-433fa173d9da46b78f123e6e44dddc82/`）。针对上游 `okww-dualpc` `v0.2.0-beta.127` 内置的「3.8 拉海洛方块·逆转」（`rahai-blocks`）、「第二索拉：未名之梦」（`galgame`）和「养成目标刷取」（`cultivation`），已在 `tools/okww_rustdesk_combat.py` 接入 `--event` / `--execute-event`、`CombatDevice` 连续拖拽支持及第二索拉界面兼容钩子，并于 2026-12-05 完成 `--execute-event galgame` 两周目实机执行与收尾核验（从 `0/14`、`0/15` 推进至 `限时奖励 14/14`、`常驻奖励 12/15`，经 `runs/services/rustdesk/dualpc/event-galgame-cd8c415ba0ec466fbf803ce38fe38e98/` 目视复核剩余 3 条非星声成就，全部星声奖励已领完；`rahai-blocks` 与 `cultivation` 目前仍仅完成只读预检与离线测试，未做实机通关验收）。上述运行在隔离桌面下传入 `--allow-isolated-desktop`（`foreground_monitored: false`），交互式桌面不抢焦监测与断线异常恢复仍需按次核验；远端便携版 RustDesk 无系统服务时受 Windows UIPI 限制无法操作高权限窗口，且远端 DX12 曾出现场景切换崩溃，建议在启动器勾选「使用DX11启动」、将图像质量设为流畅档位并保持游戏内分辨率为 `1920×1080`。

[现有 MCP 单步入口](../../docs/operations/rustdesk-mcp.md)不是完整的 OKWW 任务后端。[受监督实测](../../docs/operations/rustdesk-mcp.md#鸣潮每日单步实测)已通过 OKWW 识别领取登录奖励和 20 分宝箱，但未验证体力、战斗和连续后台运行。接入并验证这些能力前，不启动完整日常。以下 DXGI 步骤仅供前台只读诊断，不是后台运行方案。

[滚轮和独立按键候选](../../docs/operations/rustdesk-mcp.md#滚轮和独立按键候选)在同一个 RustDeskMCP 连接上提供这些能力，不使用本机鼠标或键盘。当前仍需验证战斗鼠标长按、断线松键和连续后台运行；不把候选构建或离线测试视为每日已可运行。

## 用本机 DualPC 只读检查 RustDesk 画面

没有采集卡时，可以在控制电脑用独立 DualPC 的「DXGI 远程」模式采集已连接的 RustDesk 桌面窗口；游戏电脑不需要安装 DualPC。这条路线不使用 Yomori，也不要求额外的 Windows 副会话账户。在 RustDesk 窗口所在的活动 Windows 控制台或已有活动 RDP 会话中执行预检。此工具不发送键鼠。

1. 下载 [`v0.2.0-beta.127` 增量包](https://github.com/xueyuannnn/okww-dualpc/releases/tag/v0.2.0-beta.127)和[配套环境包](https://github.com/xueyuannnn/okww-dualpc/releases/tag/environment-win10-11-x64-67a1e8aae098)。在项目根目录用两个实际 ZIP 路径和一个全新的输出目录运行：

   ```powershell
   $dual = Join-Path (Get-Location) 'third_party\OKWW-DualPC-beta127'
   uv run python .\tools\okww_dualpc_native.py stage --environment $environmentZip --update $updateZip --out $dual
   ```

2. 在与 RustDesk 窗口相同的 Windows 会话中运行。用 `qwinsta` 核对活动会话编号，并替换示例中的编号和 RustDesk 客户端路径。第一次只枚举窗口；第二次使用新的输出目录，并追加已核对的 `--hwnd` 和完整 `--title`。RustDesk 重连后重新枚举，不复用旧句柄。

   ```powershell
   $dual = Join-Path (Get-Location) 'third_party\OKWW-DualPC-beta127'
   $python = Join-Path $dual 'workshop-engine\runtime\python.exe'
   $out = Join-Path $env:TEMP ('dualpc-preview-' + [guid]::NewGuid())
   & $python -B .\tools\okww_dualpc_native.py inspect --package $dual --session-id 1 `
       --rustdesk-exe 'C:\Program Files\RustDesk\RustDesk.exe' --out $out
   ```

3. 返回 `native_capture_only` 后，打开 `capture-frame.png`，与同一设备的 RustDesk 实时帧对照。`capture-report.json` 的帧数只表示采样器返回帧，`game_frame_verified: false` 表示工具没有验证画面内容。窗口最小化、被遮挡、画面不匹配或连接断开时，不要开始任务。

### 「DXGI 远程」采集什么

「DXGI 远程」从控制电脑的显示输出采集。选择显示器时采样整个显示器；选择 RustDesk 窗口时按窗口矩形取图，再裁掉标题栏和黑边。DXGI 读取的是桌面合成后的像素，不是 RustDesk 内部视频流。其他应用盖住窗口时，遮挡内容也会被截到。鼠标和键盘则走单独的 `SendInput` 路径，不是 RustDeskMCP。

为 RustDesk 选择「DXGI 远程」，采集目标和计划使用的输入目标都绑定同一个远程桌面窗口。保持窗口前台、可见且无遮挡，根据当前窗口尺寸重新核对裁剪和 1920×1080 输出，不照抄历史坐标。只读预检通过也不代表已验证真实输入转发、松键和停机；在完成这些验证前不要启动自动日常或周常。`beta.56` 的首帧重试不解决窗口遮挡。

## RustDeskMCP 只读预览（本地候选版）

在控制电脑上使用候选原生程序的 `--rustdesk-preview --root <安装目录> --data <独立配置目录>`。配置必须绑定目标设备，使用 `capture.source=rustdesk_mcp`、`kmbox.protocol=rustdesk_preview_only` 和 `kmbox.dry_run=true`。不要同时指定 `--run-task`。此入口不是上游 beta.56 原版的功能。

如果窗口报告 `RustDeskMCP peer or connection mismatch` 且实测为 0 FPS，不要关闭身份校验或改用本机输入。会话可能已创建，但显示尺寸还没就绪；修复版 MCP 最多等待同一会话两秒，不会为这次等待换用其他会话。以窗口中的正数“预览 FPS”和“采集实测 FPS”验证画面更新，不能只看“设备连接完成”。这只验证预览，不验证任务输入或自动日常。

## RustDeskMCP 菜单测试（尚未通过实机验收）

`--rustdesk-menu-probe` 使用独立配置，只允许 F2 和 Esc。打开窗口只连接预览，不会自动按键；它不支持鼠标、战斗或日常任务。不要把只读预览配置直接改成可写，也不要与 `--run-task` 同用。

验收时，分别核对菜单打开和关闭后的远端新画面、两个按键的松开回执，以及本机前台窗口是否保持不变。若前台窗口变化，立即停止；重新检查进程和回环监听，不要假定旧预览已恢复。构建成功和输入回执都不能代替这项验收。

## RustDesk 单步入口

[SaveMyLiver 单步脚本](../../tools/rustdesk_dualpc.py)使用本机回环 RustDeskMCP，不启动独立 DualPC。先由用户建立连接，再运行 `inspect --peer-id <目标设备ID>` 核对画面；不要照抄其他设备的 ID。输入前需要人工确认，操作后必须查看新帧。单步成功不能证明远程游戏进程身份、重连或连续任务可靠。命令和验收边界见 [RustDeskMCP 运行说明](../../docs/operations/rustdesk-mcp.md)。
