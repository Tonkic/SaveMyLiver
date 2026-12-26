# 在授权范围内复盘探索

`exploration` 是本机工具，默认关闭。它不监听桌面，不读取聊天记录，也不把诊断日志当作示教。外部 v1 记录仍用 [demonstration](agent-quickstart.md#从操作记录生成活动图)。以下功能需要包含新工具的版本，尚未实机验收。

## 开始一轮

1. 按[接入手册](agent-quickstart.md)检查副会话和实收的 D3D11 原生图片。查活动包、攻略、`exploration` 的 `list` 和本轮 `script_tasks`。已有合适的成果就先复用。
2. 获得记录许可，指定唯一游戏窗口。先确认全部区域在整个操作中均不含账号、登录、聊天、支付或私人信息。不能确认就不要录。目标和场景只填非个人的短代码，不填说明文字。记录不授予实机、留图或发布权限。
3. 用 `help` 查看动作。以下是合成的 `start` 参数，`target` 是已登记的游戏窗口，也可改用 `channel_id` 和 `process_exe`。`regions` 第一项用于比较状态，其余可覆盖按钮，均使用客户区原始像素。

```json
{"action":"start","target":"demo","confirm_record":true,"risk":"no_cost","scope":{"game":"demo","rules":"r1","stage":"s1","difficulty":"normal"},"goal":{"metric":"stage_reached","condition":"checkpoint_c"},"regions":[[40,40,120,48],[240,180,96,40]],"limits":{"rounds":3,"seconds":300,"actions":32,"failures":2,"no_progress_rounds":2,"resource_units":0}}
```

4. 保留返回的 `exploration_id` 和 `round_id`。只给同一常驻 MCP 中本轮的观察、等待、输入或活动调用附上返回的 `activity_id`。`smlx-` 是保留前缀。只有核实无消耗的 `no_cost` 场景允许探索输入；风险不明只观察。预算从创建时累计，不自动重试。遇到资源选择、真人对战、不可逆操作或隐私界面，立即停止。独立脚本只记录同通道交接边界，交接后收轮，不记录脚本内部操作。
5. 用 `end_round` 传两个 ID 收轮，或用 `stop` 结束整个探索。运行中的紧急中止仍使用 STOP，不能等待下一条 MCP 请求。用 `begin_round` 传 `exploration_id`、窗口和 `confirm_record:true` 另起一轮。重启不会自动续录；未封口需复核释放，不能续发。`activity_metrics` 仍按轮统计，未知 Token 不填。留图只用独立授权和独立分组的 `game_keyframe`。

## 查找断点

`list` 和 `summary` 默认 8 项，最多 32 项，按 `next_offset` 翻页。`status` 传探索 ID。`summary` 和 `step` 传两个 ID，示例：

```json
{"action":"summary","exploration_id":"E","round_id":"R","filter":"issues","offset":0,"limit":8}
```

`step` 指定从 1 开始的 `step_id`，`radius` 为 0–4。`annotate` 可另存 `purpose`（`advance`、`retry`、`recovery`、`invalid`、`loading`、`mechanic`、`verify_anchor`、`optimize_timing`），可用 `related_step` 指向同轮较早步骤。这是未验证注解，不会覆盖动作或产生分数。

请求、实际派发、释放、画面变化和目标完成分别判断。订阅时只取许可区域特征；直接输入额外取批次前后双帧，不能证明批次中间状态。按键只记录方向键、Esc 和空格，不接受文本和原始透传。普通 RPC 返回、配置保持时间、源帧序号和队列空闲都不能证明实际按放时间或目标完成。`unknown` 表示缺证，`blocked` 需停下核查。丢失、超时或写入失败不补发输入。

## 本机保留与删除

每项探索在用户数据目录的 `explorations/` 下独立保存，默认 `retention_days:14`（1–90）、`capacity_mib:64`（1–128）。`list` 清理到期且未占用的任务。收轮后用 `delete` 传 `exploration_id` 和 `confirm_delete:true` 删除整个任务，不能恢复。不联删独立计量和素材；清理素材也不会删除探索证据。不要上传探索目录。
