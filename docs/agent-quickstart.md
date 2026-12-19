# 接入自己的电脑

## 配置宿主并离线验证

使用 Windows 便携包时，按以下步骤配置 PI：

1. 双击 `savemyliver.exe`。右键桌宠，选择“设置”，打开管理器的“接入与设置”页面。
2. 在“连接 Agent”下选择“一键配置 MCP…”，再选择 PI 项目文件夹。程序使用当前 EXE，备份已有的 `.pi/mcp.json` 并合并配置。不要上传可能含私有设置的备份。
3. 重启 PI。在解压目录运行 `.\savemyliver.exe tools`，核对 EXE 提供的工具。此命令不会验证宿主已连接；请在宿主中另行确认 SaveMyLiver 工具可用。

也可以运行 `.\savemyliver.exe setup <项目目录>` 配置 PI；将 `<项目目录>` 替换为 PI 项目路径。其他宿主按 [stdio 模板](../.agents/servers/savemyliver.json)填入 EXE 的绝对路径，参数为 `mcp`，然后重启宿主。移动 EXE 后，重新配置其路径。以下示例在解压目录执行；源码用户参见[安装指南](../INSTALL.md)。

```powershell
Get-Content -Raw examples/replay.json | .\savemyliver.exe call event_replay -
'{"pack":"walkthrough"}' | .\savemyliver.exe call event_context -
```

运行 `Get-Content -Raw examples/reuse.json | .\savemyliver.exe call event_run -`。轨迹中应有两次 `walkthrough::lobby`，结束原因应为 `confirmed`。用 `event_context` 查看根图，指定 `module` 查看包内依赖。依赖变更后从子包向上更新 `call.digest`，重新审阅根包并更新本机授权。

`event_replay` 只接受无外部调用的图和识别帧；`event_run` 接受包名和识别帧，并解析模块。两者都只模拟。`event_catalog` 合并已安装插件和 `SML_PACKS` 指定的目录，默认使用 EXE 旁的 `event_packs`。见[插件说明](plugins.md)。

## 登记用户数据

默认用户目录：Windows 为 `%LOCALAPPDATA%\SaveMyLiver`，其他平台为 `$XDG_DATA_HOME/savemyliver` 或 `~/.local/share/savemyliver`。可在宿主环境设置绝对路径 `SML_HOME`。以下 `local/` 和 `runs/` 都相对用户目录，不在源码树内。用 UTF-8 无 BOM 保存 JSON。只允许自己写入这些目录，所有并发客户端应使用同一用户目录。

在 Windows 管理器中，选择“设置”，将指针停在“本机配置”上可查看管理器使用的 `local/targets.json` 路径。

1. 在 Yomori 中完成独立副会话连接、游戏登录并开启本机 MCP。运行 `savemyliver doctor`，检查通道、尺寸和能力。默认访问本机回环端口 23100，可用 `SML_YOMORI_PORT` 覆盖。需要认证时由宿主安全注入 `YOMORI_MCP_TOKEN`，不要贴到对话或提交文件。
2. 在 `local/targets.json` 中，以自定义别名为键。值包含 `port`（整数）、`channel_id`、`process_exe`（仅文件名）、`adapter_luid`（非零十进制字符串）、`size`（客户区宽高数组）和 `approved`（初始为空对象）。通过本机主控和图形设备信息核实这些值。只支持已连接的 `direct_gpu` 通道。Windows 默认使用 `"transport":"d3d11"`，先检查 `doctor` 的 `capabilities.window_d3d11`。如果需要兼容截图接口，请在该目标中显式设置 `"transport":"png"`。显存读取失败不会自动切换。
3. `game_observe` 传 `target` 别名和 `region`，采两帧并返回稳定区域摘要，不返回截图。按[图格式](design.md)制作活动包，用 `event_context` 查看 `digest`。先检查每个落点、预算及可能的资源消耗，再由本人将包 ID 与摘要写入目标的 `approved`。
4. 向 `event_watch` 传 `target`、`pack`、`digest`，只读演练。`before_click` 或 `before_key` 表示已识别候选输入；核对 `click` 或 `key`。`confirmed` 只表示无输入路径到达终点。`frames` 和 `elapsed_us` 不含开关流开销。
5. 在窗口已就绪且允许自动化时，向 `event_execute` 传 `target`、`pack`、`digest` 和 `confirm_input: true`。这会发送真实输入。`walkthrough` 和 `reuse` 只能模拟；[tv-entry](../event_packs/tv-entry/graph.json) 按一次 F4 后交接，可能打开调频页。不要据此继续抽取或判断活动已经开始。遇到意外请遵循[恢复步骤](evidence-memory.md)。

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
