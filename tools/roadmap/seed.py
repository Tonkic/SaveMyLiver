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
    ('business', 'sessions', '分身管理', '选择运行环境', '查看可用的分身，选择要连接的桌面或游戏窗口。', 'desktop'),
    ('business', 'daily', '每日任务', '检查连接后运行', '连接模块检查目标是否就绪，脚本模块核对任务并提交一次。当前「一键每日」使用已配置的多开通道。', 'scripts'),
    ('business', 'takeover', 'AI 接管', '恢复中断的流程', '自动化脚本或活动中断时，AI 通过 MCP 接入处理卡住的步骤，再把后续任务交还给原执行方。', 'monitor'),
    ('business', 'authoring', '脚本创作', '写脚本、改配置', '让 AI 编写由 Rust 执行的步骤，先预览和模拟，再决定是否安装。', 'events'),
    ('business', 'activity', '活动执行', '按步骤操作游戏', '识别当前画面，执行允许的下一步，操作后重新确认。', 'run'),
    ('business', 'navigation', '视觉导航', '找路和移动', '根据画面中的目标和方向决定转向、移动或停止。', 'nav'),
    ('business', 'recognition', '画面识别', '识别图像和文字', '从游戏画面中找到图标、按钮和文字。也可以持续识别，直到目标出现。', 'vision'),
    ('business', 'exploration', '活动探索', '从操作中整理步骤', '从已授权的观察记录中提取可重复使用的步骤，生成待审草稿。', EXPLORATION),
    ('business', 'catalog', '活动包管理', '安装和管理活动包', '选择、检查、安装或回滚活动包。安装不等于允许运行。', 'packs'),
    ('business', 'research', '攻略查询', '查攻略和笔记', '按游戏和问题查找资料，攻略只供参考。', 'guides'),
    ('business', 'upgrade', '版本更新', '更新护肝酱', '检查新版本，等任务空闲后再切换。', UPDATE),

    ('abstraction', 'inventory', '分身列表', '查看可用的分身', '列出不同来源的分身和可用能力。能看到分身不等于能在里面运行脚本。', 'session'),
    ('abstraction', 'connection', '连接模块', '连接或检查分身', '按指定的分身方式连接或检查状态。一键每日只检查已有连接，不替你登录或切换分身。', 'session'),
    ('abstraction', 'window', '窗口定位', '确认操作哪个窗口', '核对唯一的目标窗口和尺寸，不改用其他同名窗口。', 'session'),
    ('abstraction', 'tasks', '脚本模块', '启动、跟踪、停止', '核对脚本、配置和运行权限，提交任务并跟踪结果。任务已提交、脚本已退出和奖励到账是三件事。', 'scripts'),
    ('abstraction', 'interrupt', '中断修复', '恢复自动化流程', '找到自动化中断的位置，排除阻塞，让原流程继续执行剩余步骤。例如关闭挡路的弹窗，再交还原脚本批次。', 'monitor'),
    ('abstraction', 'agent_service', 'MCP 接入', '让 AI 使用护肝酱', 'MCP 是 AI 客户端调用护肝酱工具的协议。当前 AI 可以查看现场、处理异常或编写脚本，不另开后台模型。', 'agent'),
    ('abstraction', 'drafts', '脚本草稿', '保存待审的步骤', '在副本上修改，保留原版本，复核后再安装。', 'events'),
    ('abstraction', 'settings', '脚本配置', '调整脚本参数', '先预览要改的选项，再确认目标版本。本机脚本只生成待审副本。', 'scripts'),
    ('abstraction', 'input', '输入控制', '核对授权和操作回执', '只允许一个执行方操作指定窗口。按下后只向原窗口尝试抬起，结果不明就停止。', 'run'),
    ('abstraction', 'frame', '画面获取', '读取窗口新画面', '获取指定窗口的新画面。能看画面不等于有权操作。', 'frames'),
    ('abstraction', 'features', '图像匹配', '定位图标和目标', '根据颜色、图标或局部图像确定目标位置，也能对比连续画面，识别加载结束或目标出现。', 'vision'),
    ('abstraction', 'text', '文字识别', '读出文字和位置', '从画面中读出文字及其位置，例如找到「领取」按钮。OCR 是文字识别的英文缩写。', 'ocr'),
    ('abstraction', 'graph', '活动编排', '安排步骤和分支', '检查步骤、分支和剩余操作次数，判断接下来能做什么。', 'events'),
    ('abstraction', 'reader', '活动包读取', '读取活动步骤', '按包名读取步骤和依赖，不要求调用方了解文件格式。', 'packs'),
    ('abstraction', 'knowledge', '资料检索', '按关键词查找', '查找本机资料与公开信息，并标明来源。', 'guides'),
    ('abstraction', 'handoff', '更新检查', '确认能否切换版本', '确认没有未完成的任务或请求，再允许切换版本。', UPDATE),

    ('implementation', 'native', '桌面分身', '单个独立桌面', '首页的「桌面分身」。打开一张独立桌面，经授权后可运行本机脚本。', 'session'),
    ('implementation', 'multi', '会话查看', '查看本机其他会话', '首页的「多开」用于查看本机其他会话，不在这里运行脚本或操作窗口。', 'session'),
    ('implementation', 'freerdp', 'FreeRDP', '候选连接方式', '候选的远程桌面连接方式，目前尚未接入。', 'session'),
    ('implementation', 'yomori', '多开', '支持多会话任务', '通过已配置的通道管理多个会话和任务队列，支持「一键每日」。设置入口是「使用原有通道」。', 'session'),
    ('implementation', 'builtin', '本机脚本引擎', '在桌面分身里运行', '运行本人核准的本机脚本，跟踪进程。不是「一键每日」的执行方式。', 'scripts'),
    ('implementation', 'api', 'MCP 工具', '收请求、回传结果', '向已连接的 AI 客户端提供工具，校验参数并返回结果。收到请求不等于操作成功。', 'agent'),
    ('implementation', 'checkpoint', '活动续跑', '从有效断点继续', '只在断点有效且窗口未变时继续下一步，不重放已经发出的操作。', 'run'),
    ('implementation', 'observer', '脚本恢复', '交还原脚本批次', 'AI 处理卡住的步骤后，让支持交接的队列继续执行原批次。无需重跑整套任务，也不代表第三方脚本能恢复内部断点。', 'monitor'),
    ('implementation', 'draft_store', '本机草稿库', '保留原版和副本', '分开保存脚本草稿和配置副本，不改写运行中的程序。', 'scripts'),
    ('implementation', 'simulator', '离线推演', '模拟脚本运行', 'Rust 用模拟的识别结果检查脚本分支和停止点，不操作游戏。', 'events'),
    ('implementation', 'control', '窗口控制权', '一次只让一方操作', '为指定窗口取得临时控制权，完成操作后确认释放。', 'run'),
    ('implementation', 'window_messages', '分身窗口消息', '只向原窗口发送', '单独授权后，向分身中已核对的窗口发送一次左键或单键。窗口回执不代表游戏已响应。', 'run'),
    ('implementation', 'gpu', '显存取帧', '从显存读取画面', '通过 D3D11 读取游戏画面。它是画面传输方式，不负责登录。', 'frames'),
    ('implementation', 'pixels', '像素与模板匹配', '对比局部图像', '比较指定区域的颜色、像素或模板，定位目标。', 'vision'),
    ('implementation', 'winrt', 'WinRT', 'Windows 文字识别', '使用 Windows 自带的文字识别服务。', 'ocr'),
    ('implementation', 'onnx', 'ONNX', '本机模型识别文字', '使用已安装的本机模型识别文字。', 'ocr'),
    ('implementation', 'screen_check', '连续画面检测', '等到目标出现', '例如过场结束后等「开始」按钮出现。game_wait 在本机检查新画面，命中或超时才返回，不需要 AI 反复截图。', 'wait'),
    ('implementation', 'cursor', '活动步骤跟踪', '记录进度和次数', '跟踪主流程和子流程的进度，共享剩余操作次数。', 'events'),
    ('implementation', 'directory', '活动包目录', '读取本地文件', '从目录读取活动步骤。', 'packs'),
    ('implementation', 'bundle', '活动包文件', '读取压缩包', '从 .smlpack 文件中读取活动步骤。', 'packs'),
    ('implementation', 'sources', '本机笔记与网页', '读取攻略来源', '读取本机笔记或检索公开网页。', 'guides'),
    ('implementation', 'worker', '更新程序', '安装和回滚版本', '切换程序版本，验证启动结果，失败时回滚。', UPDATE),
)

# Display ownership only. Shared capabilities keep all their original edges.
ARCHITECTURE_GROUPS = {
    'sessions': ('inventory', 'connection', 'multi', 'native', 'freerdp'),
    'daily': ('tasks', 'yomori', 'builtin'),
    'takeover': ('interrupt', 'agent_service', 'observer', 'checkpoint', 'api'),
    'authoring': ('drafts', 'settings', 'draft_store', 'simulator'),
    'activity': ('window', 'graph', 'cursor'),
    'navigation': ('input', 'control', 'window_messages'),
    'recognition': ('features', 'text', 'pixels', 'screen_check', 'winrt', 'onnx'),
    'exploration': ('frame', 'gpu'),
    'catalog': ('reader', 'directory', 'bundle'),
    'research': ('knowledge', 'sources'),
    'upgrade': ('handoff', 'worker'),
}

# Capability dependencies, not historical prerequisites or observed calls.
ARCHITECTURE_EDGES = (
    ('sessions', 'inventory'), ('sessions', 'connection'), ('sessions', 'window'),
    ('daily', 'connection'), ('daily', 'tasks'),
    ('takeover', 'interrupt'), ('takeover', 'agent_service'),
    ('activity', 'interrupt'),
    ('authoring', 'agent_service'), ('authoring', 'settings'), ('authoring', 'drafts'),
    ('authoring', 'reader'), ('authoring', 'graph'),
    ('activity', 'connection'), ('activity', 'window'), ('activity', 'input'),
    ('activity', 'frame'), ('activity', 'features'), ('activity', 'graph'),
    ('navigation', 'input'), ('navigation', 'frame'), ('navigation', 'features'),
    ('recognition', 'frame'), ('recognition', 'features'), ('recognition', 'text'),
    ('exploration', 'frame'), ('exploration', 'graph'),
    ('exploration', 'drafts'), ('activity', 'drafts'),
    ('catalog', 'graph'), ('catalog', 'reader'), ('research', 'knowledge'), ('upgrade', 'handoff'),
    ('inventory', 'multi'), ('inventory', 'native'), ('inventory', 'yomori'),
    ('connection', 'native'), ('connection', 'freerdp'), ('connection', 'yomori'), ('connection', 'gpu'),
    ('window', 'native'), ('window', 'yomori'), ('tasks', 'yomori'), ('tasks', 'builtin'),
    ('interrupt', 'observer'), ('interrupt', 'yomori'), ('interrupt', 'checkpoint'),
    ('agent_service', 'api'),
    ('drafts', 'draft_store'), ('drafts', 'bundle'), ('settings', 'draft_store'),
    ('settings', 'yomori'), ('settings', 'builtin'), ('graph', 'simulator'),
    ('input', 'control'), ('input', 'window_messages'), ('input', 'yomori'), ('frame', 'gpu'),
    ('features', 'pixels'), ('features', 'screen_check'), ('text', 'winrt'), ('text', 'onnx'),
    ('graph', 'cursor'), ('reader', 'directory'), ('reader', 'bundle'),
    ('knowledge', 'sources'), ('handoff', 'worker'),
)

MODULES = [
    ('agent', 'Agent 接入', 'main.rs service.rs service/ports.rs service/routing.rs service/routing/scripts.rs service/adapters.rs service/adapters/queries.rs service/adapters/routes.rs service/recovery.rs connect.rs update_gate.rs'),
    ('session', '副会话连接', 'service/sessions.rs yomori.rs channel.rs channel/selection.rs channel/readiness.rs binding.rs binding/controller.rs binding/probe.rs binding/tests.rs targets.rs window_identity.rs native_session.rs native_session/environment.rs native_session/transition.rs native_session/transition/registry.rs native_session/transition/restart.rs native_session/transition/windows_host.rs native_session/transition/windows_host/modules.rs native_session/transition/windows_host/services.rs native_session/host.rs native_session/automation.rs native_session/automation/endpoint.rs native_session/automation/launch.rs native_session/rdp.rs native_session/rdp/events.rs native_session/agent.rs native_session/inventory.rs native_session/pipe.rs'),
    ('packs', '活动包管理', 'service/catalog.rs service/package_cli.rs packs.rs plugins.rs bundle.rs community.rs'),
    ('scripts', '脚本交接', 'daily.rs native_host/batch.rs native_host/worker.rs scripts/providers.rs scripts/providers/client.rs scripts/providers/watch.rs script_engine/calendar.rs script_engine/engine.rs script_engine/catalog.rs script_engine/catalog/program.rs script_engine/catalog/program/proposal.rs script_engine/windows.rs scripts.rs scripts/submission.rs scripts/assist.rs scripts/skills.rs scripts/queue_policy.rs scripts/daily_start.rs scripts/daily_update.rs scripts/daily_update/contract.rs scripts/daily_update/plan.rs scripts/claims.rs scripts/claims/store.rs scripts/claims/observer.rs scripts/claims/tests.rs scripts/diagnosis.rs system_resources.rs'),
    ('frames', '显存取帧', 'frames.rs frames/contract.rs gpu.rs'),
    ('events', '活动编排', 'service/author.rs event.rs event/sequence.rs window/sequence.rs window/trigger.rs modules.rs modules/activity.rs modules/execution.rs modules/execution/tests.rs modules/scene.rs modules/cursor.rs modules/simulation.rs demonstration.rs demonstration/store.rs demonstration/draft.rs'),
    ('nav', '视觉导航', 'steering.rs window/tracking.rs window/motion.rs window/navigate.rs window/align.rs window/native/direction.rs'),
    ('ocr', 'OCR 文字识别', 'ocr_text.rs recognition.rs ocr_onnx.rs'),
    ('run', '活动执行', 'window.rs window/runtime.rs window/runtime/programs.rs window/runtime/observation.rs window/runtime/dispatch.rs window/handoff.rs window/lifecycle.rs window/input.rs window/commands.rs window/direct.rs window/recording.rs dispatch.rs queue/state.rs input_control.rs window_delivery.rs native_host/step.rs window/native/control.rs window/native/entry.rs window/native/preview.rs window/native/guided.rs window/native/runtime.rs'),
    ('wait', '条件等待', 'window/wait.rs'),
    ('monitor', '监控与修复', 'service/takeover.rs service/handoff.rs window/checkpoint.rs monitor.rs monitor/telemetry.rs exploration.rs exploration_evidence.rs exploration/policy.rs exploration/store.rs exploration/summary.rs exploration/versions.rs exploration/candidate.rs exploration/rating.rs exploration/compare.rs exploration/trial.rs demonstration/segment.rs exploration/tests.rs journal.rs journal/live.rs journal/store.rs scripts/patrol.rs scripts/patrol/policy.rs service/usage.rs repair.rs'),
    ('vision', '图像分析', 'window/observe.rs window/screens.rs window/geometry.rs vision.rs analysis.rs analysis/benchmark.rs anchors.rs'),
    ('guides', '攻略与本机资料', 'service/research.rs guides.rs web.rs'),
    ('admin', '访问与队列校验', 'admin.rs admin/input.rs queue.rs queue/state.rs dispatch.rs local_paths.rs local_paths/access.rs local_state.rs'),
    ('desktop', '桌面管理器', 'service/upgrade.rs desktop.rs desktop/activity.rs desktop/assistance.rs desktop/assistance/pi.rs desktop/channel_card.rs desktop/controls.rs desktop/download.rs desktop/onboarding.rs desktop/onboarding/art.rs desktop/onboarding/welcome.rs desktop/onboarding/quick.rs desktop/onboarding/directory.rs desktop/onboarding/titles.rs desktop/onboarding/scan.rs desktop/child_access.rs desktop/native_automation.rs desktop/native_automation/view.rs desktop/native_automation/program.rs desktop/onboarding/daily.rs desktop/onboarding/progress.rs desktop/overview.rs desktop/pet.rs desktop/resources.rs desktop/session_choice.rs desktop/surface.rs desktop/tray.rs desktop/update.rs desktop/update/switch.rs desktop/update/switch/apply.rs'),
    ('tests', '回归测试', 'tests.rs analysis_tests.rs journal/tests.rs demonstration/tests.rs window/recognition_tests.rs scripts/daily_update/tests.rs'),
    ('roadmap', '开发路线图', 'tools/roadmap/server.py tools/roadmap/record.py tools/roadmap/export_static.py tools/roadmap/export_guide.py tools/roadmap/test_guide.py tools/roadmap/seed.py tools/roadmap/app.js tools/roadmap/map.js tools/roadmap/architecture.py tools/roadmap/architecture.js tools/roadmap/architecture.css tools/check_architecture.py'),
]

GOALS = [
    ('agent', '', '通过 CLI 和 MCP 暴露同一套工具及参数校验。'),
    ('session', '', '桌面分身提供一张独立桌面；多开支持多会话任务。首页还可以查看本机其他会话。'),
    ('packs', '', '读取、安装与校验纯数据活动包，支持社区分发。'),
    ('scripts', 'agent session', '检查脚本配置和运行条件，按原目标启动、跟踪和停止脚本。'),
    ('frames', 'session', '读取共享显存帧，在只读路径支持截图回退。'),
    ('events', 'packs', '解析活动图和模块依赖，共享预算并阻止递归调用。'),
    ('vision', 'frames', '压缩缩放、多区域拼图、变化过滤与多帧动态分析，降低看图成本。'),
    ('nav', 'frames', '根据视觉目标和小地图朝向调整视角，执行闭环导航。'),
    ('ocr', 'frames', '在本地识别游戏画面中的文字，支持 WinRT 与 ONNX 引擎，按帧复核识别结果。'),
    ('run', 'events frames', '在独立窗口执行已审阅的活动步骤，异常时停止输入。'),
    ('wait', 'ocr', '等加载结束、画面稳定或指定文字出现，超时就停，不点击。'),
    ('monitor', 'run', '自动化中断时，由 AI 排除阻塞，让原脚本批次或活动流程继续执行剩余步骤。'),
    ('desktop', 'agent session', 'Windows 桌面管理器、系统托盘与 2D 桌宠，支持监控通道与切换深浅主题。'),
    ('guides', 'agent', '免 Key 联网检索游戏攻略与本机资料管理，严格阻断私网 SSRF。'),
    ('roadmap', '', '按功能分类与 DAG 查看开发项、支持 GitHub Pages 在线只读预览与本机提示词归档。'),
]


# Only replace built-in labels. Never rewrite custom titles or historical prompt text.
DEFAULT_LABELS = {
    'agent': ('MCP 接入', 'Agent 接入', 'API 接入'),
    'session': ('连接模块', '副会话连接'),
    'scripts': ('脚本模块', '脚本交接'),
    'ocr': ('文字识别', 'OCR 文字识别'),
    'wait': ('等待画面变化', '条件等待'),
    'monitor': ('AI 接管', '监控与修复'),
    'vision': ('画面识别', '图像分析'),
}


def initial():
    modules = [{'id': key, 'name': DEFAULT_LABELS.get(key, (name,))[0],
                'files': [f if '/' in f and f.startswith(('src/', 'tools/', 'tests/', '.github/')) else 'src/' + f
                          for f in paths.split()]}
               for key, name, paths in MODULES]
    names = {m['id']: m['name'] for m in modules}
    goals = []
    for key, deps, note in GOALS:
        goals.append(dict(id=key, title=names[key],
                          status='已实现', deps=deps.split(), modules=[key], note=note, evidence='',
                          reviews=[navigation_review()] if key == 'nav' else []))
    return dict(version=1, modules=modules, goals=goals, prompts=[])


def navigation_review():
    return dict(title='实机复核', note='按实际场景复核导航收敛、卡墙检测和停止条件。',
                evidence='', status='待复核')


def migrate_features(data):
    """Upgrade built-in names and fold the old navigation check into its parent."""
    changed = False
    for collection, field in [('modules', 'name'), ('goals', 'title')]:
        for item in data[collection]:
            labels = DEFAULT_LABELS.get(item['id'])
            if labels and item[field] in labels[1:]:
                item[field] = labels[0]
                changed = True
    by_id = {g['id']: g for g in data['goals']}
    nav, check = by_id.get('nav'), by_id.get('nav-check')
    if not nav or not check:
        return changed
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
    return True
