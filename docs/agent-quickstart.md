# 接入自己的电脑

## 先离线验证

按[安装指南](../INSTALL.md)构建。在仓库根目录启动 `cargo run --locked -- mcp`，或让宿主使用 [stdio 配置](../.agents/servers/savemyliver.json)。更改配置后重启宿主。运行 `savemyliver tools` 查看参数；未全局安装则用 `cargo run --locked --` 替代 `savemyliver`。

```powershell
Get-Content -Raw examples/replay.json | cargo run --locked -- call event_replay -
'{"pack":"walkthrough"}' | cargo run --locked -- call event_context -
```

要验证模块复用，请在仓库根目录的 PowerShell 中运行：

```powershell
Get-Content -Raw examples/reuse.json | cargo run --locked -- call event_run -
```

检查 `trace` 中是否有两次 `walkthrough::lobby`，以及 `reason` 是否为 `confirmed`。这只确认示例识别帧驱动的流程，不读取窗口，也不授权输入。

`event_replay` 接受不含 `call` 的图和识别帧。含模块调用时，改用 `event_run`，传包名和识别帧。两者都只模拟。包目录取自 `SML_PACKS`，未设置时使用当前目录下的 `event_packs`。只从可信仓库启动 Cargo。第三方活动包应作为数据单独检查，不要执行其中的构建命令。

## 登记用户数据

默认用户目录：Windows 为 `%LOCALAPPDATA%\SaveMyLiver`，其他平台为 `$XDG_DATA_HOME/savemyliver` 或 `~/.local/share/savemyliver`。可在宿主环境设置绝对路径 `SML_HOME`。以下 `local/` 和 `runs/` 都相对用户目录，不在源码树内。用 UTF-8 无 BOM 保存 JSON。只允许自己写入这些目录，所有并发客户端应使用同一用户目录。

1. 在 Yomori 中完成独立副会话连接、游戏登录并开启本机 MCP。运行 `savemyliver doctor`，检查通道、尺寸和能力。默认访问本机回环端口 23100，可用 `SML_YOMORI_PORT` 覆盖。需要认证时由宿主安全注入 `YOMORI_MCP_TOKEN`，不要贴到对话或提交文件。
2. 在 `local/targets.json` 中，以自定义别名为键。值包含 `port`（整数）、`channel_id`、`process_exe`（仅文件名）、`adapter_luid`（非零十进制字符串）、`size`（客户区宽高数组）和 `approved`（初始为空对象）。通过本机主控和图形设备信息核实这些值。只支持已连接的 `direct_gpu` 通道。
3. 为目标选择帧传输方式。省略 `transport` 的旧配置现在也会选择 `d3d11`。此方式仅在 Windows 上可用；使用前确认 `doctor` 返回 `capabilities.window_d3d11: true`。该字段不验证目标能否读帧。要保留原来的截图方式，请在该目标中显式设置 `"transport":"png"`。显存读取失败时不会自动切换。

## 观察窗口并授权活动包

1. 调用 `game_observe`，传入 `target` 别名和 `region`。成功时返回两帧一致的区域摘要 `sha256`、窗口尺寸和 `first_us`、`second_us`，不返回截图，也不授予输入权限。如果读取或复核失败，先核对传输方式和目标绑定，不要直接执行活动包。
2. 按[图格式](design.md)制作活动包。调用 `event_context` 查看根包的 `digest` 和 `dependencies`。逐个打开 `dependencies` 列出的包，核对摘要、点击落点、预算及可能的资源消耗。依赖变更后，从子包向上更新所有受影响的 `call.digest`，重新审阅根包和依赖，再由本人将根包 ID 与新摘要写入目标的 `approved`。根包授权不允许单独运行子包。
3. **下一步会真实点击。** 确认目标窗口已就绪、用户已授权且游戏允许自动化，再向 `event_execute` 传 `target`、`pack`、`digest` 和 `confirm_input: true`。共享示例只有模拟图，不能用于此步。成功返回 `graph_terminal` 时，另行核对游戏结算。出现意外时停止，参见[恢复步骤](evidence-memory.md)。

## 有现成任务时使用条件队列

由本人先在主控配置脚本和稳定任务 ID。兼容主控须公开条件队列、配置 Bearer 并允许控制。Tonkic 分支的条件队列由主控进程的 `YOMORI_CONDITIONAL_QUEUE` 开关控制，不是 SML 客户端开关。工具缺失时不使用旧全局启动。

1. 调用 `daily_plan`，传 `channels` 数组，包含一个或两个不同的通道 ID。首轮无本机审批时只检查 `snapshot`。主控拒绝快照时先处理阻塞原因。
2. 核对实际脚本、顺序、消耗和收尾。在用户目录的 `local/reviewed-daily.json` 保存 `port`、`controller_id`、`finish_policy`（仅 `keep`）和 `channels` 对象。该对象按通道 ID 映射到有序任务数组；每项包含唯一 `alias`、`task_id`、`task_ref` 和 `binding_digest`。别名使用 ASCII 字母、数字、短横线或下划线。不要让未审阅的快照自动成为白名单。
3. 重新规划，检查 `ready`、`games` 中的本机别名、全部任务及收尾。获得本次授权后在 180 秒内调用 `daily_run`，提交 `plan_id`、`confirm_scope: true` 和 `confirm_finish: true`。按 `daily_pending` 查询，绝不自动重发。未授权时停在预览。
