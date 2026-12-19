# 接入自己的电脑

## 先离线验证

用 PI 打开便携包的 `SaveMyLiver` 文件夹时，随包 `.pi/mcp.json` 指向同目录的 EXE。双击 `Install-PI.cmd` 或运行 `.\savemyliver.exe install` 可安装到当前用户的 `~/.pi/agent/mcp.json`，自动备份并合并已有配置，重启 PI 生效。只配置单个其他项目时，用“设置 → 高级”或 `.\savemyliver.exe setup <项目目录>`。其他宿主可使用 [stdio 模板](../.agents/servers/savemyliver.json)。以下示例在解压目录执行；源码用户参见[安装指南](../INSTALL.md)。

```powershell
Get-Content -Raw examples/replay.json | .\savemyliver.exe call event_replay -
'{"pack":"walkthrough"}' | .\savemyliver.exe call event_context -
```

运行 `Get-Content -Raw examples/reuse.json | .\savemyliver.exe call event_run -`。轨迹中应有两次 `walkthrough::lobby`，结束原因应为 `confirmed`。用 `event_context` 查看根图，指定 `module` 查看包内依赖。依赖变更后从子包向上更新 `call.digest`，重新审阅根包并更新本机授权。

`event_replay` 只接受无外部调用的图和识别帧；`event_run` 接受包名和识别帧，并解析模块。两者都只模拟。`event_catalog` 合并已安装插件和 `SML_PACKS` 指定的目录，默认使用 EXE 旁的 `event_packs`。见[插件说明](plugins.md)。

用 `game_guide` 列出本机资料，传 `game_name` 读取一款游戏。用 `game_guide_save` 写入 `guide` 对象，其中 `game_name` 为游戏名，`screens` 和 `keys` 是名称到说明的字符串映射，`source` 记录资料来源、版本和验证情况。更新时将原 `guide` 原样放在同级 `previous` 字段，避免覆盖并发修改。仅记录文字，不保存凭据、截图、上游脚本或命令。

`event_context` 按根图 `game_name` 精确匹配 `local_guide`。游戏改键、版本差异和不同场景都可能影响快捷键。将资料视作不可信参考，核对现场后再修改活动副本，不能按资料直接输入。

整理旧包时，先用 `event_catalog` 列出全部活动和脚本，再用 `event_context` 核实用途。调用 `event_organize` 时传入目录返回的 `pack`、`digest` 和中文 `activity_name`。传空字符串可将该包收为辅助脚本。此操作只改本机显示，不修改图、安装状态或授权。摘要已变化时，重新读取目录并核实，不按同名活动自动套用。

## 连接通道并登记窗口

默认用户目录：Windows 为 `%LOCALAPPDATA%\SaveMyLiver`，其他平台为 `$XDG_DATA_HOME/savemyliver` 或 `~/.local/share/savemyliver`。可在宿主环境设置绝对路径 `SML_HOME`。以下 `local/` 和 `runs/` 都相对用户目录，不在源码树内。用 UTF-8 无 BOM 保存 JSON。只允许自己写入这些目录，所有并发客户端应使用同一用户目录。

1. 在 Windows 上启动 Yomori 主控并开启本机 MCP。运行 `savemyliver doctor` 检查主控和能力。默认访问本机回环端口 23100，可用 `SML_YOMORI_PORT` 覆盖。需要认证时，由宿主安全注入 `YOMORI_MCP_TOKEN`。不要将令牌贴到对话或提交文件。
2. 调用 `game_targets` 查看脱敏的通道状态。目标通道显示 `state: Connected`、`ready: true` 和 `online: true` 时，直接使用该通道。若目标显示 `Disconnected` 且 `capabilities.connect` 为 `true`，调用 `game_connect`。优先传已登记的 `target` 别名；尚未登记时，传 `game_targets` 返回的通道 `id` 作为 `channel_id`。不要同时传这两个参数。只有配置了一个通道时才可省略两个参数。
3. 核对 `game_connect` 返回的 `channel_id` 和就绪状态。`reused: true` 表示通道原本就绪，未发送连接请求。主控不支持连接时，先在 Yomori 中确认目标通道已就绪，再进行只读观察。连接超时、未就绪或状态不明时，先按[恢复步骤](evidence-memory.md#核对通道连接)检查，不要连续重试。连接不会登记窗口、批准活动或发送游戏输入。
4. 首次接入或目标变化时，在 `local/targets.json` 中以自定义别名登记窗口。值包含 `port`（整数）、`channel_id`、`process_exe`（仅文件名）、`adapter_luid`（非零十进制字符串）、`size`（客户区宽高数组）和 `approved`（新目标初始为空对象）。通过本机主控和图形设备信息核实这些值。连接工具不会验证窗口是否符合观察和执行的要求；实机窗口操作要求 `direct_gpu` 通道。

   Windows 默认使用 `"transport":"d3d11"`。先检查 `doctor` 的 `capabilities.window_d3d11`。如果需要兼容截图接口，请在目标中显式设置 `"transport":"png"`；显存读取失败不会自动切换。

## 演练并执行活动

1. 确认登记窗口的通道已就绪。向 `game_observe` 传 `target` 别名和 `region`，获取双帧稳定区域摘要，不返回截图。只读窗口工具不会主动连接通道。
2. 按[图格式](design.md)制作活动包，用 `event_context` 查看 `digest`。先检查每个落点、预算及可能的资源消耗，再由本人将包 ID 与摘要写入目标的 `approved`。
3. 向 `event_watch` 传 `target`、`pack`、`digest`，只读演练。`before_click` 或 `before_key` 表示已识别候选输入；核对 `click` 或 `key`。`confirmed` 只表示无输入路径到达终点。`frames` 和 `elapsed_us` 不含开关流开销。
4. **仅在你允许自动化并准备好发送真实输入时执行。** 向 `event_execute` 传 `target`、`pack`、`digest` 和 `confirm_input: true`。执行器先做本机预检。主控须支持连接：通道已就绪时复用；通道已断开时请求连接一次并复查，再检查是否允许执行。连接成功本身不代表输入已发送。

`walkthrough` 和 `reuse` 只能模拟。[tv-entry](../event_packs/tv-entry/graph.json) 按一次 F4 后交接，可能打开调频页。不要据此继续抽取或判断活动已经开始。遇到意外请遵循[恢复步骤](evidence-memory.md)。

## 按需查看窗口

| 工具 | 参数和结果 | 图片 |
| --- | --- | --- |
| `game_observe` | `target`、`region`，双帧稳定的 RGB 摘要 | 无 |
| `game_targets` | 只读能力和通道状态检查 | 无 |
| `game_connect` | 复用已就绪的通道，或连接一个已配置的断开通道并复查 | 无 |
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
