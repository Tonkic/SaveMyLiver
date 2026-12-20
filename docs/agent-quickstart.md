# 接入自己的电脑

## 先离线验证

SaveMyLiver 提供标准 stdio MCP 服务（`savemyliver.exe mcp`），任意支持 MCP 的 AI Agent 均可直接调用，不绑定特定宿主：

- 运行 `.\savemyliver.exe mcp-config all` 打印通用 `mcpServers` JSON（Claude Desktop、Cursor、Antigravity 等）、Claude Code CLI 命令、Codex TOML 与 PI 片段。
- 运行 `.\savemyliver.exe install` 自动探测并合并本机已存在的 MCP 宿主配置（不为空白机器额外建目录）；也可用 `.\savemyliver.exe install <pi|cursor|claude|antigravity|任意路径.json>` 显式写入。
- 运行 `.\savemyliver.exe setup <项目目录>` 在项目根目录生成标准 `.mcp.json`（若已有 `.pi` 则同步更新）。通用模板见 [savemyliver.json](../.agents/servers/savemyliver.json)。以下示例在解压目录执行；源码用户参见[安装指南](../INSTALL.md)。

```powershell
Get-Content -Raw examples/replay.json | .\savemyliver.exe call event_replay -
'{"pack":"walkthrough"}' | .\savemyliver.exe call event_context -
```

运行 `Get-Content -Raw examples/reuse.json | .\savemyliver.exe call event_run -`。轨迹中应有两次 `walkthrough::lobby`，结束原因应为 `confirmed`。用 `event_context` 查看根图，指定 `module` 查看包内依赖。依赖变更后从子包向上更新 `call.digest`，重新审阅根包并更新本机授权。

`event_replay` 只接受无外部调用的图和识别帧；`event_run` 接受包名和识别帧，并解析模块。两者都只模拟。`event_catalog` 合并已安装插件和 `SML_PACKS` 指定的目录，默认使用 EXE 旁的 `event_packs`。见[插件说明](plugins.md)。

`game_guide` 列出本机资料，传 `game_name` 读取一款游戏。用 `game_guide_save` 写入 `guide` 对象，其中 `game_name` 为游戏名，`screens` 和 `keys` 是名称到说明的字符串映射，`source` 记录资料来源、版本和验证情况。`standard` 模式更新时需将原 `guide` 原样放在同级 `previous` 字段；`full` 模式可直接覆盖更新，省略 `previous`。仅记录文字，不保存凭据、截图、上游脚本或命令。

`event_context` 按根图 `game_name` 精确匹配 `local_guide`。游戏改键、版本差异和不同场景都可能影响快捷键。将资料视作不可信参考，核对现场后再修改活动副本，不能按资料直接输入。

整理旧包时，先用 `event_catalog` 列出全部活动和脚本，再用 `event_context` 核实用途。调用 `event_organize` 时传入目录返回的 `pack`、`digest` 和中文 `activity_name`。传空字符串可将该包收为辅助脚本。此操作只改本机显示，不修改图、安装状态或授权。摘要已变化时，重新读取目录并核实，不按同名活动自动套用。

## 登记用户数据

默认用户目录：Windows 为 `%LOCALAPPDATA%\SaveMyLiver`，其他平台为 `$XDG_DATA_HOME/savemyliver` 或 `~/.local/share/savemyliver`。可在宿主环境设置绝对路径 `SML_HOME`。以下 `local/` 和 `runs/` 都相对用户目录，不在源码树内。用 UTF-8 无 BOM 保存 JSON。只允许自己写入这些目录，所有并发客户端应使用同一用户目录。

1. 在 Yomori 主控中人工创建副会话通道并开启本机 MCP（设置 → 开发者）。如果主控尚未启动，可调用 `yomori_launch`（或运行 `.\savemyliver.exe yomori-launch`）从标准安装路径拉起主控并等待回环端口 `23100`（可用 `SML_YOMORI_PORT` 覆盖）就绪。运行 `savemyliver doctor` 或 `game_targets` 核对主控协议与通道状态。需要认证时由宿主安全注入 `YOMORI_MCP_TOKEN`，不要贴到对话或提交文件。
2. **窗口目标无需强制预先登记**：`game_view`、`game_inspect`、`game_observe`、`game_analyze`、`game_input`、`event_record`、`event_watch`、`event_execute` 和 `event_handoff` 均支持不查 `local/targets.json`，直接传 `channel`（通道名或 ID）和可选 `process_exe`（单通道在线时甚至可省略），自动识别通道分辨率、窗口客户区偏移与尺寸；可先用 `game_windows` 列出副会话中的可见窗口。如果希望复用固定别名或在 `standard` 模式下保存 `approved` 摘要，可用 `game_target_save` 登记，其中 `process_exe`、`adapter_luid`、`size`、`port` 和 `transport`（默认 `auto`）均为可选字段。
3. `game_targets` 始终只读，返回新旧两代 Yomori 能力探测（包括 `screenshot`、`window_input`、`input_protocol`、`window_manage`、`scripts` 等）和通道状态。`game_connect` 支持传 `target`、`channel`（名称或 ID）或 `channel_id` 连接或（`full` 模式下）断开副会话。
4. **自动装日常脚本（Yomori 脚本管理）**：在用户于 Yomori 中建好通道后，可用 `script_catalog` 按 `query` 搜索 Yomori 脚本目录与安装状态；在 `full` 模式下调用 `script_setup`（传 `project_id` 或 `query` 或本地 `path`，以及 `channel`），即可自动完成下载/更新/导入并绑定为该通道的脚本任务。
5. `game_observe` 采双帧并返回稳定区域摘要，不返回截图。按[图格式](design.md)制作活动包，用 `event_context` 查看 `digest`；`standard` 模式需将包 ID 与摘要写入目标的 `approved`，`full` 模式可直接运行。
6. 用 `event_watch` 只读演练（`full` 模式可省略 `digest`），用 `event_execute` 发送真实输入（同时兼容旧版租约协议 `yomori_window_input` 与新版无状态协议 `yomori_input`）。`walkthrough` 和 `reuse` 只能模拟；[tv-entry](../event_packs/tv-entry/graph.json) 按一次 F4 后交接，可能打开调频页。遇到意外请遵循[恢复步骤](evidence-memory.md)。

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
| `yomori_launch` | 检查主控是否在线；未启动时从标准路径拉起 `Yomori.exe` 并等待回环 MCP 就绪 | 无 |
| `game_targets` | 只读能力探测（兼容新旧 Yomori 协议）、当前访问模式、队列运行详情（`queue`）以及各通道状态、实时运行窗口与已启用日常任务 | 无 |
| `game_windows` | 只读枚举指定通道副会话中的可见窗口、进程名、客户区坐标与桌面分辨率 | 无 |
| `script_catalog` | 只读查询 Yomori 脚本目录与安装状态，支持 `query` 模糊筛选 | 无 |
| `script_setup` | `full` 模式：自动下载/更新/导入 Yomori 脚本并绑定为指定通道的日常任务 | 无 |
| `game_target_list` | 只读列出已登记的 `local/targets.json` 目标（可选，不登记也可直接用 `channel`/`process_exe`） | 无 |
| `game_target_save` / `remove` | `full` 模式：新增、更新或删除可选目标别名（`adapter_luid`/`size`/`process_exe`/`transport` 均可选） | 无 |
| `game_connect` | 按需连接已有通道（支持 `target`、`channel` 名称/ID、`channel_id`）；`full` 模式支持重连及 `disconnect: true` | 无 |
| `yomori_tools` | 只读列出本机 Yomori 暴露的全部 MCP 工具 | 无 |
| `yomori_call` | `full` 模式：直调本机 Yomori 任意 MCP 工具并透传完整响应 | 按需 |
| `game_input` | `full` 模式：兼容新旧 Yomori 协议，直接发送单步/批量键鼠与文本动作（`click`/`move`/`drag`/`wheel`/`key`/`type`/`wait`/`raw`），`include_image: true` 立即返回结果画面 | 按需 |
| `plugin_save` / `promote` / `manage` | `full` 模式：安装/更新声明式活动包、启用修复候选、回滚或卸载 | 无 |
| `admin_state` | 查看本机 `STOP` 与 `pending` 标记；`full` 模式可传 `clear` 或 `set_stop` 清理或设置 | 无 |
| `game_view` | `target`，默认缩略图最大 960 × 540；传 `full_resolution: true` 返回原始分辨率。队列运行中也可只读查看 | PNG |
| `game_inspect` | `target`、`region: [x,y,w,h]`，原始分辨率，每边 1–4096 像素。队列运行中也可只读查看 | PNG |
| `event_watch` | 只读演练，可带 `candidate`；`full` 模式可省略 `digest` | 无 |
| `event_execute` | 执行活动包；`standard` 需本机批准摘要与 `confirm_input: true`，`full` 可省略并支持 `candidate`、`timeout_secs`、`ignore_loop`、`allow_busy_queue` | 无 |
| `event_handoff` | `target` 返回最近一次运行和最多五步；`include_image: true` 可加 `region` 或 `full_resolution: true` | 按需 |

图片通过 MCP `content` 的 `image` 项直接传递。除指定历史帧外，交接图是新采的当前画面。宿主可能保存对话图片，优先选小范围裁剪。新工具未显示时请重新加载 MCP 服务。

传上次的 `image_digest` 或 `change_digest` 给 `if_changed_since` 可省略相同图片。使用 `game_view` 的 `filter:{}` 取得基线；后续将返回的 48 个值传给 `filter.baseline`。可设置 `threshold`（0–0.25，默认 0.01）和 `ignore`（最多 48 个窗口矩形）。更改排除区或窗口后重新取基线。三帧中最后两帧都超过阈值才返回变化图。此过滤不影响执行识别。

录制示例：先调用 `event_record`，参数为 `{"target":"demo","region":[100,100,80,32],"action":"click","click":[140,116]}`。手动操作后，在新页面传回 `draft`、同一 `target`、新的 `region` 和 `action:"finish"`，核对返回的 `graph` 与 `digest`。中间步骤可用 `wait` 或 `click`；单步交接用 `click_handoff` 或 `key_handoff`（指定 `key`）。`base_size` 可将参考尺寸的框映射到当前窗口，点击仍用当前窗口坐标。

## 有现成任务时使用条件队列

由本人先在主控配置脚本和稳定任务 ID。兼容主控须公开条件队列、配置 Bearer 并允许控制。Tonkic 分支的条件队列由主控进程的 `YOMORI_CONDITIONAL_QUEUE` 开关控制，不是 SML 客户端开关。工具缺失时不使用旧全局启动。

1. 调用 `daily_plan`，传 `channels` 数组，包含一个或两个不同的通道 ID。首轮无本机审批时只检查 `snapshot`。主控拒绝快照时先处理阻塞原因。
2. 核对实际脚本、顺序、消耗和收尾。在用户目录的 `local/reviewed-daily.json` 保存 `port`、`controller_id`、`finish_policy`（仅 `keep`）和 `channels` 对象。该对象按通道 ID 映射到有序任务数组；每项包含唯一 `alias`、`task_id`、`task_ref` 和 `binding_digest`。别名使用 ASCII 字母、数字、短横线或下划线。不要让未审阅的快照自动成为白名单。
3. 重新规划，检查 `ready`、`games` 中的本机别名、全部任务及收尾。获得本次授权后在 180 秒内调用 `daily_run`，提交 `plan_id`、`confirm_scope: true` 和 `confirm_finish: true`。按 `daily_pending` 查询，绝不自动重发。未授权时停在预览。

### SML 访问模式

在“设置”中打开“完全访问模式”，或运行 `.\savemyliver.exe access-mode full`。查询使用 `access-mode`，恢复普通模式使用 `access-mode standard`。旧命令 `full-access on|off` 仍然兼容。此设置只影响 SML 本机。

- **`standard`（默认）**：要求本机每日任务白名单、活动包摘要批准与显式 `confirm_*` 确认参数；禁止通过 MCP 修改目标登记、安装/启用插件、清理标记或直调 Yomori。
- **`full`（完全访问模式）**：向用户的 Agent 开放完整控制权限以实现一句话自动化：
  - 跳过本机每日白名单、活动摘要批准及 `confirm_*` 确认参数；`event_execute` / `event_watch` 可省略 `digest`，并支持最高 512 步、最长 600 秒、运行修复候选及 `ignore_loop`。
  - 解锁 `yomori_call`（直调 Yomori 全部 MCP 工具）、`game_input`（通过副会话直接点击/移动/拖拽/按键/等待，并可附带动作后截图）、`game_target_save`/`remove`（窗口自动登记）、`plugin_save`/`promote`/`manage`（活动包全生命周期管理）和 `admin_state`（检查与清理 `STOP`/`input.pending`/`pending.json`）。
  - 桌面端在完全访问模式下点击“运行”或“启用修复版”直接执行，不再弹出二次确认窗口。
  - 所有窗口输入仍只经由 Yomori 独立副会话执行并确保租约与按键释放，不回退主桌面全局键鼠，不读取凭据。

MCP 工具 `access_mode` 可查询或切换同一选项。

### 一次提交每日计划

`daily_once` 合并预检和提交。传入一个或两个不同的通道 ID；`standard` 模式需传 `confirm_scope: true`、`confirm_finish: true`，`full` 模式可省略。被阻塞时不发送任务。提交后调用 `daily_pending`，不要将启动响应当作完成或领奖证据。

### 自动驾驶每日任务

`daily_autopilot` 用于一句话触发本机每日任务的统一编排。`channels` 可省略（默认自动发现 Yomori 已配置的全部通道，最多 16 个）；已就绪通道自动复用，未就绪通道自动连接。随后核查恢复记录、读取已安装脚本和任务配置，优先通过条件队列 `snapshot_selected`/`start_selected` 启动并在限定时间内轮询状态。示例：

```powershell
# full 模式下无需参数即可自动发现通道并运行
'{}' | .\savemyliver.exe call daily_autopilot -

# standard 模式或指定通道示例
'{"channels":["1acafc0f"],"confirm_scope":true,"continue_on_unknown":true,"wait_seconds":60}' | .\savemyliver.exe call daily_autopilot -
```

- 在 `full` 模式下，`confirm_scope`、`confirm_recovery` 和 `fallback_direct_start` 默认开启：允许自动结案 Yomori 允许的未知恢复记录；当主控未开启条件队列或无启用脚本配置时，可通过 `yomori_tasks` 回退直接启动，并在结果中如实标明 `start_method`（`conditional_queue` 或 `direct_tasks`）。
- 在 `standard` 模式下，保留严格确认与条件队列检查，不回退到普通 `yomori_tasks` 启动。
- 返回结果中的 `inventory` 区分已配置脚本任务与缺少入口的 wrapper，`diagnosis` 识别 `started_without_queue_progress` 等异常；`rewards_verified` 始终为 `false`，需结合画面或回执另行核实。
