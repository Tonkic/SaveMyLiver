"""Curated SML capability map. Edges express planning, not Rust calls or chronology."""

ARCHITECTURE_LAYERS = (
    ('business', '业务层', '表达用户目标、业务规则和停止条件。'),
    ('abstraction', '抽象层', '提供业务所需的能力边界，不绑定具体运行时。'),
    ('implementation', '具体接口实现层', '连接 Yomori、Windows、文件和外部协议。'),
)

ARCHITECTURE_NODES = (
    ('activity', '活动编排', '组织活动步骤、预算和交接边界。', 'business'),
    ('daily', '每日任务', '表达脚本任务的启动、进展和结束判断。', 'business'),
    ('monitoring', '运行监控', '根据运行证据决定继续、复核或停止。', 'business'),
    ('access', '访问决策', '判断目标、权限、队列和输入是否允许继续。', 'business'),
    ('graph', '活动图与游标', '校验声明式图，维护分支、调用栈和预算。', 'abstraction'),
    ('policy', '任务策略', '把观察到的状态转换为可审计的业务决定。', 'abstraction'),
    ('frame', '帧与识别能力', '提供新鲜帧、识别结果和稳定性判断。', 'abstraction'),
    ('window', '窗口与输入边界', '约束窗口身份、输入租约和释放确认。', 'abstraction'),
    ('yomori', 'Yomori 接口', '承载副会话、脚本队列和受控输入。', 'implementation'),
    ('windows', 'Windows 窗口与显存', '提供窗口、显存帧和系统资源的具体接入。', 'implementation'),
    ('storage', '本机存储', '保存活动包、配置和运行证据。', 'implementation'),
    ('transport', 'CLI / MCP 适配', '把外部请求转换为应用可处理的调用。', 'implementation'),
)

# These are architectural dependencies, not a raw Rust import graph. Each edge
# must cross a DDD layer; same-layer scheduling/calls are intentionally absent.
ARCHITECTURE_EDGES = (
    ('activity', 'graph'), ('activity', 'frame'),
    ('daily', 'policy'), ('daily', 'window'),
    ('monitoring', 'policy'),
    ('access', 'window'), ('access', 'frame'),
    ('graph', 'storage'),
    ('policy', 'yomori'), ('policy', 'storage'),
    ('frame', 'windows'), ('window', 'yomori'), ('window', 'windows'),
    ('window', 'transport'), ('graph', 'transport'),
)

MODULES = [
    ('agent', 'Agent 接入', 'main.rs service.rs connect.rs update_gate.rs'),
    ('session', '副会话连接', 'yomori.rs channel.rs targets.rs window_identity.rs native_session.rs native_session/environment.rs native_session/transition.rs native_session/transition/registry.rs native_session/transition/restart.rs native_session/transition/windows_host.rs native_session/transition/windows_host/modules.rs native_session/transition/windows_host/services.rs native_session/host.rs native_session/rdp.rs native_session/rdp/events.rs native_session/agent.rs native_session/inventory.rs native_session/pipe.rs'),
    ('packs', '活动包管理', 'packs.rs plugins.rs bundle.rs community.rs'),
    ('scripts', '脚本交接', 'scripts.rs scripts/assist.rs scripts/skills.rs scripts/queue_policy.rs scripts/daily_start.rs scripts/daily_update.rs scripts/daily_update/contract.rs scripts/daily_update/plan.rs scripts/claims.rs scripts/claims/store.rs scripts/claims/observer.rs scripts/claims/tests.rs scripts/diagnosis.rs system_resources.rs'),
    ('frames', '显存取帧', 'frames.rs frames/contract.rs gpu.rs'),
    ('events', '活动编排', 'event.rs event/sequence.rs window/sequence.rs window/trigger.rs modules.rs modules/cursor.rs modules/simulation.rs demonstration.rs demonstration/store.rs demonstration/draft.rs'),
    ('nav', '视觉导航', 'window/navigate.rs window/align.rs'),
    ('ocr', 'OCR 文字识别', 'ocr_text.rs recognition.rs ocr_onnx.rs'),
    ('run', '活动执行', 'window.rs window/direct.rs window/recording.rs dispatch.rs queue/state.rs'),
    ('wait', '条件等待', 'window/wait.rs'),
    ('monitor', '监控与修复', 'monitor.rs monitor/telemetry.rs exploration.rs exploration_evidence.rs exploration/policy.rs exploration/store.rs exploration/summary.rs exploration/versions.rs exploration/candidate.rs exploration/rating.rs exploration/compare.rs exploration/trial.rs demonstration/segment.rs exploration/tests.rs journal.rs journal/store.rs scripts/patrol.rs scripts/patrol/policy.rs service/usage.rs repair.rs'),
    ('vision', '图像分析', 'vision.rs analysis.rs analysis/benchmark.rs anchors.rs'),
    ('guides', '攻略与本机资料', 'guides.rs web.rs'),
    ('admin', '访问与队列校验', 'admin.rs queue.rs queue/state.rs dispatch.rs local_paths.rs'),
    ('desktop', '桌面管理器', 'desktop.rs desktop/activity.rs desktop/assistance.rs desktop/assistance/pi.rs desktop/channel_card.rs desktop/controls.rs desktop/download.rs desktop/onboarding.rs desktop/onboarding/art.rs desktop/onboarding/welcome.rs desktop/onboarding/quick.rs desktop/onboarding/directory.rs desktop/onboarding/titles.rs desktop/onboarding/scan.rs desktop/child_access.rs desktop/native_automation.rs desktop/native_automation/view.rs desktop/onboarding/daily.rs desktop/onboarding/progress.rs desktop/overview.rs desktop/pet.rs desktop/resources.rs desktop/session_choice.rs desktop/surface.rs desktop/tray.rs desktop/update.rs desktop/update/switch.rs desktop/update/switch/apply.rs'),
    ('tests', '回归测试', 'tests.rs analysis_tests.rs journal/tests.rs demonstration/tests.rs window/recognition_tests.rs scripts/daily_update/tests.rs'),
    ('roadmap', '开发路线图', 'tools/roadmap/server.py tools/roadmap/record.py tools/roadmap/export_static.py tools/roadmap/export_guide.py tools/roadmap/test_guide.py tools/roadmap/seed.py tools/roadmap/app.js tools/roadmap/map.js tools/roadmap/architecture.py tools/roadmap/architecture.js tools/roadmap/architecture.css tools/check_architecture.py'),
]

GOALS = [
    ('agent', '', '通过 CLI 和 MCP 暴露同一套工具及参数校验。'),
    ('session', '', '连接 Yomori 通道并识别可用窗口；独立打开 Windows 原生分身供手动使用。'),
    ('packs', '', '读取、安装与校验纯数据活动包，支持社区分发。'),
    ('scripts', 'agent session', '把控制权交给本机脚本，检查启动条件和结束状态。'),
    ('frames', 'session', '读取共享显存帧，在只读路径支持截图回退。'),
    ('events', 'packs', '解析活动图和模块依赖，共享预算并阻止递归调用。'),
    ('vision', 'frames', '压缩缩放、多区域拼图、变化过滤与多帧动态分析，降低看图成本。'),
    ('nav', 'frames', '根据视觉目标和小地图朝向调整视角，执行闭环导航。'),
    ('ocr', 'frames', '在本地识别游戏画面中的文字，支持 WinRT 与 ONNX 引擎，按帧复核识别结果。'),
    ('run', 'events frames', '在独立窗口执行已审阅的活动步骤，异常时停止输入。'),
    ('wait', 'ocr', '等待文字、画面稳定或其他视觉条件，响应中止信号。'),
    ('monitor', 'run', '保留运行时间线，将异常交给人工或 Agent 复核。'),
    ('desktop', 'agent session', 'Windows 桌面管理器、系统托盘与 2D 桌宠，支持监控通道与切换深浅主题。'),
    ('guides', 'agent', '免 Key 联网检索游戏攻略与本机资料管理，严格阻断私网 SSRF。'),
    ('roadmap', '', '按功能分类与 DAG 查看开发项、支持 GitHub Pages 在线只读预览与本机提示词归档。'),
]


def initial():
    modules = [{'id': key, 'name': name,
                'files': [f if '/' in f and f.startswith(('src/', 'tools/', 'tests/', '.github/')) else 'src/' + f
                          for f in paths.split()]}
               for key, name, paths in MODULES]
    names = {m['id']: m['name'] for m in modules}
    goals = []
    for key, deps, note in GOALS:
        goals.append(dict(id=key, title='API 接入' if key == 'agent' else names[key],
                          status='已实现', deps=deps.split(), modules=[key], note=note, evidence='',
                          reviews=[navigation_review()] if key == 'nav' else []))
    return dict(version=1, modules=modules, goals=goals, prompts=[])


def navigation_review():
    return dict(title='实机复核', note='按实际场景复核导航收敛、卡墙检测和停止条件。',
                evidence='', status='待复核')


def migrate_features(data):
    """Fold only the old built-in check into navigation without losing its history."""
    by_id = {g['id']: g for g in data['goals']}
    nav, check = by_id.get('nav'), by_id.get('nav-check')
    if not nav or not check:
        return False
    review = dict(check)
    if review['title'] == '导航实机复核':
        review['title'] = '实机复核'
    review['status'] = '已复核' if check['status'] == '已验收' and check['evidence'].strip() else '待复核'
    review['previousStatus'] = check['status']
    nav.setdefault('reviews', []).append(review)
    data['goals'].remove(check)
    for item in data['goals']:
        item['deps'] = list(dict.fromkeys('nav' if d == 'nav-check' else d for d in item['deps']
                                         if not (item is nav and d == 'nav-check')))
    for p in data['prompts']:
        if p['goal'] == 'nav-check':
            p['goal'] = 'nav'
    if by_id.get('agent', {}).get('title') == 'Agent 接入':
        by_id['agent']['title'] = 'API 接入'
    return True
