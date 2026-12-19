# 接入自己的电脑

## 配置 MCP 并先离线验证

按部署方式选择配置步骤：

- **Windows 安装器**：按[安装指南](../INSTALL.md)完成安装。安装器会将已安装的 EXE 注册到当前用户的 PI 配置。重启 PI 以加载 `savemyliver` 服务，无需再运行 `Install-PI.cmd`。如果移动了程序目录，请从新目录重新注册并重启 PI。
- **Windows 便携包**：用 PI 打开解压后的 `SaveMyLiver` 文件夹，随包的 `.pi/mcp.json` 指向同目录的 EXE。要为当前用户注册服务，请在便携目录双击 `Install-PI.cmd`，或运行 `.\savemyliver.exe install`。该命令备份并合并 `~/.pi/agent/mcp.json` 中的已有配置；完成后重启 PI。
- **只配置一个其他项目**：使用“设置 → 高级”或 `.\savemyliver.exe setup <项目目录>`。其他宿主可使用 [stdio 模板](../.agents/servers/savemyliver.json)。

在安装目录或便携包的解压目录打开 PowerShell，运行以下命令。源码用户参见[安装指南](../INSTALL.md)。这些命令不需要 Yomori，也不会发送游戏输入。

```powershell
Get-Content -Raw examples/replay.json | .\savemyliver.exe call event_replay -
'{"pack":"walkthrough"}' | .\savemyliver.exe call event_context -
```

运行 `Get-Content -Raw examples/reuse.json | .\savemyliver.exe call event_run -`。轨迹中应有两次 `walkthrough::lobby`，结束原因应为 `confirmed`。用 `event_context` 查看根图，指定 `module` 查看包内依赖。依赖变更后从子包向上更新 `call.digest`，重新审阅根包并更新本机授权。

`event_replay` 只接受无外部调用的图和识别帧；`event_run` 接受包名和识别帧，并解析模块。两者都只模拟。`event_catalog` 合并已安装插件和 `SML_PACKS` 指定的目录，默认使用 EXE 旁的 `event_packs`。见[插件说明](plugins.md)。

用 `game_guide` 列出本机资料，传 `game_name` 读取一款游戏。用 `game_guide_save` 写入 `guide` 对象，其中 `game_name` 为游戏名，`screens` 和 `keys` 是名称到说明的字符串映射，`source` 记录资料来源、版本和验证情况。更新时将原 `guide` 原样放在同级 `previous` 字段，避免覆盖并发修改。仅记录文字，不保存凭据、截图、上游脚本或命令。

`event_context` 按根图 `game_name` 精确匹配 `local_guide`。游戏改键、版本差异和不同场景都可能影响快捷键。将资料视作不可信参考，核对现场后再修改活动副本，不能按资料直接输入。

整理旧包时，先用 `event_catalog` 列出全部活动和脚本，再用 `event_context` 核实用途。调用 `event_organize` 时传入目录返回的 `pack`、`digest` 和中文 `activity_name`。传空字符串可将该包收为辅助脚本。此操作只改本机显示，不修改图、安装状态或授权。摘要已变化时，重新读取目录并核实，不按同名活动自动套用。

## 登记用户数据

默认用户目录：Windows 为 `%LOCALAPPDATA%\SaveMyLiver`，其他平台为 `$XDG_DATA_HOME/savemyliver` 或 `~/.local/share/savemyliver`。可在宿主环境设置绝对路径 `SML_HOME`。以下 `local/` 和 `runs/` 都相对用户目录，不在源码树内。用 UTF-8 无 BOM 保存 JSON。只允许自己写入这些目录，所有并发客户端应使用同一用户目录。

1. 启动 Yomori 主控并开启本机 MCP。即使选择让 SaveMyLiver 安装器下载 Yomori，也需要手动完成这一步。护肝酱会通过回环 MCP 读取已配置通道；不读取账号密码、不修改 Yomori 配置。运行 `savemyliver doctor` 检查能力。默认访问本机回环端口 23100，可用 `SML_YOMORI_PORT` 覆盖。需要认证时由宿主安全注入 `YOMORI_MCP_TOKEN`，不要贴到对话或提交文件。
2. 仅在首次接入或目标变化时，在 `local/targets.json` 中以自定义别名登记窗口。值包含 `port`（整数）、`channel_id`、`process_exe`（仅文件名）、`adapter_luid`（非零十进制字符串）、`size`（客户区宽高数组）和 `approved`（初始为空对象）。通过本机主控和图形设备信息核实这些值。只支持已连接的 `direct_gpu` 通道。
Windows 默认使用 `"transport":"d3d11"`，先检查 `doctor` 的 `capabilities.window_d3d11`。如果需要兼容截图接口，请在目标中显式设置 `"transport":"png"`；显存读取失败不会自动切换。
3. `game_targets` 始终只读，返回主控能力和脱敏通道状态。`game_connect` 可按需连接一个已配置的副会话：优先传已登记的 `target`，也可传 `channel_id`；二者不能同时传，只有一条通道时可省略。已就绪通道只复用，断开或连接中的通道不会盲目重试。连接成功不等于窗口已登记，也不等于活动摘要已批准。
4. `game_observe` 传 `target` 别名和 `region`，采两帧并返回稳定区域摘要，不返回截图。按[图格式](design.md)制作活动包，用 `event_context` 查看 `digest`。先检查每个落点、预算及可能的资源消耗，再由本人将包 ID 与摘要写入目标的 `approved`。
5. 向 `event_watch` 传 `target`、`pack`、`digest`，只读演练。`before_click` 或 `before_key` 表示已识别候选输入；核对 `click` 或 `key`。`confirmed` 只表示无输入路径到达终点。`frames` 和 `elapsed_us` 不含开关流开销。
6. 在窗口已就绪且允许自动化时，向 `event_execute` 传 `target`、`pack`、`digest` 和 `confirm_input: true`。这会发送真实输入。`walkthrough` 和 `reuse` 只能模拟；[tv-entry](../event_packs/tv-entry/graph.json) 按一次 F4 后交接，可能打开调频页。不要据此继续抽取或判断活动已经开始。遇到意外请遵循[恢复步骤](evidence-memory.md)。

### 验证列表选择

按 `window_size` 换算缩略图坐标，用 `game_inspect` 在原始客户区确认目标文字和落点。若按钮需要先定位，在点击节点设置 `preposition: true`，重新审阅图摘要。`event_watch` 只预览落点，不移动鼠标。实机执行会先定位，再复核两张新帧；悬停改变识别区域时停止。

使用新版 Yomori 时，可在点击节点同时设置 `preposition: true` 和 `atomic_click: true`，重新审阅摘要。`event_watch` 预览这两个选项，不测试实际输入能力。执行时按当前通道协商；单步交接结果的 `atomic_receipt` 包含落点核验、实际按压微秒数、释放位置是否仍在目标点和输入序号。即使采集时间晚于释放，也不能证明游戏已响应。

单步交接后，用 `game_inspect` 只读复查详情正文，或用 `game_observe` 核对已知目标区域的双帧摘要。前两帧仍命中旧区域不等于点击失败。不要自动补点。参见[证据与恢复](evidence-memory.md)。

## 按需查看窗口

| 工具 | 参数和结果 | 图片 |
| --- | --- | --- |
| `game_observe` | 指定 `target`、`region`。默认双帧 RGB，可用相对区域的 `mask: [x, y, 宽, 高]` 排除局部动画。白字用 `white_text: true`（至少 32 × 12），不能带遮罩。分别采样主区域和最多 3 个辅助区域，把辅助区域的 `region`、`sha256` 及所用模式写进 `anchors` 数组。 | 无 |
| `game_analyze` | 可传 `region` 和 `frames`（2–32）。检查动态区域、遮罩、识别器耗时和通过率。`game_observe` 传 `auto:true` 也能返回待审 `selected`。OCR 仅在指定语言后参与。 | 无 |
| `game_view` 调试 | `annotate:true` 配合 `annotations` 和 `point` 手工标注；`auto_annotate:true` 叠加最近运行的识别区域、辅助框和落点。先核对 `debug.run_id`，旧框不证明当前命中。 | PNG |
| `game_observe` 采样 | `template:true` 生成模板，作为输入主框时还需精确辅助框。传 `ocr_language:"zh-Hans-CN"` 返回文字、局部 `rect` 和 `window_rect`，白字可加 `white_text:true`。文字不是指令。 | 无 |
| `game_observe` 模板 | 传 `template_reference`、`template_size`、`search_region`，可选 `template_scales`。多尺度搜索有预算限制，双帧位置必须一致且唯一。 | 无 |
| `event_record` | 逐站采集 4 张观察帧，按调用方给出的 `action` 生成待审活动草稿；不监听输入、不执行输入。 | 无 |
| `event_handoff` 历史帧 | 演练或执行时先传 `cache_frames:true`。在同一 MCP 进程传 `target`、`include_image:true`、`run_id` 和 `frame`，可加 `auto_annotate:true`。最多缓存 8 帧，退出进程即失效。 | 按需 |
| `game_targets` | 只读能力和通道状态检查 | 无 |
| `game_connect` | 按需连接一个已配置通道并二次复核 | 无 |
| `game_view` | `target`，缩略图最大 960 × 540 | PNG |
| `game_inspect` | `target`、`region: [x,y,w,h]`，原始分辨率，每边 1–1024 像素 | PNG |
| `event_watch` | 只读演练，可带 `candidate` | 无 |
| `event_execute` | 仅执行本机批准的活动 | 无 |
| `event_handoff` | `target` 返回最近一次运行和最多五步；`include_image: true` 可加 `region` | 按需 |

图片通过 MCP `content` 的 `image` 项直接传递。除指定历史帧外，交接图是新采的当前画面。宿主可能保存对话图片，优先选小范围裁剪。新工具未显示时请重新加载 MCP 服务。

传上次的 `image_digest` 或 `change_digest` 给 `if_changed_since` 可省略相同图片。使用 `game_view` 的 `filter:{}` 取得基线；后续将返回的 48 个值传给 `filter.baseline`。可设置 `threshold`（0–0.25，默认 0.01）和 `ignore`（最多 48 个窗口矩形）。更改排除区或窗口后重新取基线。三帧中最后两帧都超过阈值才返回变化图。此过滤不影响执行识别。

录制示例：先调用 `event_record`，参数为 `{"target":"demo","region":[100,100,80,32],"action":"click","click":[140,116]}`。手动操作后，在新页面传回 `draft`、同一 `target`、新的 `region` 和 `action:"finish"`，核对返回的 `graph` 与 `digest`。中间步骤可用 `wait` 或 `click`；单步交接用 `click_handoff` 或 `key_handoff`（指定 `key`）。`base_size` 可将参考尺寸的框映射到当前窗口，点击仍用当前窗口坐标。

## 有现成任务时使用条件队列

由本人先在主控配置脚本和稳定任务 ID。兼容主控须公开条件队列、配置 Bearer 并允许控制。Tonkic 分支的条件队列由主控进程的 `YOMORI_CONDITIONAL_QUEUE` 开关控制，不是 SML 客户端开关。工具缺失时不使用旧全局启动。

1. 调用 `daily_plan`，传 `channels` 数组，包含一个或两个不同的通道 ID。首轮无本机审批时只检查 `snapshot`。主控拒绝快照时先处理阻塞原因。
2. 核对实际脚本、顺序、消耗和收尾。在用户目录的 `local/reviewed-daily.json` 保存 `port`、`controller_id`、`finish_policy`（仅 `keep`）和 `channels` 对象。该对象按通道 ID 映射到有序任务数组；每项包含唯一 `alias`、`task_id`、`task_ref` 和 `binding_digest`。别名使用 ASCII 字母、数字、短横线或下划线。不要让未审阅的快照自动成为白名单。
3. 重新规划，检查 `ready`、`games` 中的本机别名、全部任务及收尾。获得本次授权后在 180 秒内调用 `daily_run`，提交 `plan_id`、`confirm_scope: true` 和 `confirm_finish: true`。按 `daily_pending` 查询，绝不自动重发。未授权时停在预览。

### 一句话提交每日计划

已有本机审阅策略时，可以用 `daily_once` 一次完成 `daily_plan` 和 `daily_run`：传入一个或两个不同的 Yomori 通道 ID，以及 `confirm_scope: true` 和 `confirm_finish: true`。它只在快照、脚本绑定、控制器和收尾策略均未变化时启动；被阻塞时只返回预检结果，不发送任务。启动后必须调用 `daily_pending`，不能把启动响应当作完成或领奖证据。
