"""Read-only business contracts and explicit Rust references, separate from saved goals."""
from pathlib import Path
import re
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
try:
    from check_architecture import cycles, scan
    from seed import ARCHITECTURE_EDGES, ARCHITECTURE_GROUPS, ARCHITECTURE_LAYERS, ARCHITECTURE_NODES
finally:
    sys.path.pop(0)


# Goal, question, inputs, rule, executor and outcome, stop condition, source and regression test.
CONTRACTS = (
    ('scripts', '一键每日可以提交吗？', '用户确认的同分身任务、绑定摘要和顺序。',
     '取得提交许可，按清单顺序复核任务、连接和空闲状态。',
     '脚本提供方写入未决标记后提交一次。批次回执不证明已领奖。',
     '重复、顺序变化、分身未就绪或队列忙时不提交。',
     'daily.rs', 'launch', 'daily.rs', 'lock_then_revalidate_and_submit_only_the_reviewed_order'),
    ('run', '演练过的活动能直接执行吗？', '活动图、请求、窗口尺寸、权限和已批准摘要。',
     '分别检查演练与执行许可，并限制时长、预算和连续段数。',
     '返回执行限制。帧、输入与释放仍由选定的后端复核。',
     '摘要或尺寸不符、缺执行授权或连续模式不合规时停止。',
     'modules/activity.rs', 'authorize', 'modules/activity.rs', 'preview_never_supplies_execution_approval'),
    ('nav', '转向越过目标后如何修正？', '当前误差、上次误差、增益、反向设置和步长上限。',
     '误差换向时将阻尼减半，最低保留八分之一。',
     '返回限幅后的相对位移，不读取画面，也不派发输入。',
     '进入死区时由闭环停止移动，等待确认。',
     'steering.rs', 'correction', 'steering.rs', 'correction_damps_only_reversals_and_preserves_direction_at_limits'),
    ('scripts', '脚本还在推进吗？', '本通道任务状态、时间、已确认的进展和异常。',
     '巡检规则去掉重复进展，区分继续观察、结束待复核和阻塞。',
     '观察进程保存交接原因。只有脚本派发器能恢复任务，最多两次。',
     '状态未知、脚本异常或 600 秒无新进展时交接。结束不代表奖励到账。',
     'scripts/patrol/policy.rs', 'observe', 'scripts/patrol.rs', 'ambiguous_progress_and_inconsistent_idle_do_not_confirm_activity'),
    ('scripts', '队列空闲就算完成吗？', '队列运行和异常标志、本次观察记录、启动等待期限。',
     '先观察到运行，再确认无异常的空闲，才算队列正常结束。',
     '只看到空闲时，等待操作返回 idle；只有正常结束才执行配置的结束后检查。',
     '状态未知、异常或启动未确认时停止监控，不推断任务成功，不自动重试。',
     'scripts/queue_policy.rs', 'observe_queue', 'scripts.rs', 'incomplete_or_abnormal_queue_never_confirms_idle_or_completion'),
    ('scripts', '另一路在运行时能派发或恢复吗？', '控制权、队列归属、本通道空闲证据、输入状态及释放确认。',
     '巡检只在本通道已确认空闲且运行队列明确属于另一路时允许并行派发。',
     '恢复还必须确认全局队列空闲和输入释放，再复核原任务、重试次数及画面。',
     '归属不明、队列异常或证据不足时不派发。查看器的锁定标志不能证明释放。',
     'scripts/queue_policy.rs', 'can_recover', 'scripts/queue_policy.rs', 'parallel_dispatch_never_proves_release'),
    ('run', '分身里的点击或按键能重发吗？', '原窗口绑定、单次许可、授权状态和按下、抬起回执。',
     '发送前拒绝的动作不抬起。尝试按下后，即使授权撤销，也只尝试向原窗口抬起一次。',
     '输入控制只判断消息是否成对完成。分身宿主单独接入窗口投递器，游戏效果要看新画面。',
     '回执不明时保留未决记录，不重放，不切换目标，不转用全局键鼠。',
     'input_control.rs', 'deliver', 'input_control/tests.rs', 'every_attempted_press_has_one_cleanup_even_after_uncertainty'),
    ('run', '输入后还能继续吗？', 'v2 显存流的关闭回执、原窗口身份、客户区和新窗口列表。',
     '先确认旧流编号匹配且已关闭。原目标绑定了窗口引用时，再核实唯一前台窗口和客户区。',
     '只更新窗口引用。重开后核对通道、会话、尺寸、显卡、格式和控制模式。',
     '关闭未确认、目标变化或重开失败时立即停止。保留已派发证据，重新观察，不重放输入。',
     'window/lifecycle.rs', 'restart_capture', 'window/lifecycle.rs', 'post_input_lifecycle_stops_at_first_failure'),
    ('frames', '可以用哪种帧源？', '目标的传输设置和宿主的显存要求。',
     '帧源在严格模式下只接受 D3D11，自动选择也受此限制。',
     '取帧器读取带元数据的画面。观察结果不授予输入权。',
     '严格模式下无法打开或读取显存流时返回错误，不改用截图。',
     'frames.rs', 'effective_transport', 'frames.rs', 'strict_host_never_selects_auto_or_png'),
    ('events', '活动能调用这个模块吗？', '根图、模块名称、固定摘要和各张图的原始数据。',
     '解析器按包名读图并自行校验摘要、尺寸和调用深度。同名模块只读一次，每次引用都要核对摘要。',
     '目录和归档使用相同的校验规则。执行前先解析全部依赖，不执行包内代码。',
     '依赖缺失、摘要冲突、尺寸不符、递归或超限时拒绝加载。',
     'modules.rs', 'from_reader', 'tests.rs', 'repeated_module_uses_one_snapshot_and_rechecks_pins'),
    ('events', '子模块能绕过父级预算吗？', '当前节点、模块调用栈和各层剩余预算。',
     '不能。游标推进一个动作时，当前模块和所有上层各扣一次。返回上层不会补回预算。',
     '离线回放与窗口执行共用同一个游标实现。模块调用本身不派发输入。',
     '任一层预算耗尽时，不再执行下一项动作。',
     'modules/cursor.rs', 'advance', 'tests.rs', 'module_limits_and_pins'),
    ('run', '哪些像素能从锚点中排除？', '识别区域、相对遮罩、白字模式和可选的窗口点击位置。',
     '只允许在 RGB 区域内排除不超过一半的像素，并至少保留 64 个像素。',
     '图像分析和执行器共用同一套摘要规则。遮罩位置和大小也参与摘要计算。',
     '遮罩越界、覆盖点击位置或与白字模式同时使用时拒绝。',
     'anchors.rs', 'validate_mask', 'anchors.rs', 'mask_respects_window_origin_and_exclusive_edges'),
    ('ocr', '两种引擎怎样比较文字？', '识别到的原文和裁剪区域内的文本框。',
     '两种引擎都保留原文，另生成去空白、转小写的匹配文字。',
     '文字行保留文本框和中心的小数坐标。识别模块在输出时换算成窗口坐标。',
     '匹配文字为空时不作为稳定文字行；单帧文字不能确认按钮。',
     'ocr_text.rs', 'normalize_ocr_text', 'ocr_text.rs', 'line_preserves_text_and_fractional_crop_coordinates'),
    ('ocr', '文字位置足够稳定吗？', '两帧的文字匹配结果和位置。',
     '识别模块分别检查两帧是否唯一命中，并比较位置漂移。',
     '观察工具返回复核后的位置，是否输入仍由执行侧判断。',
     '单帧命中、重复候选或漂移超限时不返回唯一按钮。',
     'recognition.rs', 'unique_button', 'recognition.rs', 'dynamic_button_rejects_one_frame_duplicates_and_drift'),
    ('agent', '更新能接管程序吗？', '默认安装目录、请求占用和更新交接状态。',
     '更新协调模块让请求持锁到回执写完，切换前要求独占。',
     '管理器检查当前占用，更新进程保留历史记录，复核后安装并试启动。',
     '队列忙或不明、派发或巡检仍占用、配置变更未结束或无法独占时不切换。',
     'update_gate.rs', 'request', 'update_gate.rs', 'request_prevents_exclusive_handoff_until_flushed'),
    ('run', '拿到派发锁就能操作吗？', '通道 ID、全局和本路未决输入标记、每日任务未决标记。',
     '先独占本通道，再检查未决标记。拿锁不等于主控允许输入。',
     '活动执行和脚本交接共用派发锁。只读观察不占锁，不清理标记。',
     '同路已有写入方、全局或本路有未决操作时，不开始活动执行。',
     'dispatch.rs', 'dispatch_guard_for', 'dispatch.rs', 'dispatch_lock_is_isolated_per_channel'),
    ('run', '另一路忙时能操作当前窗口吗？', '访问类型、控制权、全局和本路队列状态、运行归属。',
     '允许并行时，运行任务必须明确属于另一路，且本路单独报告空闲。不能靠任务名猜归属。',
     '执行器持锁核对通道和控制权。观察不授权操作，巡检预检不能替代窗口输入检查。',
     '控制权缺失、同路占用、队列异常或状态不明时，不派发输入。',
     'queue/state.rs', 'permits', 'queue/state.rs', 'parallel_input_requires_foreign_owner_and_local_idle'),
    ('session', '观察时可以改用同名分身吗？', '原通道 ID、当前清单、登记目标和进程名。',
     '首次选择可以按名称查找，后续观察只认原 ID。只读定位不传入连接能力。',
     '返回原通道的目标与窗口证据。定位成功不证明可输入。',
     '通道消失、编号重复、登记不匹配或窗口清单来源冲突时拒绝定位。',
     'binding.rs', 'bind', 'binding/tests.rs', 'observation_cannot_connect_or_follow_a_reused_name'),
    ('session', '观察就绪是否意味着可以输入？', '通道状态、访问类型、控制开关和队列归属。',
     '观察只检查显存通道。巡检和输入另按访问类型核实控制权和队列证据。',
     '返回当前快照的判定，不颁发输入许可。',
     '无法确认队列归属时拒绝输入，不根据任务名猜测。',
     'channel/readiness.rs', 'check_channel', 'channel/readiness.rs', 'channel_input_never_guesses_ownership_from_a_task_name'),
    ('session', '窗口引用变了还是原窗口吗？', '指定进程的可见窗口、原引用、标识字段、客户区和前台状态。',
     'v2 激活窗口前要求引用不变。输入后重新绑定时，只有身份一致且有非零稳定标识才接受新引用。',
     '执行器按原进程检查唯一窗口，复核客户区；重开时还要求它在前台。',
     '窗口缺失、重复、身份或客户区变化时停止，不改选其他窗口。',
     'window/lifecycle.rs', 'checked_window_ref', 'window/lifecycle.rs', 'post_input_rebind_requires_unchanged_identity_and_unique_foreground'),
    ('run', '画面能确认下一步吗？', '当前图的候选节点、锚点、允许的后继和两张新帧。',
     '每帧单独判断，不能把不同帧上的锚点拼成一个命中。两帧须唯一命中同一允许节点。',
     '确认后再检查动作预算。只读演练停在首次点击或按键之前。',
     '歧义、非预期节点或确认超时就交接，不重复点击。',
     'modules/scene.rs', 'hit', 'window/recognition_tests.rs', 'separate_frames_cannot_supply_different_anchors'),
    ('run', '动作结束后能交回输入权吗？', '输入协议、租约、动作回执和未决标记。',
     '旧协议在退出时请求关闭租约。动作或释放存疑时保留未决标记。',
     '执行器记录派发，不把异常当作未发送。新协议不补发失败的动作。',
     '交付或释放不确定时停止，核实主控和现场后再处理标记。',
     'window/input.rs', 'with_input_mode', 'tests.rs', 'release_on_uncertain_delivery'),
    ('run', '动作完成后什么时候推进活动？', '已确认的节点、原游标、执行模式和剩余预算。',
     '先核对允许的后继、预算和实验入口。演练在首次输入前返回，执行先记回执，再复核画面。',
     '共享编排只决定推进、终止或交接。具体后端核对身份并管理帧流和释放。',
     '预定位失败不记点击；回执写入或重开失败时不重放。',
     'modules/execution.rs', 'drive', 'modules/execution/tests.rs', 'dispatch_is_recorded_before_restart_and_never_retried'),
    ('monitor', '画面变化就算成功吗？', '允许的后继、确认时间、当前模块和根图终点。',
     '过渡中等候后继双帧确认。子图结束返回父图；根图终点只确认图内流程。',
     '查看运行记录的 trace、reason 和 transition。confirmed 不证明奖励到账。',
     '迟到的确认不算成功。交接后先看时间线和最新画面，不重放动作。',
     'monitor.rs', 'confirm_transition', 'monitor.rs', 'late_confirmation_cannot_finish_a_transition'),
    ('monitor', '中断后能从原处继续吗？', '原运行、程序摘要、窗口身份、时限和已推进的路径。',
     '仅从服务端保存的路径重建模块栈和各层剩余预算。',
     '核对新帧和允许的后继；脚本交还给原批次，不恢复第三方程序内部状态。',
     '运行已替换、回执未决或释放不明时停止，不能重放输入。',
     'window/checkpoint.rs', 'restore', 'window/checkpoint.rs', 'reconstruct_nested_path_without_restarting_or_resetting_budgets'),
    ('events', '脚本草稿会直接运行吗？', '完整图或现有脚本的配置变更、版本和原摘要。',
     '用和活动包相同的规则验证图与子模块，按草稿编号离线推演。',
     '另获安装许可后核对摘要；安装不会向窗口派发输入。',
     '未授权、摘要不符或模拟未到预期停止点时不安装。',
     'service/author.rs', 'configure', 'service/author.rs', 'immutable_draft_replays_without_activating'),
)

# A reading order for one live activity, not the dependency DAG or a runtime trace.
FLOW = (
    ('选择目标', 'dispatch_guard_for', '选择目标和已审阅的活动包，按通道取得派发锁。'),
    ('校验活动', 'from_reader', '核对根图、依赖摘要、目标尺寸、访问模式和批准范围。'),
    ('检查输入权', 'permits', '确认通道就绪、有控制权；每次活动点击或按键前再核对。'),
    ('核对窗口', 'checked_window_ref', 'v2 指定进程时核对唯一可见窗口、原引用和客户区。'),
    ('观察画面', 'effective_transport', '选择帧源，用当前步骤的识别区域读取新帧。'),
    ('双帧确认', 'hit', '两帧命中同一允许节点。若已到终点，跳过动作，直接确认或返回父图。'),
    ('检查预算', 'advance', '执行前检查每层预算和循环限制，推进动作时逐层扣减。'),
    ('派发动作', 'with_input_mode', '按协议派发一次，记录回执。等待节点不发输入，退出时核对释放。'),
    ('重新取帧', 'restart_capture', 'v2 显存流先退流再复核和重开。已派发但取帧失败时交接，不补点。'),
    ('确认或交接', 'confirm_transition', '后继回到双帧判断；根图终点结束。交接时查看运行证据，不推断到账。'),
)


def layered_graph(goals=()):
    """Keep planning prerequisites separate from calls between DDD responsibilities."""
    layers = [dict(id=key, name=name, description=description)
              for key, name, description in ARCHITECTURE_LAYERS]
    visible = {g['id'] for g in goals}
    nodes, placements = [], {}
    for layer, key, name, hint, description, goal in ARCHITECTURE_NODES:
        node = dict(id=key, name=name, hint=hint, description=description, layer=layer)
        if key == 'freerdp':
            node['candidate'] = True
        if goal in visible:
            node['goal'] = goal
            # Preserve the original planning anchors even when a new role uses the same goal.
            if key in ('api', 'graph', 'connection'):
                placements[goal] = key
            else:
                placements.setdefault(goal, key)
        nodes.append(node)
    by_id = {node['id']: node for node in nodes}
    layer_ids = {layer['id'] for layer in layers}
    if len(layer_ids) != len(layers) or len(by_id) != len(nodes):
        raise ValueError('分层架构图存在重复的层或节点')
    if any(n['layer'] not in layer_ids for n in nodes):
        raise ValueError('分层架构图引用了不存在的层')
    business = [n['id'] for n in nodes if n['layer'] == 'business']
    if set(business) != set(ARCHITECTURE_GROUPS):
        raise ValueError('每个业务必须对应一个分区')
    groups = {key: list(ARCHITECTURE_GROUPS[key]) for key in business}
    assigned = business + [key for members in groups.values() for key in members]
    if len(assigned) != len(nodes) or set(assigned) != set(by_id):
        raise ValueError('业务分区必须覆盖所有节点且不能重复')
    edges = [dict(source=source, target=target) for source, target in ARCHITECTURE_EDGES]
    for edge in edges:
        if edge['source'] not in by_id or edge['target'] not in by_id:
            raise ValueError('分层架构图引用了不存在的节点')
        if by_id[edge['source']]['layer'] == by_id[edge['target']]['layer']:
            raise ValueError('DDD 分层架构图禁止同层调度或调用')
        if by_id[edge['source']]['layer'] == 'business' and by_id[edge['target']]['layer'] != 'abstraction':
            raise ValueError('业务层只能依赖抽象层，不能直接绑定具体实现')
    return dict(layers=layers, nodes=nodes, edges=edges, placements=placements, groups=groups)


def describe(root, tracked, goals=()):
    src = root / 'src'
    paths = {name: root / name for name in tracked
             if re.fullmatch(r'src/(?:[a-zA-Z0-9_]+/)*[a-zA-Z0-9_]+\.rs', name)
             and (root / name).is_file() and (root / name).resolve() == root / name}
    edges = scan(src, paths=paths.values())
    modules = sorted({p.relative_to(src).with_suffix('').parts[0] for p in paths.values()})
    links = []
    for (a, b), location in sorted(edges.items()):
        path, line = location.rsplit(':', 1)
        links.append(dict(source=a, target=b, path=path, line=int(line), reciprocal=(b, a) in edges))

    def entry(file, symbol):
        path = 'src/' + file
        if path not in paths:
            return None
        text = paths[path].read_text(encoding='utf-8')
        match = re.search(r'(?m)^\s*(?:pub(?:\((?:crate|super)\))?\s+)?fn\s+('
                          + re.escape(symbol) + r')\s*(?:<[^>\n]+>\s*)?\(', text)
        if match:
            return dict(path=path, symbol=symbol, line=text.count('\n', 0, match.start(1)) + 1)
        return None

    contracts = [dict(id=fn, goal=goal, title=title, inputs=inputs, rule=rule, result=result, stop=stop,
                      module=source.split('/')[0].removesuffix('.rs'), implementation=entry(source, fn),
                      test=entry(test, case))
                 for goal, title, inputs, rule, result, stop, source, fn, test, case in CONTRACTS]
    flow = [dict(label=label, contract=fn, detail=detail) for label, fn, detail in FLOW]
    return dict(modules=modules, edges=links, contracts=contracts, flow=flow,
                cycles=[list(ring) for ring in cycles(edges)], layerGraph=layered_graph(goals))
