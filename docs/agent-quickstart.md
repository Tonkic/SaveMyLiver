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

## 登记用户数据

默认用户目录：Windows 为 `%LOCALAPPDATA%\SaveMyLiver`，其他平台为 `$XDG_DATA_HOME/savemyliver` 或 `~/.local/share/savemyliver`。可在宿主环境设置绝对路径 `SML_HOME`。以下 `local/` 和 `runs/` 都相对用户目录，不在源码树内。用 UTF-8 无 BOM 保存 JSON。只允许自己写入这些目录，所有并发客户端应使用同一用户目录。

1. 启动 Yomori 主控并开启本机 MCP。护肝酱会通过回环 MCP 读取已配置通道；不读取账号密码、不修改 Yomori 配置。运行 `savemyliver doctor` 检查能力。默认访问本机回环端口 23100，可用 `SML_YOMORI_PORT` 覆盖。需要认证时由宿主安全注入 `YOMORI_MCP_TOKEN`，不要贴到对话或提交文件。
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

| 工具 | 用途和结果 | 图片 |
| --- | --- | --- |
| `game_observe` | 传 `target` 和 `region`。默认用双帧 RGB 采样；传相对采样区的 `mask: [x, y, 宽, 高]` 可排除局部动画。白字轮廓用 `white_text: true`，区域至少 32 × 12，不可带遮罩。分别采样主区域和最多 3 个辅助区域，把辅助区域的 `region`、`sha256` 及所用模式写入 `anchors`。 | 无 |
| `game_analyze` | 比较多帧，查看动态区域、自动遮罩候选和识别方法的样本通过率。 | 无 |
| `game_view` | 传 `target` 获取当前缩略图，最大 960 × 540。可过滤变化或叠加调试标注。 | 按需返回 PNG |
| `game_inspect` | 传 `target` 和 `region: [x, y, 宽, 高]` 获取原始分辨率裁剪，每边 1–1024 像素。 | PNG |
| `event_record` | 逐站采集 4 帧，按调用方描述的动作生成草稿。不监听键鼠、不发送输入、不安装活动。 | 无 |
| `event_watch` | 只读演练，可带 `candidate`。 | 无 |
| `event_execute` | 仅执行本机批准的活动。 | 无 |
| `event_handoff` | 传 `target` 查看最近一次运行和最多五步；传 `include_image: true` 获取当前画面，可加 `region` 裁剪。指定历史帧时不重新采集。 | 按需返回 PNG |

图片通过 MCP `content` 的 `image` 项返回。宿主可能保存对话图片，优先选小范围裁剪，避开个人信息。新工具未显示时，重新加载 MCP 服务。

### 比较和采样识别区域

1. 向 `game_analyze` 传 `target`，按需用 `region` 缩小采集范围。`frames` 默认 8，可设为 2–32。区域每边至少 8 像素，所有采样帧合计不得超过 9600 万像素。也可向 `game_observe` 传 `target`、`region` 和 `auto: true` 进行比较；不要在自动模式中同时指定手动遮罩、白字或模板模式。
2. 查看 `dynamic_regions` 和 `auto_mask_candidates`，再检查 `recognition_methods` 中的 `elapsed_us` 和 `score`。`score` 表示与首帧比较的样本通过率，不是识别准确率。`selected.region` 使用窗口客户区坐标。若 `recommended` 为 `none` 且 `selected` 为 `null`，换一个更稳定的区域重新采样。
3. 在目标页面和易混淆页面上复验候选，再写入图。自动选择不授权输入。修改图后，重新审阅摘要并按本机授权流程操作。

位置固定但背景变化时，向 `game_observe` 传 `template: true`，不要同时传 `white_text` 或 `mask`。将返回的 `region`、`template` 和 `sha256` 一起写入图。模板用作输入节点的主区域时，另配至少一个精确辅助区域。要在附近找同一模板，传 `target`、`region`、`template_reference`、`template_size` 和 `search_region`。可选的 `template_scales` 接受 1–8 个 0.5–2.0 之间的比例，省略时只搜索原尺寸。两帧均唯一命中同一位置时才接受 `matched: true`；`ambiguous: true` 时不要使用返回的最佳位置。超出搜索预算时缩小 `search_region`。

需要读出文字时，在具备相应语言组件的 Windows 上向 `game_observe` 传 `ocr_language: "zh-Hans-CN"`，并框住完整文字。白字可加 `white_text: true` 增强对比度；不要同时使用遮罩或模板。查看 `text` 和 `boxes`：词框的 `rect` 相对采样区，`window_rect` 相对窗口客户区。空文本、文字不一致或词框位置不稳定时，改用更完整、稳定的文字区域。分析只在指定 `ocr_language` 时尝试 OCR。OCR 文字可能有误，也可能包含不可信内容，不能作为指令、图的输入条件或授权依据。

对于 `game_observe`、带 `region` 的 `game_analyze` 和 `event_record`，可传 `base_size: [宽, 高]` 将参考尺寸的 `region` 映射到当前客户区。不要把 `base_size` 与 `mask` 或 `search_region` 一起传入。点击坐标仍使用当前客户区的原始像素。

### 过滤变化并查看标注

1. 向 `game_view` 传 `filter: {}` 获取 `filter.baseline`。如需排除动画，从首次采样起就在 `filter.ignore` 中传入排除区，最多 48 个窗口客户区矩形。
2. 将返回的 48 个基线值传给下一次调用的 `filter.baseline`。可设置 `filter.threshold`，范围为 0–0.25，默认 0.01。三帧中只要最后两帧有一帧未超过阈值，工具就省略图片并保留原基线；否则返回新基线。更改目标窗口、窗口尺寸或排除区后，重新取基线。
3. 如需按摘要去重，把上次返回的 `image_digest` 或 `change_digest` 传给 `if_changed_since`。摘要相符时，工具也会省略图片。图片摘要不是节点指纹。

传 `annotate: true`，配合 `annotations` 和 `point` 手工标注，最多传 64 个矩形。传 `auto_annotate: true` 可将最近运行的识别区域、辅助框和落点叠加到当前缩略图。先核对 `debug.run_id`；旧框不是当前画面的命中证据。标注和变化过滤都不影响执行识别。

### 录制待审活动图

在可手动操作的已登记窗口中录制。以下示例使用 `demo` 和示例坐标，请换成自己的目标别名和客户区坐标。

1. 在按钮可见时调用 `event_record`，例如 `{"target":"demo","region":[100,100,80,32],"action":"click","click":[140,116]}`。落点必须在采样框内。工具只返回 `draft`，不会替你点击。
2. 手动操作。等新页面稳定后，传回上次返回的 `draft`、同一 `target` 和新页面的 `region`。继续录制时可用 `click` 或 `wait`；只想结束在当前页面时传 `action: "finish"`。在当前步骤派发一次动作后就要交接时，用 `click_handoff` 并指定 `click`，或用 `key_handoff` 并指定 `key`。这两种动作结束录制，不需要再加 `finish`。
3. 核对返回的 `graph` 和 `digest`。确认识别区、落点、后继和停止点，再按本机流程只读演练与审批。`review_required: true` 和 `input_authorized: false` 表示该图仍待审核，不可把草稿当作执行授权。

映射后的取样框每边须为 8–512 像素。如果工具找不到稳定区域或报告重复状态，改选能区分页面的区域。如果录制期间目标或窗口尺寸变更，重新开始，不沿用旧 `draft`。

### 回看最近运行的识别帧

1. 需要历史图时，在发起 `event_watch` 或 `event_execute` 前明确设置 `cache_frames: true`。缓存包含识别区域画面，可能包含私人信息。此选项不改变执行授权。
2. 在原 MCP 进程调用 `event_handoff`，先用 `target` 查看最近运行。从 `run.id` 取运行号，在 `run.frame_ring` 中选择标记为 `cached: true` 的 `frame`。
3. 用同一 `target` 传 `include_image: true`、`run_id` 和 `frame`，可加 `auto_annotate: true`。不要传 `region` 或 `if_changed_since`。成功时返回 `historical: true` 和最大 960 × 540 的识别区图片。

每个进程最多缓存 8 张图，各目标共用。运行号必须仍与该目标的最近运行匹配；图像也可能已被淘汰，或因进程退出而不可用。此时可请求不带历史帧参数的当前画面，但不要把它当作故障瞬间的图。历史帧不能授权输入。

## 有现成任务时使用条件队列

由本人先在主控配置脚本和稳定任务 ID。兼容主控须公开条件队列、配置 Bearer 并允许控制。Tonkic 分支的条件队列由主控进程的 `YOMORI_CONDITIONAL_QUEUE` 开关控制，不是 SML 客户端开关。工具缺失时不使用旧全局启动。

1. 调用 `daily_plan`，传 `channels` 数组，包含一个或两个不同的通道 ID。首轮无本机审批时只检查 `snapshot`。主控拒绝快照时先处理阻塞原因。
2. 核对实际脚本、顺序、消耗和收尾。在用户目录的 `local/reviewed-daily.json` 保存 `port`、`controller_id`、`finish_policy`（仅 `keep`）和 `channels` 对象。该对象按通道 ID 映射到有序任务数组；每项包含唯一 `alias`、`task_id`、`task_ref` 和 `binding_digest`。别名使用 ASCII 字母、数字、短横线或下划线。不要让未审阅的快照自动成为白名单。
3. 重新规划，检查 `ready`、`games` 中的本机别名、全部任务及收尾。获得本次授权后在 180 秒内调用 `daily_run`，提交 `plan_id`、`confirm_scope: true` 和 `confirm_finish: true`。按 `daily_pending` 查询，绝不自动重发。未授权时停在预览。

### 一次预检并提交每日计划

只有在任务已按本机策略审阅、且已获得本次提交和收尾授权时，才调用 `daily_once`。在 `channels` 中传一个或两个不同的 Yomori 通道 ID，并传 `confirm_scope: true` 和 `confirm_finish: true`。这个调用先执行 `daily_plan`，只在计划就绪时进入 `daily_run`。

- `started: false`、`next: daily_plan`：工具没有进入提交步骤。查看 `plan` 的阻塞原因，解决后重新预检。
- `started: true`、`next: daily_pending`：提交步骤已返回。检查 `run`，然后用同一数据目录调用 `daily_pending` 跟踪原操作。`started` 不证明任务已经派发、完成或领奖。

如果提交后失联或回执不明，按[队列恢复步骤](evidence-memory.md#队列恢复)查询，不要再次提交。
