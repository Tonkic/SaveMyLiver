# 接入自己的电脑

## 连接 MCP 宿主

MCP 注册只连接工具，不登记游戏窗口、不授予输入权限，也不启动 Yomori。使用 Windows x64 便携包时，先解压整个 `SaveMyLiver` 文件夹，再按使用范围选择配置方式。已有配置的备份可能包含私有设置，请勿上传。

1. 选择一种配置方式：
   - **只在便携包项目中使用**：用 PI 打开解压后的 `SaveMyLiver` 文件夹。随包的 `.pi/mcp.json` 通过相对路径指向同目录的 EXE。无需另行注册。
   - **为当前用户注册**：双击 `Install-PI.cmd`，或在解压目录的 PowerShell 中运行 `.\savemyliver.exe install`。程序将当前 EXE 注册到 `%USERPROFILE%\.pi\agent\mcp.json`。如果需要改写已有配置，程序先备份，再合并，保留其他服务。移动便携包后重新注册。
   - **只配置另一个 PI 项目**：在管理器中选择“设置 → 高级 → 为其他 PI 项目配置 MCP…”，再选择项目文件夹。也可以运行 `.\savemyliver.exe setup "<项目目录>"`，将 `<项目目录>` 替换为实际路径。这只合并指定项目的 `.pi/mcp.json`。移动 EXE 后重新配置该项目。
2. 注册或修改配置后重启 PI。在 PI 中检查是否列出 `event_catalog`，并调用它查看活动包。只在 PowerShell 中运行 `tools` 可以核对 EXE 支持的工具，但不能确认 PI 已加载服务。

如果注册报告同名服务冲突，先核对配置中 `savemyliver` 项的传输类型和 `url`。程序拒绝覆盖非 stdio 服务或含 `url` 的条目；不要为重试而删除其他服务。

其他宿主可使用 [stdio 模板](../.agents/servers/savemyliver.json)，将命令设为 EXE 的绝对路径，参数设为 `mcp`。修改后重新加载服务。源码用户参见[安装指南](../INSTALL.md)。

## 先离线验证

在解压目录打开 PowerShell，运行以下命令。离线回放不需要游戏窗口或输入权限。

```powershell
Get-Content -Raw examples/replay.json | .\savemyliver.exe call event_replay -
'{"pack":"walkthrough"}' | .\savemyliver.exe call event_context -
```

运行 `Get-Content -Raw examples/reuse.json | .\savemyliver.exe call event_run -`。轨迹中应有两次 `walkthrough::lobby`，结束原因应为 `confirmed`。用 `event_context` 查看根图，指定 `module` 查看包内依赖。依赖变更后从子包向上更新 `call.digest`，重新审阅根包并更新本机授权。

`event_replay` 只接受无外部调用的图和识别帧；`event_run` 接受包名和识别帧，并解析模块。两者都只模拟。`event_catalog` 合并已安装插件和 `SML_PACKS` 指定的目录，默认使用 EXE 旁的 `event_packs`。见[插件说明](plugins.md)。

## 登记用户数据

默认用户目录：Windows 为 `%LOCALAPPDATA%\SaveMyLiver`，其他平台为 `$XDG_DATA_HOME/savemyliver` 或 `~/.local/share/savemyliver`。可在宿主环境设置绝对路径 `SML_HOME`。以下 `local/` 和 `runs/` 都相对用户目录，不在源码树内。用 UTF-8 无 BOM 保存 JSON。只允许自己写入这些目录，所有并发客户端应使用同一用户目录。

1. 在 Yomori 中完成独立副会话连接、游戏登录并开启本机 MCP。运行 `savemyliver doctor`，检查通道、尺寸和能力。默认访问本机回环端口 23100，可用 `SML_YOMORI_PORT` 覆盖。需要认证时由宿主安全注入 `YOMORI_MCP_TOKEN`，不要贴到对话或提交文件。
2. 在 `local/targets.json` 中，以自定义别名为键。值包含 `port`（整数）、`channel_id`、`process_exe`（仅文件名）、`adapter_luid`（非零十进制字符串）、`size`（客户区宽高数组）和 `approved`（初始为空对象）。通过本机主控和图形设备信息核实这些值。只支持已连接的 `direct_gpu` 通道。Windows 默认使用 `"transport":"d3d11"`，先检查 `doctor` 的 `capabilities.window_d3d11`。如果需要兼容截图接口，请在该目标中显式设置 `"transport":"png"`。显存读取失败不会自动切换。
3. `game_observe` 传 `target` 别名和 `region`，采两帧并返回稳定区域摘要，不返回截图。按[图格式](design.md)制作活动包，用 `event_context` 查看 `digest`。先检查每个落点、预算及可能的资源消耗，再由本人将包 ID 与摘要写入目标的 `approved`。
4. 向 `event_watch` 传 `target`、`pack`、`digest`，只读演练。`before_click` 或 `before_key` 表示已识别候选输入；核对 `click` 或 `key`。`confirmed` 只表示无输入路径到达终点。`frames` 和 `elapsed_us` 不含开关流开销。
5. 在窗口已就绪且允许自动化时，向 `event_execute` 传 `target`、`pack`、`digest` 和 `confirm_input: true`。这会发送真实输入。`walkthrough` 和 `reuse` 只能模拟；[tv-entry](../event_packs/tv-entry/graph.json) 按一次 F4 后交接，可能打开调频页。不要据此继续抽取或判断活动已经开始。遇到意外请遵循[恢复步骤](evidence-memory.md)。

## 在管理器中演练窗口活动

1. 登记窗口后，选择“插件 → … → 刷新”，再单击窗口活动的插件名。
2. 核对目标别名。只有一个已登记目标且当前未选中有效目标时，管理器会自动选择它。多个目标时，请核对当前选择，必要时从列表中切换。选择目标不授予输入权限。
3. 选择“只读演练”，在“监控”页查看状态。在“详情”中核对返回结果。只读演练不发送输入。只有核对目标和已获本机批准的摘要后，才选择“运行…”并确认真实输入。

## 按需查看窗口

| 工具 | 参数和结果 | 图片 |
| --- | --- | --- |
| `game_observe` | `target`、`region`，双帧稳定的 RGB 摘要 | 无 |
| `game_view` | `target`，缩略图最大 960 × 540 | PNG |
| `game_inspect` | `target`、`region: [x,y,w,h]`，原始分辨率，每边 1–1024 像素 | PNG |
| `event_watch` | 只读演练，可带 `candidate` | 无 |
| `event_execute` | 仅执行本机批准的活动 | 无 |
| `event_handoff` | `target` 返回最近一次运行和最多五步；`include_image: true` 可加 `region` | 按需 |

图片通过 MCP `content` 的 `image` 项直接传递，不经浏览器或临时文件。传上次的 `if_changed_since`（值为 `image_digest`）可省略相同图片。图片摘要用于去重，不是节点指纹。交接图是重新采集的当前画面，可能含私人信息。宿主可能保存对话图片，优先选小范围裁剪。已连接但缺少新工具时，请重新加载 MCP 服务。

## 有现成任务时使用条件队列

由本人先在主控配置脚本和稳定任务 ID。兼容主控须公开条件队列、配置 Bearer 并允许控制。Tonkic 分支的条件队列由主控进程的 `YOMORI_CONDITIONAL_QUEUE` 开关控制，不是 SML 客户端开关。工具缺失时不使用旧全局启动。

1. 调用 `daily_plan`，传 `channels` 数组，包含一个或两个不同的通道 ID。首轮无本机审批时只检查 `snapshot`。主控拒绝快照时先处理阻塞原因。
2. 核对实际脚本、顺序、消耗和收尾。在用户目录的 `local/reviewed-daily.json` 保存 `port`、`controller_id`、`finish_policy`（仅 `keep`）和 `channels` 对象。该对象按通道 ID 映射到有序任务数组；每项包含唯一 `alias`、`task_id`、`task_ref` 和 `binding_digest`。别名使用 ASCII 字母、数字、短横线或下划线。不要让未审阅的快照自动成为白名单。
3. 重新规划，检查 `ready`、`games` 中的本机别名、全部任务及收尾。获得本次授权后在 180 秒内调用 `daily_run`，提交 `plan_id`、`confirm_scope: true` 和 `confirm_finish: true`。按 `daily_pending` 查询，绝不自动重发。未授权时停在预览。
