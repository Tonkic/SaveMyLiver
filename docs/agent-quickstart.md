# 接入自己的电脑

## 连接宿主并离线验证

以下 PowerShell 命令在 Windows x64 便携包的解压目录执行。源码用户先按[安装指南](../INSTALL.md)构建。

1. 配置 MCP 宿主。在 PI 中，双击 `savemyliver.exe`，选择“接入与设置 → 一键配置 MCP”，再选择项目目录。也可以运行 `.\savemyliver.exe setup 'C:\path\to\project'`，将示例路径替换为实际项目目录。程序更新 `.pi/mcp.json` 中的 `savemyliver` 条目，保留其他服务器。改写已有文件前，程序在项目的 `.pi` 下保存备份；备份可能含私有设置，请勿上传。其他宿主可参考 [stdio 模板](../.agents/servers/savemyliver.json)，将 `command` 设为 EXE 的绝对路径，将 `args` 设为 `["mcp"]`。
2. 重启宿主，在宿主中确认能列出 `event_catalog` 和 `event_watch`。移动 EXE 后重新配置。若宿主未列出工具，检查配置的 EXE 路径及启动参数。`.\savemyliver.exe tools` 只列出当前 EXE 提供的工具，不能证明宿主已连接。
3. 在解压目录运行以下命令。第一条回放合成识别帧，不连接游戏；第二条读取示例根图。

```powershell
Get-Content -Raw examples/replay.json | .\savemyliver.exe call event_replay -
'{"pack":"walkthrough"}' | .\savemyliver.exe call event_context -
```

运行 `Get-Content -Raw examples/reuse.json | .\savemyliver.exe call event_run -` 验证模块复用。轨迹应出现两次 `walkthrough::lobby`，结束原因应为 `confirmed`。调用 `event_context` 时可指定 `module` 查看同一插件内的依赖图。若修改依赖，从子图向上更新 `call.digest`，再审阅根图和新的授权摘要。

`event_replay` 接受不含外部调用的图和识别帧；`event_run` 接受包名和识别帧，并解析模块。两者都只模拟。`event_catalog` 合并已安装插件和目录图；同名时优先使用已安装插件。设置 `SML_PACKS` 可指定目录图位置。未设置时，程序查找 EXE 旁的 `event_packs`；若该目录不存在且当前目录有 `Cargo.toml`，则查找当前目录下的 `event_packs`。参见[插件说明](plugins.md)。

## 登记目标并演练

默认用户目录：Windows 为 `%LOCALAPPDATA%\SaveMyLiver`，其他平台为 `$XDG_DATA_HOME/savemyliver` 或 `~/.local/share/savemyliver`。可在宿主环境设置绝对路径 `SML_HOME`。以下 `local/` 和 `runs/` 都相对用户目录，不在源码树内。用 UTF-8 无 BOM 保存 JSON。只允许自己写入这些目录，所有并发客户端应使用同一用户目录。

1. 在 Yomori 中完成独立副会话连接、游戏登录并开启本机 MCP。运行 `.\savemyliver.exe doctor`，检查通道、尺寸和能力。默认访问本机回环端口 23100，可用 `SML_YOMORI_PORT` 覆盖。需要认证时由宿主安全注入 `YOMORI_MCP_TOKEN`，不要贴到对话或提交文件。
2. 在 `local/targets.json` 中，以自定义别名为键。值包含 `port`（整数）、`channel_id`、`process_exe`（仅文件名）、`adapter_luid`（非零十进制字符串）、`size`（客户区宽高数组）和 `approved`（初始为空对象）。通过本机主控和图形设备信息核实这些值。只支持已连接的 `direct_gpu` 通道。Windows 默认使用 `"transport":"d3d11"`，先检查 `doctor` 的 `capabilities.window_d3d11`。如果需要兼容截图接口，请在该目标中显式设置 `"transport":"png"`。显存读取失败不会自动切换。
3. 向 `game_observe` 传 `target` 别名和 `region`，检查双帧区域摘要。按[图格式](design.md)制作活动包，用 `event_context` 查看其图摘要 `digest`。不要使用归档的 SHA-256 或图片摘要来授权执行。
4. 向 `event_watch` 传 `target`、`pack`、`digest`，只读演练。这一步不需要输入授权。`before_click` 或 `before_key` 表示已识别候选输入；核对返回的 `click` 或 `key`。`confirmed` 只表示无输入路径到达图终点。`frames` 和 `elapsed_us` 不含开关流开销。
5. **下一步会发送真实输入。** 仅在窗口已就绪且允许自动化时，检查每个落点、功能键、预算和可能的资源消耗。由你将包 ID 和已审阅的图摘要写入该目标的 `approved`，再向 `event_execute` 传 `target`、`pack`、`digest` 和 `confirm_input: true`。安装、更新或演练都不授予新图摘要的权限。

`walkthrough` 和 `reuse` 只能模拟。[tv-entry](../event_packs/tv-entry/graph.json)按一次 F4 后交接，可能打开调频页。不要据此判断活动已经开始。遇到意外请遵循[恢复步骤](evidence-memory.md)。

## 按需查看窗口和最近运行

| 工具 | 参数和结果 | 图片 |
| --- | --- | --- |
| `game_observe` | `target`、`region`，双帧稳定的 RGB 摘要 | 无 |
| `game_view` | `target`，缩略图最大 960 × 540 | PNG |
| `game_inspect` | `target`、`region: [x,y,w,h]`，原始分辨率裁剪，每边 1–1024 像素 | PNG |
| `event_watch` | 只读演练，可带 `candidate` | 无 |
| `event_execute` | 仅执行本机批准的活动，不接受 `candidate` | 无 |
| `event_handoff` | `target`，返回 `run` 和最多五步；没有记录时 `run` 为 `null`。加 `include_image: true` 才能请求图片并指定 `region` | 按需 |

图片通过 MCP `content` 的 `image` 项传递。要省略相同图片，把上一次的 `image_digest` 作为 `if_changed_since` 的值传入；相同时返回 `unchanged: true`，不返回图片。使用 `event_handoff` 时，只有 `include_image: true` 才能传 `if_changed_since`。

交接图是重新采集的当前画面，不是故障瞬间的截图。宿主可能保存对话图片，请优先裁剪所需区域，避开私人信息。若只需查看运行记录，不要请求图片。收到 `route: slow` 时，按[插件修复步骤](plugins.md)操作；不要重放已执行的输入。

## 有现成任务时使用条件队列

由本人先在主控配置脚本和稳定任务 ID。兼容主控须公开条件队列、配置 Bearer 并允许控制。Tonkic 分支的条件队列由主控进程的 `YOMORI_CONDITIONAL_QUEUE` 开关控制，不是 SML 客户端开关。工具缺失时不使用旧全局启动。

1. 调用 `daily_plan`，传 `channels` 数组，包含一个或两个不同的通道 ID。首轮无本机审批时只检查 `snapshot`。主控拒绝快照时先处理阻塞原因。
2. 核对实际脚本、顺序、消耗和收尾。在用户目录的 `local/reviewed-daily.json` 保存 `port`、`controller_id`、`finish_policy`（仅 `keep`）和 `channels` 对象。该对象按通道 ID 映射到有序任务数组；每项包含唯一 `alias`、`task_id`、`task_ref` 和 `binding_digest`。别名使用 ASCII 字母、数字、短横线或下划线。不要让未审阅的快照自动成为白名单。
3. 重新规划，检查 `ready`、`games` 中的本机别名、全部任务及收尾。获得本次授权后在 180 秒内调用 `daily_run`，提交 `plan_id`、`confirm_scope: true` 和 `confirm_finish: true`。按 `daily_pending` 查询，绝不自动重发。未授权时停在预览。
