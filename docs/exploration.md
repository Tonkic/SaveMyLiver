# 在授权范围内复盘探索

`exploration` 是本机工具，默认关闭。它不监听桌面，不读取聊天记录，也不把诊断日志当作示教。外部 v1 记录仍用 [demonstration](agent-quickstart.md#从操作记录生成活动图)。以下功能需要包含新工具的版本，尚未实机验收。

## 开始一轮

1. 按[接入手册](agent-quickstart.md)检查副会话和实收的 D3D11 原生图片。查活动包、攻略、`exploration` 的 `list` 和本轮 `script_tasks`。已有合适的成果就先复用。
2. 获得记录许可，指定唯一游戏窗口。先确认全部区域在整个操作中均不含账号、登录、聊天、支付或私人信息。不能确认就不要录。目标和场景只填非个人的短代码，不填说明文字。记录不授予实机、留图或发布权限。
3. 用 `help` 查看动作。以下是合成的 `start` 参数，`target` 是已登记的游戏窗口，也可改用 `channel_id` 和 `process_exe`。`regions` 第一项用于比较状态，其余可覆盖按钮，均使用客户区原始像素。

```json
{"action":"start","target":"demo","confirm_record":true,"risk":"no_cost","scope":{"game":"demo","rules":"r1","stage":"s1","difficulty":"normal"},"goal":{"metric":"stage_reached","condition":"checkpoint_c"},"regions":[[40,40,120,48],[240,180,96,40]],"limits":{"rounds":3,"seconds":300,"actions":32,"failures":2,"no_progress_rounds":2,"resource_units":0}}
```

4. 保留返回的 `exploration_id` 和 `round_id`。只给同一常驻 MCP 中本轮的观察、等待、输入或活动调用附上返回的 `activity_id`。`smlx-` 是保留前缀。只有核实无消耗的 `no_cost` 场景允许探索输入；风险不明只观察。预算从创建时累计，不自动重试。遇到资源选择、真人对战、不可逆操作或隐私界面，立即停止。独立脚本只记录同通道交接边界，不记录脚本内部操作。关联启动仅接受已审阅的 `script_run` 单任务，要求 `task_digest`、明确确认、同进程的入口与退出监测，以及不超过剩余预算的 `timeout_secs`。交接后收轮，先核实释放。日常和巡检恢复仍按原流程独立处理。
5. 用 `end_round` 传两个 ID 收轮，或用 `stop` 结束整个探索。运行中的紧急中止仍使用 STOP，不能等待下一条 MCP 请求。用 `begin_round` 传 `exploration_id`、窗口和 `confirm_record:true` 另起一轮。重启不会自动续录；未封口需复核释放，不能续发。`activity_metrics` 仍按轮统计，未知 Token 不填。留图只用独立授权和独立分组的 `game_keyframe`。

## 查找断点

`list` 和 `summary` 默认 8 项，最多 32 项，按 `next_offset` 翻页。`status` 传探索 ID。`summary` 和 `step` 传两个 ID，示例：

```json
{"action":"summary","exploration_id":"E","round_id":"R","filter":"issues","offset":0,"limit":8}
```

`step` 指定从 1 开始的 `step_id`，`radius` 为 0–4。`annotate` 可另存 `purpose`（`advance`、`retry`、`recovery`、`invalid`、`loading`、`mechanic`、`verify_anchor`、`optimize_timing`），可用 `related_step` 指向同轮较早步骤。这是未验证注解，不会覆盖动作或产生分数。

请求、实际派发、释放、画面变化和目标完成分别判断。订阅时只取许可区域特征；直接输入额外取批次前后双帧，不能证明批次中间状态。按键只记录方向键、Esc 和空格，不接受文本和原始透传。普通 RPC 返回、配置保持时间、源帧序号和队列空闲都不能证明实际按放时间或目标完成。`unknown` 表示缺证，`blocked` 需停下核查。丢失、超时或写入失败不补发输入。

## 复用已经确认的片段

1. 收轮后用 `{"action":"draft","exploration_id":"E","round_id":"R1","range":[1,2]}` 选一段连续记录。自动提炼目前只接受独立、短时、确认按放和关闭租约的左键操作。前后各有两张稳定新帧，落点有锚点，前一步后态与下一步前态连续。空等不重放；中间只读观察必须能核对同一状态。单帧、失配、失败和缺证不能跳过。返回 `issues` 时缩短到缺口之前，或重新核实后手工编写新图。
2. 用 `stage` 提交 `exploration_id`、`draft_digest`、`pack`、`reason:"verified_prefix"` 和当前 `expected_revision`。手工建版则用 `round_id` 和 `graphs`（包名到完整图的映射）代替草稿摘要。用 `parent_version` 从任一历史版派生，或用 `base_pack` 和 `base_digest` 复制正式包。可只提交发生变更的模块，保留其余模块，改子图须更新父图引用。修改原因可用 `manual`、`repair`、`extend`、`branch`、`anchor`、`timing` 或 `optimize`。实验版不安装，不出现在正式目录。
3. 用 `versions` 分页查版本。向 `event_context` 和 `event_run` 传 `pack` 与 `experiment:{"exploration_id":"E","version_digest":"V"}`；按原规则传入模拟 `frames`。实验推演省略 `activity_id` 和 `graph`。先审阅图、依赖和警告，推演不代表真实输入已成功。[按阶段核对必传和禁用参数](agent-quickstart.md#授权后复盘本轮探索)。
4. `begin_round` 指定 `parent_version:"V"`。用同一 `experiment` 加上 `round_id`，并传本轮 `activity_id`、窗口、`pack` 和图 `digest` 给 `event_watch`。核实入口后，另获试跑许可才能在已有 `full` 下给 `event_execute` 追加返回的 `watch_id`、`trial_id` 和 `confirm_input:true`。演练凭据签发后 60 秒内提交试跑，每轮只试跑一次，重复编号只查结果。60 秒不是执行时限，运行仍受 `timeout_secs` 和探索剩余预算约束。需要独立释放回执的控制租约，不降级到无状态输入。未知画面停下，释放存疑只核查。
   演练和试跑都不能混用 `candidate`、`cache_frames`、`adaptive_contrast`、`ignore_loop` 或 `allow_busy_queue`，不要用 `false` 代替省略。演练不传 `alternatives`，试跑不传 `max_segments`。
5. 每次 `end_round` 后用 `compare` 传 `exploration_id` 和 `left`、`right` 两个版本摘要。`checkout` 加 `version_digest` 和 `expected_revision` 只移动试验指针。要自动比较，创建时在 `goal.sha256` 预先指定第一块安全区域的结算摘要。仅可靠终点、匹配结算双帧和确认释放的试跑可计分。`stage_reached` 命中即停，`elapsed_ms` 和 `actions` 取较小值，指定 `threshold` 时达到上限以内即停。`best_observed` 为单次最佳，`stable` 要求同版最近三次均有可核实结果，`testing` 不影响二者。未识别的评级不会代填。

### 用已核实的评级比较版本

创建时可把 `goal.metric` 设为 `rating`。用 `goal.sha256` 固定第一块区域的结算标志，第二块区域只包含等级图案。按从高到低的顺序提供 2–16 项 `levels`，每项只有 `label`（1–4 个大写字母或加号）和对应的 `sha256`。例如 S、A、B 依次对应名次 1、2、3；`threshold:2` 表示达到 A 或更高即停。两块区域必须都在结算帧的采集范围内，并由同一对新帧稳定命中。缺帧、未知图案或未确认释放不计分。不要根据文字描述、模型估计或用时推测评级。

## 本机保留与删除

每项探索在用户数据目录的 `explorations/` 下独立保存，默认 `retention_days:14`（1–90）、`capacity_mib:64`（1–128）。`list` 清理到期且未占用的任务。正在写入的过期任务会跳过，空列表不代表全部删除。其他删除错误会使 `list` 返回错误，先核实目标记录。收轮后用 `delete` 传 `exploration_id` 和 `confirm_delete:true` 删除整个任务，不能恢复。不联删独立计量和素材；清理素材也不会删除探索证据。不要上传探索目录。

## 使用受限动作序列

新图显式设置 `schema:2`。在带精确 RGB 主锚点和非空 `next` 的节点使用 `skill:"sequence"`，例如 `sequence:[{"at_ms":0,"late_ms":150,"command":{"kind":"keys","keys":["left","space"],"hold_ms":80}}]`。最多 16 项，按节点内相对毫秒调度，不重叠，合计不超过 10 秒。保持 1–1200 毫秒，迟到容差 1–500 毫秒（默认 150）；超时停止，不补按。`keys` 接受 1–4 个不重复的方向键、空格或 Esc（小写）；每键扣一次预算。

`drag` 的 `from` 和 `to` 必须在主框内，`steps` 为 1–16，`hold_ms` 至少每步 8 毫秒；扣除定位、按下及每次移动的预算。`move_relative` 只接受非零、每轴绝对值最多 2000 的 `dx/dy`；当前只有无状态相对移动，缺少控制帧绑定，因此含此指令的整包仅能离线推演或预览。真实序列要求 D3D11 控制租约、显式摘要及 `confirm_input:true`，每项前重新双帧确认。`before_sequence` 不表示动作已执行。实际时序和游戏效果尚待授权实测。

### 按视觉条件触发和松开

`keys` 可增加同级 `when` 或 `release_when`。例：`{"region":[40,40,120,32],"timeout_ms":300,"max_age_ms":80,"test":{"kind":"stable","changed":true}}`。按下前持续检查节点的静态锚点。超时、过期或歧义都不补按。松开条件的期限不超过 `hold_ms`，失败也会尝试释放。必须由同代次租约端明确提供 `observe_while_held`、`release_on_disconnect` 和有效 `hold_watchdog_ms` 才尝试条件松开；这些是需要协商的接口，尚未核实上游支持。

`test.kind` 可选 `anchor`（`sha256` 和 `absent`）、`stable`（`changed`）、`template`（特征与摘要）、`text`（固定 `label`：准备、开始、结束或对应小写英文 ready、start、finish）或 `crossing`。静态条件需要连续两次命中；穿越条件用 `color` 的唯一连通域、`min_fill_ratio` 和 `max_drift_px`，沿 `axis`（0 横向、1 纵向）按 `increasing` 指定方向跨过局部 `line` 并落入 `band`。每次需从线前重新跟踪；失去目标、反向、重复帧或过龄即停。

`planned_ms` 是图中设置的相对时间。`local_late_us` 默认从计划时刻起算；使用 `when` 时从视觉条件命中后起算，不代表实际按键时刻。当前序列样本的 `dropped_frames` 为 `unknown`。服务读到对应请求的取消通知、标准输入结束或读取失败时，在安全检查点停止，不强制打断同步调用。

取消通知按请求 ID 生效，即使其他消息已排队也可以取消当前试跑。读入队列溢出时，服务停止接收新请求，通知未完成请求取消。已排队且在派发前检测到取消的输入请求不会执行。纯离线的 `daily_update help` 和 `exploration help` 仍支持读取一行后关闭标准输入。若连接断开或缺失回执，重连后先查 `status`、未决标记和现场，不重放原请求。

## 将已验证阶段整理为待审包

目标达到时，`end_round` 尝试按单次最佳版自动整理本机候选。也可用 `{"action":"promote","exploration_id":"E","version_digest":"V","version":"0.1.0"}` 整理已验证的阶段。必须覆盖同版全部入口、模块和后继，并能回读对应试跑证据。缺分支时先改成只包含已确认阶段的图，再推演、演练和试跑。来源不明的锚点、模板或可疑标签不能直接凝结。不能从图终点推断奖励到账。

`candidate` 是本机审核凭据的摘要，不是可导入的 `.smlpack` 文件。测试版留下的旧 ZIP 候选须重新 `promote` 并审阅。不能从探索目录用普通安装、导入或更新命令启用候选。

用 `status` 取得当前候选，按 `event_context` 检查准确的版本、依赖、名称和识别区域。审阅通过且另外取得安装许可后，才可在 `full` 下调用 `plugin_manage`：

```json
{"action":"install_experiment","exploration_id":"E","pack":"demo-stage","candidate":"候选摘要","expected_base":"absent","confirm_install":true}
```

`absent` 表示没有同名内置包或已安装包。更新时改传原图摘要并指定更高的候选版本。安装前重新核实候选和覆盖证据，正式版本仍按[插件说明](plugins.md)回滚。整理不会自动安装、上传或授予输入权限；安装后仍需重新核实目标和执行权限。
