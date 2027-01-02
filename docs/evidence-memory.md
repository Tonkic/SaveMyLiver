# 判断结果与恢复

| 信号 | 能证明什么 | 下一步 |
| --- | --- | --- |
| `mode: simulation` | 给定输入的离线状态转移 | 检查轨迹和 `handoff`，不当作实机证据 |
| `mode: watch`，`reason` 为 `before_click`、`before_key` 或 `before_sequence` | 识别到第一个候选输入，尚未派发 | 核对按钮、按键或序列的节点与预算 `cost`。只读演练不授予输入权 |
| `mode: live`、`reason: after_key_handoff` 或 `after_click_handoff` | 输入已派发并交接；`source_matches` 只表示两张后续帧是否仍命中原区域，`screen_changed` 只表示是否至少有一张不再命中 | `progress_confirmed` 始终为 `false`；重新观察下一页，不把输入回执当作活动进度 |
| `reason: post_input_capture_failed`、`input_dispatched: true` | 输入已派发，但后续画面未确认 | 保留 `trace` 或 `results`，重新观察，不重放输入 |
| `graph_terminal` | 观察或执行中，图的终点连续两帧命中 | 核对 `mode`，另行核对游戏结算 |
| `terminal: true` | 对应操作进入终态，可能是失败、取消或拒绝 | 检查 `status`、`never_dispatched` 和实际画面 |

`rewards_verified` 始终为 `false`。全局空闲、日志、收尾和进程退出都不能单独证明奖励到账。

`script_recover` 的 `started:true` 仅表示补领申请已受理。`reward_screen_match` 只说明该批次的领奖画面标记同时命中两张新帧。请在退出前核实实际已领取的档位，另查是否仍有配置待恢复。资源充足、脚本结束和配置恢复均不能证明奖励到账。

## 活动停止

**序列中断时不要整段重放。** 如果 MCP 返回 `isError:true`，且 `content` 中的错误文字以 `SML_SEQUENCE_PREFLIGHT:` 开头，表示[整包序列预检](../src/window/sequence.rs)在本次 `event_execute` 进入[活动执行循环](../src/modules/execution.rs)前拒绝执行。例如 `SML_SEQUENCE_PREFLIGHT: relative motion lacks a frame-bound lease receipt`。此时本次调用没有派发图动作，不能据此判断同轮其他调用。

没有这个前缀或无法辨认失败阶段时，先核对同次运行和未决标记，确认逐键、鼠标和租约释放，再看新画面。即使没有完整的 `sequence` 样本，也可能已经派发部分动作。`release_ack` 不是游戏命中或业务成功证明。参见[动作序列和视觉触发](exploration.md#使用受限动作序列)。

`event_execute` 在新版输入成功后，若无法确认旧显存流已关闭、复核窗口或重开显存流，会返回 `handoff: true` 和 `reason: post_input_capture_failed`。`game_input` 在派发后无法提供请求的附图时也会这样交接。

对准和导航已派发动作后，即使帧流重开成功，后续取帧仍可能失败。此时按 `post_input_capture_failed` 交接，查看 `dispatched_actions`，不要重试位移或自动反向复位。首次输入前的取帧错误不表示已派发。

如果同时看到 `input_stage: preposition` 和 `click_dispatched: false`，本步只派发了指针移动，尚未点击。`trace` 仅保留此前的动作。不要把 `input_dispatched: true` 当成本步点击成功的证据，也不要直接补点。

`game_align` 和 `game_navigate` 在派发后重开帧流失败时，立即停止，`dispatched_actions` 按顺序列出已发送的位移或按键，包括最后一次。若动作报告已经生成、只有结果附图失败，则保留原报告，用 `motion_reason` 表示原停止原因。没有派发输入时，附图错误不算输入后交接。

1. 核对 `input_dispatched: true`，保留 `event_execute` 的 `trace` 或 `game_input` 的 `results`。输入已派发不等于游戏已响应。
2. 通过当前宿主直连的 SML MCP 用 `game_view` 重新观察同一副会话窗口；始终核对 `d3d11` 和原生图片。无图或窗口身份不明时停止，不换工具取图，也不重发输入。
3. 对旧版本，别把空的 `actions` 当作未派发的证据。用 `event_handoff` 核对可用的输入时间线，再与现场画面对照。

在监控中找到目标窗口。活动或演练仍在运行、记录未过期、允许取消且尚未开始停止时，选择 **停止本次活动**。**正在停止** 只表示已请求停止，不代表输入已释放。等待执行器到达检查点并处理释放回执。请求只针对当前运行，不撤回已经发送的操作，也不会阻止下一次运行。如有释放错误，先在主控核对输入状态，确认已释放后再安排下一次运行。
在 `event_handoff` 的 `run` 中查看 `diagnosis.code`、`timeline` 和 `timings_us`。输入耗时含回执，切换耗时与采集、识别重叠，不能直接相加。`source_still_visible` 与 `changed_unconfirmed` 都不确认进度。`frame_ring` 只记录元数据；显式启用 `cache_frames:true` 后，原 MCP 进程可按运行号和帧号返回最近 8 帧的识别区缩略图（最大 960 × 540），不会从日志路径读取图片。历史帧不能授权输入。

排查慢系统交接（`run.route: slow` 且 `run.state: handoff`）时，先看 `run.proposal`：

- 值为 `null` 且没有 `run.proposal_unavailable` 标记：这次交接没有候选引用。
- 值为 `null` 且 `run.proposal_unavailable: true`：已有候选无法核验。停止使用旧编号，核对候选文件、原包和运行摘要。原包已变化时，以当前版本的新交接为准；确需修复时，重新生成候选并用 `event_watch` 只读复验。
- 如果读取时报 `invalid repair reference`，说明候选引用格式无效。先检查引用记录，不要按“没有候选”处理。

执行器按目标、活动包和摘要保留最近 5 分钟内最多 16 个动作。连续两遍相同序列后再次进入该序列时，在动作前停止。`cross_run_loop` 表示证据跨越运行。只读演练不更新这份历史，确认图终点后清空。不要直接重放。

查看最近一次切换时，核对监控或 `event_handoff` 中的 `transition`。`from` 是源节点，`target.expected` 列出最多 8 个预期后继，`to` 只在双帧确认后出现。`old_frames` 是仍唯一匹配旧节点的帧数，`elapsed_ms` 和 `limit_ms` 分别表示观察耗时和期限。`waiting` 表示仍在等待，`matched` 表示已确认这次切换，`timeout` 和 `stopped` 表示超时或中止。最近 5 个动作也保留各自的切换记录。切换成功不等于活动结算或领奖成功。

在用户目录创建 `STOP` 文件可阻止后续活动点击、按键和 `game_input` 的新动作，并中断直接输入的本地等待。它不能撤回已发出的请求，也不等于队列已经停止。只读观察工具（`game_view`、`game_observe`、`event_handoff`）不占用通道派发锁，也不受未决标记或队列运行状态阻塞。

执行器按通道建立 `runs/rust-daily/input.<channel_id>.pending`，也识别旧版全局 `runs/rust-daily/input.pending`。新记录先写完再发布，不覆盖旧记录。`input_status` 区分 `command`（带请求号的输入）、`lease`（租约）、`stateless`（无请求号的输入）、`post_dispatch`（派发后状态不明）、`script_start`（普通脚本提交）和 `daily_start`（每日启动）。`lease` 可附带会话代号，供排查使用。旧空记录仍显示 `legacy:true`，不推断操作类型。

- **v1 租约输入**：遇到 `STOP` 仍尝试松开按键和鼠标、关闭租约。仅本地等待中断且派发和释放均已确认时，移除本次标记。若按下、移动或原子点击的回执存疑，即使租约已关闭，仍保留标记。
- **v2 通道输入**：`commands` 发送前记录通道、请求号、时间和预期投递数，不写入按键或正文。正常收到完整成功回执后，批次按原计划继续。明确拒绝且已核实未派发和释放时，结束批次并移除本次标记。

只有传输失败且主控支持 `input_request` 时，才按原通道和请求号只读回查一次。回查后仍会报告批次中断，不自动续发：

- `dispatch confirmed after lost reply`：已完整派发并释放，移除本次标记。先看新画面，不要补点。
- `not dispatched` 且 `release verified`：确认未派发且已释放，移除本次标记。重新核对目标，再决定下一步。
- 回查失败、结果不匹配、部分派发或释放不明：保留本次标记，不重放。请求停止不证明已经释放。

按 `game_input` 返回的证据判断中断阶段，不要自动重发：

- **协议预检失败**：整批动作未发送，报错可能没有计数。不能只凭缺少计数推断未派发。
- **执行中断**：错误中的 `completed=N` 只说明前 N 个动作完整结束，不证明当前动作没有派发。比如拖拽中断后，鼠标可能已松开，但物品已移动。
- **派发后附图失败**：查看 `reason: post_input_capture_failed` 和 `results`，重新观察同一窗口，不要补点。

直接输入、对准和导航在取得通道锁后核对控制权、队列和进程窗口。`force` 不能移除通道记录，不要用它试探恢复。`allow_busy_queue` 不授予同通道交接权限。

即使 `source_matches` 为 `[true, true]`，也只能说明松开后的前两帧仍匹配原区域。实机切换活动列表时曾出现这两帧未变、随后选中样式和详情正文都切换的情况。不要补点。只读检查原行、目标行和详情区，确认目标特有的内容在后续新帧中稳定出现。只有高亮变化可能是悬停，不能据此认定选中。

原子点击交接中的 `atomic_receipt.position_verified` 表示按下前落点匹配，`release_at_target` 表示释放后的采样是否仍匹配。`input_sequence` 只关联当前连接的输入与采集，不是活动进度或控制帧凭据。D3D11 实测中，列表切换和没有观察到跳转的详情按钮都曾返回落点正确、释放位置正确的回执。GPU 控制 PNG 的同步路径仅经过模拟验证。

如果点击后取帧失败，即使租约已关闭且没有 `input.pending`，也不能据此判断点击未发生。先重新观察，核对目标页面，不自动重发。错误中的 RPC 数字码和操作名用于定位故障阶段，不代表游戏结果。

## 队列状态与未决标记恢复

`script_run status` 的 `reward_recovery_pending:true` 表示临时配置还未核实恢复。请保留用户目录的 `runs/reward-recovery.pending.json`，其中包含原文件备份，不能公开。`prepared` 表示尚未进入派发，`sending` 表示回执不明，`submitted` 表示已经取得补领批次。先核对原通道、任务、实例和补领批次，不重发、不清标记。`sending`、配置冲突、旧格式和主控证据不全时停止，由本人核实原操作、备份与当前文件，勿从记录中的路径直接写回。其他情况按[只领奖恢复](agent-quickstart.md#只领奖恢复)结清。

每日任务队列的持久化状态、恢复与取消由 Yomori 主控管理。Agent 只通过宿主提供的 SML MCP 工具核对和交接任务，不直接连接 Yomori。

脚本启动回执未确认时，用 `script_run` 的 `action: "status"` 核对原通道；巡检任务还要查 `script_patrol` 的 `status`。一次空闲快照不能排除延迟启动，也不能证明输入已释放。如果还未观察到运行就遇到 `STOP`，仅见 `idle` 时仍返回 `queue_idle: false`。核实脚本状态和输入释放前，不要重复启动或接管输入。

管理器 **一键每日** 按分身检查。某个分身上次操作待核对时，仍可选择其他就绪分身。若所有分身都不能启动，先检查 `STOP`、旧全局输入记录 `input.pending`、旧每日记录 `pending.json` 和 `pending-scope.json`，再查每日配置变更是否已结束。启动前还要确认队列和所选分身空闲。切换分身环境不处理游戏回执，原记录保留。

普通 `script_run start` 在原通道写入 `script_start` 后才发送。明确受理并带批次编号，或旧版返回 `started:true` 且没有批次编号，才移除记录。拒绝、回执丢失、批次字段冲突或清理失败时保留标记。先查原通道队列、实际效果和输入释放，再按本页的人工复核流程处理。`operation_id` 不能作为主控请求号，`batch_id` 和 `batchId` 表示同一批次，不代表任务已完成。

提交前，管理器在原通道创建 `input.<通道标识>.pending`，主控明确返回启动成功后移除。新记录包含 `kind:"daily_start"`、通道、任务编号列表、提交时间 `created_at`（Unix 秒）和本地 `operation_id`。这个编号不是主控的键鼠 `request_id`。`input_status` 只展示这些信息，不重发。旧空记录也可能来自脚本启动，不能据此推断某个按键失败。

以下全局查询和停止只针对旧通道。未指定通道时，`script_run` 和 `script_tasks` 都要传 `provider:"yomori"`。无参数 `script_tasks` 只列本机脚本，不提供旧队列证据。桌面分身请按[本机队列](session-backends.md#按顺序运行本机队列)的原批次核对。

未指定通道调用 `script_run` 的 `stop` 或 `status` 时，`queue.is_running: false` 只表示全局标志为未运行，不等于已确认空闲。即使全局队列报告正常空闲，若已上报的通道仍在运行或其队列证据无法核验，`queue.state` 也会返回 `unknown`；确认通道异常时返回 `abnormal`。这两种情况下，`queue_idle` 都为 `false`。

未指定通道的停止请求不会绑定具体通道。看到 `stop_requested` 后，先用只读的 `script_tasks` 核对任务与通道的对应关系。能确认目标时，再向 `script_run` 传入该 `channel_id` 和 `action: "status"`，核对任务状态和输入释放。归属不明或释放未确认时，不要补发停止请求或接管输入。

在 `standard` 模式下，活动执行出现未决回执、输入释放存疑或存在旧版残留 `pending.json` 标记时均停止并要求人工核对。在 `full`（完全访问）模式下，Agent 可使用 `admin_state` 检查并清理本地 `STOP` / `input.pending` / 历史残留 `daily_pending` 标记；无论哪种模式，`rewards_verified` 均不自动置为 `true`，须由画面或回执核对。详见[访问模式](agent-quickstart.md#sml-访问模式)。

### 按通道恢复输入

1. 在 `admin_state` 传 `{"action":"input_status","channel_id":"example"}`。返回的 `pending` 只指该通道，`global_pending` 指旧全局记录。先处理全局阻塞，不要把 `clear` 当成通道恢复。`input_request` 可另传原 `request_id` 做只读回查。
2. 保持同一个常驻 MCP 和原主控连接。客户端标识不落盘。重启、断开或更换调用方后查不到请求，不证明未派发。`pending`、证据冲突、部分执行或查询故障都不能自动结清。
3. 核对实际画面、输入释放、脚本退出和队列空闲。只有确认没有延迟启动、结果已经处理且原通道无巡检和其他阻塞，才可在 `full` 模式用 `input_resolve`，传原 `channel_id`、本次 `digest`、`confirm_resolved:true` 和 `confirm_released:true`。摘要改变时重新检查，不重发原操作。
4. 没有主控请求号（包括旧空记录），或主控账本明确返回 `unknown` 时，只有人工独立核实处理结果和释放后才可额外传 `confirm_manual:true`。此时返回 `resolution:manual`，不会把未知改写成已派发或已验证释放。无法核实时保留现场。通道记录不会被全局 `clear` 移除。

结清只移除匹配的本地阻塞，不发送输入、不重跑每日、不确认领奖。重新观察窗口和预检任务后再决定下一步。

### 排查 Windows 巡检启动迟迟不返回

如果 `script_patrol` 的 `start` 在 Windows CLI 或 MCP 宿主中迟迟不返回，不要据此判断任务未启动，也不要重复提交。

1. 用 `script_patrol` 的 `status` 查看原通道的巡检记录和未决阻塞，再用 `script_tasks` 核对 Yomori 队列中的任务身份和运行状态。
2. 如果已有巡检记录，不要重复使用 `attach`。只有观察器失联（`observer_stale`）且没有阻塞时，才按[脚本巡检与恢复](agent-quickstart.md#脚本巡检与恢复)使用 `reconnect`。
3. 只有确认原通道的同一任务仍在运行、没有巡检记录且没有未决阻塞时，才使用 `attach`。如果无法核实任务身份或查询失败，请停止操作并复核。

Windows 启动代码会取消宿主标准输入、输出和错误句柄的继承标志，避免后台观察器仅因继承这些句柄而让管道保持打开。这不保证调用在特定时间内返回；即使收到启动回执，也要单独核对任务结果。

## 可共享的内容

[活动包](design.md)可以按阶段上传，不要求全通或领完奖励。分享不授予本机执行权限。本版不上传截图、账号、个人配置、运行历史或自动提炼的记忆。历史版本的证据库不自动迁移。实机遇到新情况时，先独立核验，再修改图并回放；新摘要必须重新授权。

## 区分操作示教和运行日志

[本机自示教](exploration.md)需要独立授权。开启记录时，租约按下和移动须有明确的 `dispatched:true`，按键和鼠标抬起须有对应的 `released:true`，关闭须有 `closed:true`，以上回执须与租约匹配。原子点击按独立的时序与落点规则核验。无状态按放需要派发、释放两项证明，不能代替实验试跑要求的控制租约。没有这些证据时停止，不因记录失败重放。

用 `exploration` 的 `summary` 传 `exploration_id` 和 `round_id`，加 `filter:"issues"` 只查异常。用 `step` 传相同的两个 ID 和 `step_id` 展开前后证据。`pending:true` 表示调用还没有完整落盘，`incomplete` 表示轮次未完整封存，`summary.lost` 是记录丢失数，不是显存丢帧数。`confirmed_transitions` 不证明达成目标。遇到缺口先复核释放和现场，不能补录或补点。

`runs/journal/` 用来解释停止原因，不是操作轨迹。只有用户明确授权且来源按[示教格式](agent-quickstart.md#从操作记录生成活动图)导出时，才使用 `demonstration`。本机用户目录下的 `demonstrations/inbox/` 保存来源交付的文件，`demonstrations/records/` 保存通过校验的记录。两者都不随诊断日志轮转；不再需要时按文件摘要和 `record_id` 分别删除。不要把记录上传或放进活动包。

示教记录只接受裁剪区域摘要，不读关键帧、录像或原始输入流。查看器收到、派发、释放、画面变化和奖励到账是不同的证据。`source_verified:false` 表示程序没有认证来源；需要人工核实导出者、授权范围和实际结果。

## 保留活动关键帧

先确认当前宿主能直接显示 `game_view` 的 D3D11 图片，且 SML 提供 `game_keyframe`。普通观察和性能计量不自动保存截图。用户授权后，在活动入口（`entry`）、关键识别（`recognition`）、操作前后（`before`、`after`）、结算成功（`success`）和领奖（`reward`）按需留图。节点名只是标签，不证明识别或领奖成功。

1. 用现场画面选择裁剪区。`region` 使用游戏客户区像素 `[左,上,宽,高]`，宽和高各为 1–4096 像素，不能保存完整客户区。避开 UID、聊天、登录和支付信息；工具不会自动打码。
2. 调用 `game_keyframe`，传 `confirm_save:true`。用独立的媒体活动 ID，不能使用自示教的 `smlx-` ID。将示例值替换为本轮媒体 ID、实际通道、游戏进程和安全裁剪区。工具会在取帧前后核对目标进程唯一可见的窗口、前台状态、客户区边界和窗口引用，不发送输入，也不接受自定义保存路径。

   ```json
   {"activity_id":"demo-01","channel":"demo-channel","process_exe":"demo.exe","region":[80,60,1280,720],"kind":"success","confirm_save":true}
   ```

3. 核对返回的原生 PNG 和 `saved_keyframe`。后者是相对于用户目录的路径，格式为 `runs/keyframes/<活动 ID 的 SHA-256>/<采集毫秒时间>-<节点类型>-<唯一标识>.png`。可用 `captured_at_ms` 给图片排序；这些图片不是连续录像。

只在本机用户目录留档，不上传，不加入活动包或计量日志，不回读留档图来决定游戏输入。保存失败或工具缺失时记录留档缺口，不重发游戏操作，不接入外部录屏。

## 查看本机执行记录

运行记录由本机程序直接写到用户目录 `runs/journal/`，不调用模型，不要求 Agent 填写总结，也不向正常工具响应追加日志。它与 `runs/usage/` 计量、当前监控快照、巡检阻塞和已授权关键帧相互独立。

- 观察、等待、输入、对准、导航、活动预演与执行、脚本交接和巡检都可记录，即使没有显式活动 ID。可能改变状态的请求用同一调用号关联 `begin` 与 `end`。`begin` 不证明已经派发；只有开始记录时，可能仍在执行、发生中断或缺少写入，先核实现场，不重发。
- 活动执行器结束时另存 `run` 记录，含运行号、包摘要、最近最多 5 个动作、后继、识别计数与阶段耗时。后续活动不会覆盖前一次记录。后台巡检在观察到运行、进展变化或交接时留记录。`source_timeout` 表示等待中匹配了旧状态且未统计到未知帧；出现过未知帧时不再据此推断原按钮持续可见。两类超时都不授权重试。
- 记录使用字段白名单。活动分组、通道、进程、目标和任务引用取哈希；保留包和节点标识，不要在标识中写隐私信息。不复制输入正文、脚本参数、日志尾行、截图、OCR 全文或原始报错。未给分组的通用操作不能自动推断具体活动、战斗胜负或奖励数量。
- 按 UTC 日序号写 JSONL，每日保留当前和上一段，每段最多 2 MiB；新一天首次写入时清理超过 14 个自然日窗口的记录。锁竞争或写入失败可能缺行，不改变工具结果。该限制不清理原有计量和用户授权保存的图片。

只有排查或恢复时才查 `activity_metrics`。传 `{"history":"activity","activity_id":"round-01"}` 按轮次查；将 `history` 换为 `pack` 或 `task` 并把 `activity_id` 换成包 ID 或脚本任务 ID，可跨轮次查看。省略 `history` 保持原计量结果。显式查询才会把摘要返回调用方。

`recent` 最多显示最近 3 组结果。`occurrences` 只统计近期分组中相同条件出现的次数，不是累计战败次数。`review_repeated_stop` 提示更换排查方向；`verify_release_and_state` 先核实输入释放和当前状态；`verify_game_result` 重新判断真实结算。`unpaired_starts` 仅统计当前查询范围内未配对的调用，按包查询的是已归档运行。历史不授予输入权限，也不会自动从旧坐标继续。

## 比较活动开销

调用 `activity_metrics`，传 `{"activity_id":"demo-01"}`。分组 ID 为 1–128 个 ASCII 字母、数字、下划线或连字符。每轮使用不同 ID；未指定时仅 `event_watch` 和 `event_execute` 默认按请求的主包名统计。查询本身不计入。

- `calls` 和 `by_tool` 统计进入应用层执行的调用，包括执行错误。`wall_span_ms` 为首次开始至最后结束的跨度，包含间隔；`tool_us` 累加各次执行时间，重叠时不能作为墙钟时间。
- `reported` 汇总结果中可见的帧数、活动动作数、OCR 查询、交接和错误。`post_input_capture_failed` 计为错误，即使工具返回了结构化交接结果；这不表示输入未派发。缺失的内部帧和动作不推算。游戏完成情况仍以独立进度证据为准。
- `reported.event_actions` 按每次调用返回的 `trace` 长度计数，包含等待节点。`event_execute` 和 `event_watch` 转入慢系统交接且缺少轨迹时，改用本次运行的 `action_count`。最近五步 `actions` 仅用于诊断，重读 `event_handoff` 不重复计数。离线回放的轨迹也可计入分组，动作数不等于真实输入次数。
- 宿主仅在有可靠、未重复归属的单次增量时传 `host_tokens`，不要传累计值。无上报时结果为 `null`；`token_calls` 表示覆盖调用数，`tokens_complete` 仅说明每次调用都有上报，不证明整段聊天的计费量。
- 只有归入活动分组且已进入计量流程的调用，才会尝试在用户目录 `runs/usage` 下写一份独立记录。不保存参数、画面、识别文本或错误正文。`metrics_saved: false` 表示计量写入失败，不要因此重发输入。
