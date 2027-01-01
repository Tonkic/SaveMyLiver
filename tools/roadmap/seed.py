"""Target architecture and planning archive. Neither describes a raw Rust call graph."""

ARCHITECTURE_LAYERS = (
    ('business', '业务层', '决定要做什么、何时停止，只向抽象模块请求能力。'),
    ('abstraction', '抽象层', '定义能力、约束和结果，隔离具体提供方。'),
    ('implementation', '具体接口实现层', '接入实际会话、画面、脚本、存储和系统服务。'),
)

# Node IDs are independent of goal IDs. Links into the archive are many-to-one.
EXPLORATION = '7d27d1c81a884556ba1d0c5bbeb6adae'
UPDATE = 'c0332b4f86084bb79af6a2a83dd958c3'
ARCHITECTURE_NODES = (
    ('business', 'sessions', '分身管理', '选择分身，核实连接状态和目标窗口。', 'desktop'),
    ('business', 'daily', '每日任务', '提交已确认的任务，结果不明时停止。', 'scripts'),
    ('business', 'takeover', 'AI 接管', '任务受阻时交给当前 Agent；核对结果和释放后交还原执行方，不自动重试。', 'monitor'),
    ('business', 'authoring', '脚本创作', '编写和调整声明式脚本，预览、推演并按摘要交付。安装不授予输入权。', 'events'),
    ('business', 'activity', '活动执行', '根据画面和预算决定下一步，操作后复核。', 'run'),
    ('business', 'navigation', '视觉导航', '根据目标位置决定转向、移动或停止。', 'nav'),
    ('business', 'waiting', '条件等待', '等待证据稳定或超时，不发起输入。', 'wait'),
    ('business', 'exploration', '活动探索', '从已授权的观察整理草稿，复核可复用步骤。', EXPLORATION),
    ('business', 'catalog', '活动包管理', '选择、校验并安装声明式活动包。', 'packs'),
    ('business', 'research', '攻略查询', '根据游戏和问题查找资料，不把资料当成授权。', 'guides'),
    ('business', 'upgrade', '版本更新', '检查版本，在任务空闲并确认安全后切换。', UPDATE),

    ('abstraction', 'connection', '连接模块', '按指定会话建立连接，返回可用能力。桌面分身和通道提供会话，显存取帧提供连接后的画面通路。', 'session'),
    ('abstraction', 'window', '窗口定位', '确认唯一目标窗口和尺寸，不按同名窗口改投。', 'session'),
    ('abstraction', 'tasks', '脚本运行', '按任务身份启动、跟踪和停止，保持原提供方。', 'scripts'),
    ('abstraction', 'receipt', '运行回执', '区分提交、运行、退出和释放，保留未确认状态。', 'monitor'),
    ('abstraction', 'interrupt', '中断交接', '按原运行身份申请、检查和交还控制权，不把交还当成重新启动。', 'monitor'),
    ('abstraction', 'context', '执行现场', '保存可恢复的位置、目标和剩余预算。提供方没有断点时不推测进度。', 'run'),
    ('abstraction', 'agent_service', 'AI 服务', '把阻塞证据或创作任务交给当前获授权的 Agent，不启动第二个输入方。', 'agent'),
    ('abstraction', 'drafts', '脚本草稿', '按原版摘要创建和复核副本，区分保存、安装和执行。', 'events'),
    ('abstraction', 'settings', '配置变更', '预览配置差异，按原任务和新摘要确认，不接受任意命令。', 'scripts'),
    ('abstraction', 'input', '输入控制', '约束输入权、目标、派发和释放确认。', 'run'),
    ('abstraction', 'frame', '画面获取', '获取指定窗口的新帧，不因收到图片就授予输入权。', 'frames'),
    ('abstraction', 'features', '图像匹配', '返回锚点、区域变化和位置判断。', 'vision'),
    ('abstraction', 'text', '文字识别', '返回统一的文字与位置，调用方无需选择识别引擎。', 'ocr'),
    ('abstraction', 'graph', '活动编排', '校验步骤、分支和动作预算，返回允许的后继。', 'events'),
    ('abstraction', 'reader', '活动包读取', '按包名取得图数据，不让业务依赖存储格式。', 'packs'),
    ('abstraction', 'knowledge', '资料检索', '统一查询本机资料与公开信息，标明来源。', 'guides'),
    ('abstraction', 'handoff', '更新交接', '核实在途请求已结束、能否独占切换版本。', UPDATE),

    ('implementation', 'native', '桌面分身', '接入 Windows 原生分身和授权窗口。', 'session'),
    ('implementation', 'freerdp', 'FreeRDP', '候选远程桌面连接方式，当前未接入。', 'session'),
    ('implementation', 'yomori', 'Yomori 通道', '对接已有通道、任务队列和受控输入。', 'session'),
    ('implementation', 'builtin', '本机脚本引擎', '在已授权分身中运行核准的脚本，跟踪进程。', 'scripts'),
    ('implementation', 'api', 'CLI / MCP 回执', '把请求结果写回调用方，完成回执后释放占用。', 'agent'),
    ('implementation', 'checkpoint', '活动断点', '同一进程内一次性重建游标，核验原窗口和合法后继，不回放输入。', 'run'),
    ('implementation', 'observer', '通道巡检', '观察既有任务的进度、阻塞与结束，保留未决状态。', 'monitor'),
    ('implementation', 'mcp_agent', '当前 MCP 客户端', '由宿主中的 Agent 处理交接和编写图数据，通知不保证唤醒模型。', 'agent'),
    ('implementation', 'draft_store', '本机待审副本', '隔离图草稿和 Windows 任务配置提案，不改写启用中的程序。', 'scripts'),
    ('implementation', 'simulator', 'Rust 离线推演', '用合成识别结果验证脚本分支和停止点，不发送输入。', 'events'),
    ('implementation', 'control', '分身控制租约', '按授权窗口完成一次受控派发并核对释放。', 'run'),
    ('implementation', 'gpu', '显存取帧', '通过 D3D11 获取目标画面。它是画面传输方式，不负责登录。', 'frames'),
    ('implementation', 'pixels', '像素与模板', '对画面区域执行像素摘要、遮罩与模板匹配。', 'vision'),
    ('implementation', 'winrt', 'WinRT OCR', '通过系统文字识别服务提取文字行。', 'ocr'),
    ('implementation', 'onnx', 'ONNX OCR', '使用本机模型识别文字行。', 'ocr'),
    ('implementation', 'cursor', '活动图游标', '推进节点和子图，逐层扣减预算。', 'events'),
    ('implementation', 'directory', '活动包目录', '从目录读取原始图数据。', 'packs'),
    ('implementation', 'bundle', '归档包解析', '从 .smlpack 归档中读取图数据。', 'packs'),
    ('implementation', 'sources', '本机与网页资料', '读取本机笔记或检索公开网页。', 'guides'),
    ('implementation', 'worker', '更新进程与锁', '独占切换程序，验证启动并处理回滚。', UPDATE),
)

# Display ownership only. Shared capabilities keep all their original edges.
ARCHITECTURE_GROUPS = {
    'sessions': ('connection', 'native', 'gpu', 'freerdp'),
    'daily': ('tasks', 'yomori', 'builtin'),
    'takeover': ('receipt', 'interrupt', 'context', 'agent_service', 'api', 'observer', 'checkpoint', 'mcp_agent'),
    'authoring': ('drafts', 'settings', 'draft_store', 'simulator'),
    'activity': ('window', 'input', 'control'),
    'navigation': ('features', 'pixels'),
    'waiting': ('text', 'winrt', 'onnx'),
    'exploration': ('frame',),
    'catalog': ('graph', 'reader', 'cursor', 'directory', 'bundle'),
    'research': ('knowledge', 'sources'),
    'upgrade': ('handoff', 'worker'),
}

# Capability dependencies, not historical prerequisites or observed calls.
ARCHITECTURE_EDGES = (
    ('sessions', 'connection'), ('sessions', 'window'),
    ('daily', 'connection'), ('daily', 'tasks'), ('daily', 'receipt'),
    ('daily', 'interrupt'), ('daily', 'settings'), ('activity', 'interrupt'), ('activity', 'context'),
    ('takeover', 'interrupt'), ('takeover', 'context'), ('takeover', 'receipt'), ('takeover', 'input'),
    ('takeover', 'agent_service'), ('takeover', 'frame'), ('takeover', 'window'),
    ('authoring', 'agent_service'), ('authoring', 'settings'), ('authoring', 'drafts'),
    ('authoring', 'reader'), ('authoring', 'graph'),
    ('activity', 'connection'), ('activity', 'window'), ('activity', 'input'),
    ('activity', 'frame'), ('activity', 'features'), ('activity', 'graph'),
    ('navigation', 'input'), ('navigation', 'frame'), ('navigation', 'features'),
    ('waiting', 'frame'), ('waiting', 'features'), ('waiting', 'text'),
    ('exploration', 'frame'), ('exploration', 'graph'),
    ('exploration', 'drafts'), ('activity', 'drafts'),
    ('catalog', 'graph'), ('catalog', 'reader'), ('research', 'knowledge'), ('upgrade', 'handoff'),
    ('connection', 'native'), ('connection', 'freerdp'), ('connection', 'yomori'), ('connection', 'gpu'),
    ('window', 'native'), ('window', 'yomori'), ('tasks', 'yomori'), ('tasks', 'builtin'),
    ('receipt', 'builtin'), ('receipt', 'yomori'), ('receipt', 'api'),
    ('interrupt', 'observer'), ('interrupt', 'yomori'), ('interrupt', 'checkpoint'),
    ('context', 'checkpoint'), ('context', 'yomori'), ('agent_service', 'mcp_agent'),
    ('drafts', 'draft_store'), ('drafts', 'bundle'), ('settings', 'draft_store'),
    ('settings', 'yomori'), ('settings', 'builtin'), ('graph', 'simulator'),
    ('input', 'control'), ('input', 'yomori'), ('frame', 'gpu'),
    ('features', 'pixels'), ('text', 'winrt'), ('text', 'onnx'),
    ('graph', 'cursor'), ('reader', 'directory'), ('reader', 'bundle'),
    ('knowledge', 'sources'), ('handoff', 'worker'),
)

MODULES = [
    ('agent', 'Agent 接入', 'main.rs service.rs connect.rs update_gate.rs'),
    ('session', '副会话连接', 'yomori.rs channel.rs targets.rs window_identity.rs native_session.rs native_session/environment.rs native_session/transition.rs native_session/transition/registry.rs native_session/transition/restart.rs native_session/transition/windows_host.rs native_session/transition/windows_host/modules.rs native_session/transition/windows_host/services.rs native_session/host.rs native_session/rdp.rs native_session/rdp/events.rs native_session/agent.rs native_session/inventory.rs native_session/pipe.rs'),
    ('packs', '活动包管理', 'packs.rs plugins.rs bundle.rs community.rs'),
    ('scripts', '脚本交接', 'scripts.rs scripts/assist.rs scripts/skills.rs scripts/queue_policy.rs scripts/daily_start.rs scripts/daily_update.rs scripts/daily_update/contract.rs scripts/daily_update/plan.rs scripts/claims.rs scripts/claims/store.rs scripts/claims/observer.rs scripts/claims/tests.rs scripts/diagnosis.rs system_resources.rs'),
    ('frames', '显存取帧', 'frames.rs frames/contract.rs gpu.rs'),
    ('events', '活动编排', 'service/author.rs event.rs event/sequence.rs window/sequence.rs window/trigger.rs modules.rs modules/cursor.rs modules/simulation.rs demonstration.rs demonstration/store.rs demonstration/draft.rs'),
    ('nav', '视觉导航', 'window/navigate.rs window/align.rs'),
    ('ocr', 'OCR 文字识别', 'ocr_text.rs recognition.rs ocr_onnx.rs'),
    ('run', '活动执行', 'window.rs window/direct.rs window/recording.rs dispatch.rs queue/state.rs'),
    ('wait', '条件等待', 'window/wait.rs'),
    ('monitor', '监控与修复', 'service/takeover.rs service/adapters.rs window/checkpoint.rs monitor.rs monitor/telemetry.rs exploration.rs exploration_evidence.rs exploration/policy.rs exploration/store.rs exploration/summary.rs exploration/versions.rs exploration/candidate.rs exploration/rating.rs exploration/compare.rs exploration/trial.rs demonstration/segment.rs exploration/tests.rs journal.rs journal/store.rs scripts/patrol.rs scripts/patrol/policy.rs service/usage.rs repair.rs'),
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
