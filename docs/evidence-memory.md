# 判断结果与恢复

| 信号 | 能证明什么 | 下一步 |
| --- | --- | --- |
| `mode: simulation` | 给定输入的离线状态转移 | 检查轨迹和 `handoff`，不当作实机证据 |
| `mode: watch`、`reason: before_click` 或 `before_key` | 在真实窗口识别到第一个候选输入，未派发输入 | 核对按钮坐标或功能键，不据此自动授权 |
| `mode: live`、`reason: after_key_handoff` 或 `after_click_handoff` | 输入已派发并交接；`source_matches` 只表示两张后续帧是否仍命中原区域，`screen_changed` 只表示是否至少有一张不再命中 | `progress_confirmed` 始终为 `false`；重新观察下一页，不把输入回执当作活动进度 |
| `graph_terminal` | 观察或执行中，图的终点连续两帧命中 | 核对 `mode`，另行核对游戏结算 |
| `rpc_returned` | 启动调用是否收到了结构化响应 | 只用 `daily_pending` 追踪原操作 |
| `terminal: true` | 对应操作进入终态，可能是失败、取消或拒绝 | 检查 `status`、`never_dispatched` 和实际画面 |

`rewards_verified` 始终为 `false`。全局空闲、日志、收尾和进程退出都不能单独证明奖励到账。

## 活动停止

在监控中选择目标窗口，活动运行或演练时选择“停止本次”。看到“正在停止”后，等待执行器到达检查点并处理释放回执。请求只针对当前运行，不撤回已经发送的操作，也不会阻止下一次运行。如有释放错误，先核对主控，不要重试。
在 `event_handoff` 的 `run` 中查看 `diagnosis.code`、`timeline` 和 `timings_us`。输入耗时含回执，切换耗时与采集、识别重叠，不能直接相加。`source_still_visible` 与 `changed_unconfirmed` 都不确认进度。`frame_ring` 只记录元数据；显式启用 `cache_frames:true` 后，原 MCP 进程可按运行号和帧号返回最近 8 帧的识别区缩略图（最大 960 × 540），不会从日志路径读取图片。历史帧不能授权输入。

执行器按目标、活动包和摘要保留最近 5 分钟内最多 16 个动作。连续两遍相同序列后再次进入该序列时，在动作前停止。`cross_run_loop` 表示证据跨越运行。只读演练不更新这份历史，确认图终点后清空。不要直接重放。

查看最近一次切换时，核对监控或 `event_handoff` 中的 `transition`。`from` 是源节点，`target.expected` 列出最多 8 个预期后继，`to` 只在双帧确认后出现。`old_frames` 是仍唯一匹配旧节点的帧数，`elapsed_ms` 和 `limit_ms` 分别表示观察耗时和期限。`waiting` 表示仍在等待，`matched` 表示已确认这次切换，`timeout` 和 `stopped` 表示超时或中止。最近 5 个动作也保留各自的切换记录。切换成功不等于活动结算或领奖成功。

在用户目录创建 `STOP` 文件可阻止后续活动点击、按键和 `game_input`，不中断已经发出的输入，也不取消队列。只读观察工具（`game_view`、`game_inspect`、`game_observe`、`game_analyze`、`event_handoff`）不受 `input.pending`、`pending.json` 或队列运行中状态阻塞，便于随时检查现场。执行器在动作前建立 `runs/rust-daily/input.pending`；正常结束或租约确认释放后自动移除。若动作或释放存疑，先查看画面和主控状态；在 `standard` 模式下由本人手动移除标记，在 `full` 模式下 Agent 可用 `admin_state` 检查并清理这些本地标记（或向 `game_input` 传 `force: true`）。不要把未知结果直接当作领奖成功。

即使 `source_matches` 为 `[true, true]`，也只能说明松开后的前两帧仍匹配原区域。实机切换活动列表时曾出现这两帧未变、随后选中样式和详情正文都切换的情况。不要补点。只读检查原行、目标行和详情区，确认目标特有的内容在后续新帧中稳定出现。只有高亮变化可能是悬停，不能据此认定选中。

原子点击交接中的 `atomic_receipt.position_verified` 表示按下前落点匹配，`release_at_target` 表示释放后的采样是否仍匹配。`input_sequence` 只关联当前连接的输入与采集，不是活动进度或控制帧凭据。D3D11 实测中，列表切换和没有观察到跳转的详情按钮都曾返回落点正确、释放位置正确的回执。GPU 控制 PNG 的同步路径仅经过模拟验证。

如果点击后取帧失败，即使租约已关闭且没有 `input.pending`，也不能据此判断点击未发生。先重新观察，核对目标页面，不自动重发。错误中的 RPC 数字码和操作名用于定位故障阶段，不代表游戏结果。

## 队列恢复

`runs/rust-daily/` 中的计划、一次性消费记录、`pending.json`、运行号和最终报告仅属于本机。若启动失联，使用同一数据目录与端口调用 `daily_pending`。它读取原操作号，固定首次看到的运行号，所有成员进入合法终态后才保存最终报告并解除阻塞。身份错配或证据不全时保留未决状态，不删除记录或换号重跑。

`daily_report` 按 `controller_id`、`operation_id` 及已知的 `run_id` 查询。经用户授权，`daily_cancel` 使用相同身份并附 `confirm_cancel: true`；双通道要对每个操作分别处理。取消请求不等于终态。若当前 stdio 请求仍在等待，可用另一个进程查询或取消，不要并行提交计划。

`daily_once` 只是把预检和提交合并成一次调用，不改变恢复边界。返回 `next: daily_pending` 后，仍须用同一数据目录查询所有原操作号；任何未知回执、身份错配或未决成员都保持阻塞，不自动重试。

在 `standard` 模式下，未决回执、输入释放存疑或身份错配均停止并要求人工核对。在 `full`（完全访问）模式下，Agent 可使用 `admin_state` 检查并清理本地 `STOP`/`input.pending`/`pending.json` 标记，也可通过 `yomori_call` 直接查询主控状态与恢复队列；无论哪种模式，`rewards_verified` 均不自动置为 `true`，须由画面或回执核对。详见[访问模式](agent-quickstart.md#sml-访问模式)。

## 可共享的内容

[活动包](design.md)可以按阶段上传，不要求全通或领完奖励。分享不授予本机执行权限。本版不上传截图、账号、个人配置、运行历史或自动提炼的记忆。历史版本的证据库不自动迁移。实机遇到新情况时，先独立核验，再修改图并回放；新摘要必须重新授权。
