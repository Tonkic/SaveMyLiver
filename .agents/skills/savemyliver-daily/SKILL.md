---
name: savemyliver-daily
description: 护肝酱首次接入、配置游戏、清日常、查询本次结果。四游只调专用脚本；限时活动转 savemyliver-event。
---

## 安装后配置

先查 MCP 工具。没有 `game_setup` 说明需要新版运行时，不把模拟成功当作游戏已就绪。先调用 `game_setup(action="guide")`。遇到 `check_script_inventory` 先排查库存，不把缺字段、格式错误或读取失败当作未安装；无项目 ID 的包装脚本只供人工审阅。按 `next` 区分主控缺失或未启用、控制授权、队列占用、上次待恢复范围、空通道或分游戏步骤。每次本人处理提示后重查，不复用旧授权。用 `game_setup()` 查看候选。`login_verified=false` 表示无法代替用户核对安装和登录；缺失清单不代表没安装。只处理用户指定游戏，未指定则列出已绑定游戏供确认。游戏标识：星铁 hsr、绝区零 zzz、终末地 ef、鸣潮 ww。

Yomori 连接失败不等于未安装。先复用已有主控；确实缺失时从 https://gitee.com/AITNR/Yomori/releases 选择最新正式版 `Yomori-X.Y.Z-setup.exe`，不要固定版本或选择测试归档。用户已通过一句话安装指令授权下载及必要的 GitHub 访问时，无需重复询问。清单引导脚本可用 `-WithYomori -AllowYomoriGitee -AllowYomoriGitHub`，缺可信摘要时查询 GitHub 同版元数据。无法核验大小和 SHA-256 就停止。安装向导、UAC、隐私和控制授权由本人处理。

1. 已有通道按 ID 和名称核对。需要连接时调用 `game_setup(action="connect", channel_id=...)` 后重扫。没有通道、同名、需系统授权或首次登录时请本人操作，不猜测映射。不读凭据。
2. 前三款分别只选 sra、zzz、okef。优先复用已审阅专用任务；无项目 ID 的 wrapper 要人工核对确实是对应脚本及日常配置，不能凭名称猜。缺少入口可用 `game_setup(action="download", game=...)` 取得预览；核对来源、版本和权限后经本人确认原样加 `confirmation` 重发。用 `inspect` 和 `operation_id` 查进度。需要安装向导或账号授权交给用户。无下载接口则到 Yomori 任务编排添加。
3. 缺任务用 `create`，传 `game/channel_id/entry_id`，有预设时传经核对的 `preset_id`。同样先预览后确认。新任务默认禁用，先在上游完成游戏路径、日常项目和消耗上限配置。经授权在 Yomori 界面核对准确任务并启用，再重扫。不要通过名称或序号调用旧版写入，也不要启用其他任务。
4. `game_setup(action="bind", bindings={游戏:通道ID}, task_refs={游戏:完整taskRef})`。允许多游戏同通道，不允许共用任务。鸣潮只传绑定，不使用队列启动器；本机另装 OKWW-DualPC 工坊引擎。分项报告：已绑定、缺脚本、需授权、需人工确认。

## 故障隔离（不补跑）

`daily_report` 返回 `review_flags`，失败、消耗与成功提示可以并存。`queue_state` 运行中或未知时先等待或核实停止；`queue_abnormal` 是独立标记。`observed_resource_risk` 只保留已观察到的风险，不证明数量、账号或领奖。`retry_allowed=false` 禁止自动重试。只有最近 24 小时内同一队列周期的单游戏完整失败线索可用于预览，不适用于急停、跨周期、无终态、来源不明或已处理过的剩余游戏。不可修改脚本消耗、账号或领奖设置。

1. 人工确认故障归属及其他游戏尚未运行，恢复之前的临时范围。用前三游中当前全部已启用游戏调用 `daily_plan(games=完整列表, defer_from=故障计划号)`。展示 `deferred`、`remaining` 和仍未完成的目标；没有 `preview` 就停止。
2. `daily_scope` 仅预览；确认参数不允许写入。队列空闲且脚本释放后，请本人在 Yomori 界面核对并调整，不能用名称或序号替代原子检查。仅提出隔离建议，不启动任务。
3. 对 `remaining` 重新预检和确认，核对全部通道收尾，不包含已经执行的游戏。结束或取消均在确认空闲和释放后由本人核实并手动恢复开关。不可把隔离算作成功。

## 执行和验收

- 用 `queue_order` 将每款游戏、脚本和 `approved_scope.tasks` 中的同序任务 ID 一一列出。范围不全或次序无法核实时不启动，不把请求顺序当成执行顺序。
- `uu_session_fix_busy`：停止本轮，告诉用户等待 UU 会话修正结束后再手动请求同一组的 `daily_plan`。不轮询重试、不关修正、不改设置、不连接、不切到其他队列。原计划不可重用，重新预检通过也要另获执行确认。
- 先查 `daily_plan(games=[...])`。不得并行启动两个阶段。前三游按 `queue_games` 重新规划，只有可执行的单阶段计划才有 `plan_id`。`preflight_ready` 不等于 `execution_supported`。不静默添加游戏。Yomori 全局队列可能有隐藏收尾动作，核对范围、上游任务设置及收尾行为后再启动。
- 兼容主控启用原生 MCP 和允许控制后默认接入。按 `channel_groups` 每次用一个 `scope_channel` 和该组全部游戏重新 `daily_plan`。若 `task_ids_unavailable`，先说明将保存脚本任务稳定 ID，经本人同意才用 `game_setup(action="prepare_queue", confirmation=本次返回的prepare_confirmation)`，然后重新预检。本人批准范围、预算和 Keep 收尾后，才提交一次 `daily_run(plan_id=本组计划号, confirm_scope=true, confirm_finish=true)`。响应丢失只查原 `daily_report`，不重发；未确认终态及释放不得进入下一组。
- 请求子集而有额外已启用项时，用 `daily_scope(games=[...])` 只读预览。`daily_scope(restore=true)` 仅提示是否存在旧恢复日志，不会自动恢复。保留日志并人工核对；未决期间不要开始新计划。
- 旧 Yomori 只有预检，不能用 `daily_tasks(start)` 或 `daily_run` 启动前三游。用户手动启动前核实任务范围、预算和 `finish_channel_ids` 的全部隐藏收尾（可能断开或注销）；手动运行没有受管回执。已有受管计划的历史结论不能从新日志回填；状态不明时不重试。必要时 `daily_tasks(action="stop")` 后重新核对 `isRunning=false` 和脚本退出。通用停止回执不能证明原操作已取消，也不解除保护。用原端点查匹配主控代次、操作号与已知运行号的终态；全局空闲不证明指定运行已停止。
- 队列空闲且已核验控制权释放后，再用 `["ww"]` 单独规划。鸣潮必须在本机主会话、单一客户端、独立副会话 1920×1080 direct_gpu 且游戏已进入队伍大世界。本人授权并监督才能 `daily_run(..., supervised=true)`，需要停止用 `daily_report(plan_id=..., request_ww_stop=true)`，等本次 result.json 并检查释放错误。不得同时运行 Qt 客户端和工坊。
- 输出每款游戏的脚本结果、领奖证据、未确认项与下一步。共享日志未绑定运行 ID，`shared_log_unverified` 仅是线索，需对照本次任务时间、报告和脱敏截图，运行结束、退出码、单项日志都不能证明全部奖励领取。终末地同时检查 `task_failure_markers`、`craft_equipment_failed`、`regional_trade_failed` 和 `sanity_item_use_events`；次数是日志命中数，不是失败任务数或道具数量。对照最后的任务清单和实际消耗，即使领奖和退出也要列出失败子项。鸣潮至少 100 分且目检五箱。没有证据就报未确认，不用活动 MCP、手动输入或临时脚本补做。

收到失败报告时先看 `games[游戏].diagnosis`：有消耗或结果不明先核对现场，不补跑。可用 `game_setup(action="capabilities", game="ef")` 查看设置接口缺口，该动作不联系脚本。结束日志、领奖提示与游戏内实领分别报告。
