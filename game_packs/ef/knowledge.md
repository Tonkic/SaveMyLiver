# 明日方舟：终末地 / OK-EF

通用活动使用[多游戏活动 MCP 标准](../../docs/operations/game-mcp.md)。OK-EF 的日常任务是专用能力；能启动游戏不代表已验证所有子模块或无人值守重放。

第三方后端：[ok-end-field](https://github.com/AliceJump/ok-end-field)。本机只使用 `third_party/OK-EF/`（当前固定到正式版 `v2.0.33`）；旧安装仅作配置参考。启动、版本记录和验收条件见[在 Yomori 通道运行 OK-EF](../../third_party/README.md#在-yomori-通道运行-ok-ef)。

「日常奖励」（`DailyRewardTask`）是上游的独立任务，处理行动手册和通行证奖励，不等于包含基建、商店、战斗等操作的聚合「日常任务」（`DailyTask`）。SaveMyLiver 未实现 OK-EF 原生适配器，通过 `tools/ok-ef-gamer.cmd --close-game --daily-reward` 按类名解析当前版本的任务序号并在目标 Yomori 会话内同用户提权执行（`v2.0.27` 为任务 `17`，`v2.0.33` 调整为任务 `16`）；版本或界面变化后仍须重新核验，不承诺无人值守重放。

2026-11-28（历史实测，`v2.0.27`）：`Gamer` 验证能打开第三方 OK-EF 界面并启动 `Endfield.exe`；在默认自动解码下，Yomori 内嵌画面等待视频关键帧超时断开，断开时游戏进程仍在。恢复后以新画面确认登录和游戏窗口，不根据旧帧重启。

2026-12-04（实机已验证，`v2.0.27` 实跑 + `v2.0.33` 升级预检）：主控切换软件解码（`decode_backend=software`、`render_backend=software`）并在 `Gamer` 保存登录态后，实机完成自动进入游戏、按 `F8` 领取「日常·寻机启事」奖励与额外礼盒、核对通行证并退游闭环（耗时 `01:04`，退出码 `0`），随后从干净桌面冷启动免登录复验通过（耗时 `01:44`，退出码 `0`）。同日升级到 `v2.0.33` 后，`ok-ef-gamer.cmd --check` 已验证环境与 `DailyRewardTask` 序号解析（`16`）正常；`v2.0.33` 尚待下一次日常刷新后复跑实机领奖。聚合「日常任务」（`-t 1`）开启前须单独核验各子任务配置。
