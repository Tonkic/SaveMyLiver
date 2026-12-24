"""Read-only business contracts and explicit Rust references, separate from saved goals."""
from pathlib import Path
import re
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
try:
    from check_architecture import scan
finally:
    sys.path.pop(0)


# Goal, question, inputs, rule, executor and outcome, stop condition, source and regression test.
CONTRACTS = (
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
    ('run', '输入后还能继续吗？', '原窗口身份、客户区、输入回执和新窗口列表。',
     '窗口执行器先停用旧显存流，再核实唯一的前台目标。',
     '帧源按已核实的目标重开流，检查会话、尺寸和显卡。',
     '目标变化或取帧失败时保留派发证据，交接后重新观察，不重放输入。',
     'window.rs', 'reopen_after_input', 'window.rs', 'failed_post_capture_preserves_dispatch_and_trace'),
    ('frames', '可以用哪种帧源？', '目标的传输设置和宿主的显存要求。',
     '帧源在严格模式下只接受 D3D11，自动选择也受此限制。',
     '取帧器读取带元数据的画面。观察结果不授予输入权。',
     '严格模式下无法打开或读取显存流时返回错误，不改用截图。',
     'frames.rs', 'effective_transport', 'frames.rs', 'strict_host_never_selects_auto_or_png'),
    ('events', '活动能调用这个模块吗？', '根图、模块名称、固定摘要和读取函数。',
     '活动编排检查依赖、递归深度和尺寸，不执行包内代码。',
     '执行器按校验后的图推进，子模块共享父级目标和预算。',
     '摘要不符、循环引用或超限时拒绝加载。',
     'modules.rs', 'from_reader', 'tests.rs', 'module_limits_and_pins'),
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
     '管理器检查空闲状态，更新进程复核后安装并试启动。',
     '任务未结束、输入未决或无法独占时不切换。',
     'update_gate.rs', 'request', 'update_gate.rs', 'request_prevents_exclusive_handoff_until_flushed'),
)


def describe(root, tracked):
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
        match = re.search(r'(?m)^\s*(?:pub(?:\((?:crate|super)\))?\s+)?fn\s+(' + re.escape(symbol) + r')\s*\(', text)
        if match:
            return dict(path=path, symbol=symbol, line=text.count('\n', 0, match.start(1)) + 1)
        return None

    contracts = [dict(goal=goal, title=title, inputs=inputs, rule=rule, result=result, stop=stop,
                      module=source.split('/')[0].removesuffix('.rs'), implementation=entry(source, fn),
                      test=entry(test, case))
                 for goal, title, inputs, rule, result, stop, source, fn, test, case in CONTRACTS]
    return dict(modules=modules, edges=links, contracts=contracts)
