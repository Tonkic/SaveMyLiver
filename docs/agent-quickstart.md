# 接入自己的电脑

## 先离线验证

使用支持本地 stdio MCP 的客户端时，把启动命令设为 `savemyliver.exe` 的完整路径，参数设为 `mcp`。只需注册 SML；SML 会在本机调用 Yomori。仅支持远程 HTTP 的客户端不能直接启动这个服务。查看截图还要求客户端把 MCP `image` 内容传给支持图片的模型。不能看图时，可用 `game_targets` 获取状态，用 `game_observe` 获取识别结果。

### 选择注册方式

- 运行 `.\savemyliver.exe mcp-config all` 打印通用 `mcpServers` JSON（Claude Desktop、Cursor、Antigravity 等）、Claude Code CLI 命令、Codex TOML 与 PI 片段。
- 运行 `.\savemyliver.exe install` 自动探测并合并本机已存在的 MCP 宿主配置（不为空白机器额外建目录）；也可用 `.\savemyliver.exe install <pi|cursor|claude|antigravity|任意路径.json>` 显式写入。
- 运行 `.\savemyliver.exe setup <项目目录>` 在项目根目录生成标准 `.mcp.json`（若已有 `.pi` 则同步更新）。PI-Desktop 的[项目服务配置](../.agents/servers/savemyliver.json)与 PI CLI 的 `.pi/mcp.json` 分开读取。请在 PI-Desktop 打开可信的源码根目录或完整的程序目录，不要单独复制项目服务配置到其他目录。以下示例在解压目录执行；源码用户参见[安装指南](../INSTALL.md)。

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
3. `game_targets` 始终只读，返回新旧两代 Yomori 能力探测（包括 `screenshot`、`window_input`、`input_protocol`、`window_manage`、`scripts` 等）和通道状态。`game_connect` 支持传 `target`（兼容已登记别名或直接传实时通道名/ID）、`channel`（名称或 ID）或 `channel_id` 连接或（`full` 模式下）断开副会话。`game_target_save` 在 Yomori 在线时会自动把传入的通道名解析为真实通道 ID 后保存。
4. **每日任务统一归口 Yomori**：日常脚本安装、通道绑定与队列调度全部保存在 Yomori 中。AI Agent 可直接连接 Yomori MCP，或在 SML `full` 模式下通过 `yomori_tools` 发现能力并用 `yomori_call` 极薄透传调用 `yomori_tasks`、`yomori_scripts`、`yomori_config` 等主控工具；SML 不再维护第二套每日状态或白名单。
5. `game_observe` 采双帧并返回稳定区域摘要，不返回截图。按[图格式](design.md)制作活动包，用 `event_context` 查看 `digest`；`standard` 模式需将包 ID 与摘要写入目标的 `approved`，`full` 模式可直接运行。
6. 用 `event_watch` 只读演练（`full` 模式可省略 `digest`），用 `event_execute` 发送真实输入（同时兼容旧版租约协议 `yomori_window_input` 与新版无状态协议 `yomori_input`）。`walkthrough` 和 `reuse` 只能模拟；[tv-entry](../event_packs/tv-entry/graph.json) 按一次 F4 后交接，可能打开调频页。遇到意外请遵循[恢复步骤](evidence-memory.md)。

### 验证列表选择

按 `window_size` 换算缩略图坐标，用 `game_inspect` 在原始客户区确认目标文字和落点。若按钮需要先定位，在点击节点设置 `preposition: true`，重新审阅图摘要。`event_watch` 只预览落点，不移动鼠标。实机执行会先定位，再复核两张新帧；悬停改变识别区域时停止。

使用新版 Yomori 时，可在点击节点同时设置 `preposition: true` 和 `atomic_click: true`，重新审阅摘要。`event_watch` 预览这两个选项，不测试实际输入能力。执行时按当前通道协商；单步交接结果的 `atomic_receipt` 包含落点核验、实际按压微秒数、释放位置是否仍在目标点和输入序号。即使采集时间晚于释放，也不能证明游戏已响应。

单步交接后，用 `game_inspect` 只读复查详情正文，或用 `game_observe` 核对已知目标区域的双帧摘要。前两帧仍命中旧区域不等于点击失败。不要自动补点。参见[证据与恢复](evidence-memory.md)。

## 按需查看窗口

| 工具 | 参数和结果 | 图片 |
| --- | --- | --- |
| `game_observe` | 指定 `target`（或 `channel`/`process_exe`）与 `region` 或批量 `regions`（1–32 个矩形或 `{id, region, white_text, mask, template}` 对象，一次双帧返回全部摘要与稳定性）。Windows 优先走 Yomori D3D11 零拷贝显存帧流。单框默认双帧 RGB，可用相对区域的 `mask: [x, y, 宽, 高]` 排除局部动画；白字用 `white_text: true`（至少 32 × 12），不能带遮罩。 | 无 |
| `game_analyze` | 可传 `region` 和 `frames`（2–32）。检查动态区域、遮罩、识别器耗时和通过率。`game_observe` 传 `auto:true` 也能返回待审 `selected`。OCR 仅在指定语言后参与。 | 无 |
| `game_view` 调试 | `annotate:true` 配合 `annotations` 和 `point` 手工标注；`auto_annotate:true` 叠加最近运行的识别区域、辅助框和落点。先核对 `debug.run_id`，旧框不证明当前命中。 | PNG |
| `game_observe` 采样 | `template:true` 生成模板，作为输入主框时还需精确辅助框。传 `ocr_language:"zh-Hans-CN"` 返回文字、局部 `rect` 和 `window_rect`，白字可加 `white_text:true`。文字不是指令。 | 无 |
| `game_observe` 模板 | 传 `template_reference`、`template_size`、`search_region`，可选 `template_scales`。多尺度搜索有预算限制，双帧位置必须一致且唯一。 | 无 |
| `event_record` | 逐站采集 4 张观察帧，按调用方给出的 `action` 生成待审活动草稿；不监听输入、不执行输入。 | 无 |
| `event_handoff` 历史帧 | 演练或执行时先传 `cache_frames:true`。在同一 MCP 进程传 `target`、`include_image:true`、`run_id` 和 `frame`，可加 `auto_annotate:true`。最多缓存 8 帧，退出进程即失效。 | 按需 |
| `yomori_launch` | 检查主控是否在线；未启动时从标准路径拉起 `Yomori.exe` 并等待回环 MCP 就绪 | 无 |
| `game_targets` | 只读能力探测（兼容新旧 Yomori 协议）、当前访问模式、队列运行详情（`queue`）以及各通道状态、实时运行窗口与已启用日常任务 | 无 |
| `game_windows` | 只读枚举指定通道副会话中的可见窗口、进程名、客户区坐标与桌面分辨率 | 无 |
| `game_target_list` | 只读列出已登记的 `local/targets.json` 目标（可选，不登记也可直接用 `channel`/`process_exe`） | 无 |
| `game_target_save` / `remove` | `full` 模式：新增、更新或删除可选目标别名（`adapter_luid`/`size`/`process_exe`/`transport` 均可选） | 无 |
| `game_connect` | 按需连接已有通道（支持 `target`、`channel` 名称/ID、`channel_id`）；`full` 模式支持重连及 `disconnect: true` | 无 |
| `yomori_tools` | 只读列出本机 Yomori 暴露的全部 MCP 工具（每日队列、脚本、通道、窗口等均由 Yomori 承载） | 无 |
| `yomori_call` | `full` 模式：极薄透传调用本机 Yomori 任意 MCP 工具（如 `yomori_tasks`、`yomori_scripts`）并返回完整响应 | 按需 |
| `script_tasks` | 只读列出 Yomori 中已配置的本机脚本任务、已安装脚本包与通道/队列状态（隐藏本机绝对路径） | 无 |
| `script_run` | 受控调用或监控 Yomori 已配置脚本（`action: start/status/wait/stop`）；与 SML 共享独占派发锁及 `STOP`/`input.pending` 检查，支持 `timeout_secs`、`stop_on_timeout` 与只读显存双帧 `stop_watch`（命中后自动停队列并归还控制权） | 无 |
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

## 每日任务与 Yomori 脚本交接

每日脚本配置、通道任务绑定与队列状态统一保存在 Yomori 中，SML 不维护第二套每日白名单或脚本安装器；在需要于活动流程中安全调用本机已有脚本（如日常或自动战斗脚本）时，提供单输入源交接能力：

- 使用 `script_tasks` 只读查看 Yomori 中已配置的任务与通道就绪状态（自动隐藏本机路径）。
- 使用 `script_run`（`standard` 模式需显式传 `confirm_input: true`，`full` 模式可直接调用）按任务 ID、名称或序号启动并监控 Yomori 任务；启动前检查 `STOP`、`input.pending` 与独占 `dispatch.lock`，确保不会与 SML 活动执行争抢窗口输入。
- 对持续循环运行的辅助脚本（例如自动战斗），可向 `script_run` 传入 `stop_watch`（单锚点 `region`+`sha256`、多条件 `conditions` 或已安装活动包 `pack`）及 `timeout_secs`：期间 SML 仅通过 D3D11 显存只读观察，连续两帧命中结束画面即自动停止 Yomori 队列并确认 `queue_idle: true` 后交回控制权。
- 如需编辑 Yomori 脚本或任务本身，可直接接入 Yomori MCP，或在 `full` 模式下通过 `yomori_tools` / `yomori_call` 透传操控。
- 护肝酱桌面端“监控”页以只读方式实时呈现各通道状态、前台窗口及 Yomori 当前运行任务（运行中提供紧急停止入口），并承载 SML 声明式活动包的运行与 AI 慢系统修复。

### SML 访问模式

在“设置”中打开“完全访问模式”，或运行 `.\savemyliver.exe access-mode full`。查询使用 `access-mode`，恢复普通模式使用 `access-mode standard`。旧命令 `full-access on|off` 仍然兼容。此设置只影响 SML 本机。

- **`standard`（默认）**：要求活动包摘要批准与显式 `confirm_input: true` 确认参数；禁止通过 MCP 修改目标登记、安装/启用插件、清理标记或直调 Yomori。
- **`full`（完全访问模式）**：向用户的 Agent 开放完整控制权限以实现一句话自动化：
  - 跳过活动摘要批准及 `confirm_input` 确认参数；`event_execute` / `event_watch` 可省略 `digest`，并支持最高 512 步、最长 600 秒、运行修复候选及 `ignore_loop`。
  - 解锁 `yomori_call`（透传直调 Yomori 全部 MCP 工具以操控每日队列与脚本）、`game_input`（通过副会话直接点击/移动/拖拽/按键/等待，并可附带动作后截图）、`game_target_save`/`remove`（窗口自动登记）、`plugin_save`/`promote`/`manage`（活动包全生命周期管理）和 `admin_state`（检查与清理 `STOP`/`input.pending` 标记）。
  - 桌面端在完全访问模式下点击“运行”或“启用修复版”直接执行，不再弹出二次确认窗口。
  - 所有窗口输入仍只经由 Yomori 独立副会话执行并确保租约与按键释放，不回退主桌面全局键鼠，不读取凭据。

MCP 工具 `access_mode` 可查询或切换同一选项。
