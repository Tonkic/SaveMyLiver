"""Single-battle and daily device safety without any live desktop I/O."""

import base64
import io
import time
from types import SimpleNamespace

import pytest
from PIL import Image

from savemyliver.backends.okww.combat import CombatDevice, single_battle
from savemyliver.backends.rustdesk.client import RustDeskMcpAdapter, RustDeskMcpError
from savemyliver.backends.rustdesk.combat import CombatControl


def _make_control(edges):
    gen = [0]

    def wait_for_new_frame(after_generation, timeout=5.0):
        gen[0] = max(gen[0] + 1, (after_generation or 0) + 1)
        control.frame_generation = gen[0]
        return True

    control = SimpleNamespace(
        expected_size=(1920, 1080),
        remote_size=(1920, 1080),
        connected=True,
        supports_desktop_input=True,
        frame_generation=0,
        wait_for_new_frame=wait_for_new_frame,
        capture_image=lambda: (Image.new('RGB', (1920, 1080)), 0.0),
        send_mouse=lambda flags, x, y: edges.append(('move', flags, x, y)) or 0.1,
        button_down=lambda k: edges.append(('down', k)) or 0.1,
        button_up=lambda k: edges.append(('up', k)) or 0.1,
        send_key_down=lambda k: edges.append(('key_down', k)) or 0.1,
        send_key_up=lambda k: edges.append(('key_up', k)) or 0.1,
    )
    return control


def test_stop_during_charged_click_releases_without_new_action():
    edges = []
    control = _make_control(edges)

    def permit():
        if edges:
            raise RuntimeError('STOP')

    device = CombatDevice(control, permit)
    assert device.reader is control
    device.armed = True
    device.last_observation = time.monotonic()
    with pytest.raises(RuntimeError, match='STOP'):
        device.click(move=False, down_time=.4)
    assert edges == [('down', 'left'), ('up', 'left')]
    assert not device.buttons


def test_key_aliases_and_distinct_sprint_plus_target_buttons():
    edges = []
    control = _make_control(edges)
    device = CombatDevice(control, lambda: None)
    device.armed = True
    device.read_image()

    device.send_key('lshift', down_time=0)
    device.send_key('backspace', down_time=0)
    device.mouse_down(key='right')
    with pytest.raises(ValueError, match='overlapping combat button'):
        device.mouse_down(key='right')
    device.click(move=False, down_time=0, key='middle')
    device.mouse_up(key='right')

    assert edges == [
        ('key_down', 'shift'), ('key_up', 'shift'),
        ('key_down', 'backspace'), ('key_up', 'backspace'),
        ('down', 'right'),
        ('down', 'middle'), ('up', 'middle'),
        ('up', 'right'),
    ]
    assert not device.keys and not device.buttons


def test_long_walk_renews_hold_before_watchdog_expiry_only_while_permitted():
    edges = []
    control = _make_control(edges)
    allow = [True]

    def permit():
        if not allow[0]:
            raise RuntimeError('STOP')

    device = CombatDevice(control, permit)
    device.armed = True
    device.read_image()
    device.send_key_down('w')
    device._key_held_since['w'] -= 4.0
    device.read_image()
    assert edges == [('key_down', 'w'), ('key_up', 'w'), ('key_down', 'w')]
    assert 'w' in device.keys

    # If STOP fires before renewal, no new key_down is dispatched.
    edges.clear()
    device._key_held_since['w'] -= 4.0
    allow[0] = False
    with pytest.raises(RuntimeError, match='STOP'):
        device.read_image()
    assert edges == []
    device.send_key_up('w')
    assert edges == [('key_up', 'w')]
    assert not device.keys


@pytest.mark.parametrize('party,enemy,reward', [(False, False, False), (True, False, False), (True, True, True)])
def test_unverified_scene_never_starts_task(party, enemy, reward):
    task = SimpleNamespace(next_frame=lambda: None, in_team=lambda: (party, 0, 3), has_target=lambda: enemy,
                           check_health_bar=lambda: enemy, find_treasure_icon=lambda: reward,
                           find_f_with_claim_text=lambda: False)
    device = SimpleNamespace(armed=False, attempts=0)
    with pytest.raises(RuntimeError, match='active party'):
        single_battle(task, device, lambda _: None, execute=True)
    assert not device.armed and device.attempts == 0


def test_return_from_combat_alone_is_not_victory():
    device = SimpleNamespace(armed=False, attempts=0, permit=lambda: None)
    calls = []

    def combat_once(**kwargs):
        assert device.armed
        calls.append(kwargs)
        device.attempts += 1
        return True

    task = SimpleNamespace(next_frame=lambda: None, in_team=lambda: (True, 0, 3), has_target=lambda: True,
                           find_treasure_icon=lambda: False, find_f_with_claim_text=lambda: False,
                           combat_once=combat_once)
    result = single_battle(task, device, lambda _: None, execute=True)
    assert calls == [{'wait_combat_time': 8, 'raise_if_not_found': True, 'target': False}]
    assert not device.armed and result['outcome'] == 'unconfirmed'


def test_combat_control_waits_for_advancing_frame_and_rejects_regression():
    buf = io.BytesIO()
    Image.new('RGB', (4, 4), (10, 20, 30)).save(buf, format='PNG')
    png_b64 = base64.b64encode(buf.getvalue()).decode('ascii')
    base_ms = time.time_ns() // 1_000_000
    stamps = iter([base_ms, base_ms, base_ms, base_ms + 40, base_ms + 39])

    class StreamingAdapter(RustDeskMcpAdapter):
        async def _request(self, method, params=None):
            if method == 'tools/list':
                return {'tools': [{
                    'name': 'desktop_input',
                    'inputSchema': {'properties': {
                        'action': {'enum': ['button_down', 'button_up', 'key_down', 'key_up', 'wheel', 'release_all']},
                        'button': {'enum': ['left', 'middle', 'right']},
                    }},
                }]}
            name = (params or {}).get('name')
            if name == 'open_desktop_session':
                return {'structuredContent': {
                    'success': True, 'connected': True, 'needsPassword': False,
                    'peerId': '100000001', 'session': 's1', 'actualSession': 'a1',
                    'display': 0, 'displays': [{'index': 0, 'width': 4, 'height': 4}],
                }}
            if name == 'get_desktop_frame':
                return {
                    'structuredContent': {
                        'success': True, 'session': 's1', 'actualSession': 'a1',
                        'display': 0, 'capturedAtMs': next(stamps),
                    },
                    'content': [{'type': 'image', 'data': png_b64}],
                }
            return {'structuredContent': {'success': True, 'locked': False}}

    with CombatControl(StreamingAdapter(), size=(4, 4)) as control:
        control.connect('100000001')
        assert control.wait_for_new_frame(None, timeout=1.0)
        assert control.frame_generation == 1
        # Two cached duplicate timestamps arrive before the next 30 FPS frame.
        assert control.wait_for_new_frame(1, timeout=1.0)
        assert control.frame_generation == 2
        with pytest.raises(RustDeskMcpError, match='regressed'):
            control.wait_for_new_frame(2, timeout=1.0)


def test_run_daily_applies_in_memory_overrides_and_restores_original_config(monkeypatch):
    import sys
    import types as pytypes
    from pathlib import Path

    monkeypatch.syspath_prepend(str(Path(__file__).resolve().parents[1] / 'tools'))
    import okww_rustdesk_combat as runner

    fake_daily_mod = pytypes.ModuleType('src.task.DailyTask')
    fake_daily_mod.ADDITIONAL_TASKS = 'Additional Tasks to Run After Daily Task'
    fake_observe_mod = pytypes.ModuleType('okww.daily')
    fake_observe_mod.observe_daily = lambda task: {
        'daily_points': 100,
        'reward_ready': True,
        'observed_used_stamina': 0,
    }
    monkeypatch.setitem(sys.modules, 'src', pytypes.ModuleType('src'))
    monkeypatch.setitem(sys.modules, 'src.task', pytypes.ModuleType('src.task'))
    monkeypatch.setitem(sys.modules, 'src.task.DailyTask', fake_daily_mod)
    monkeypatch.setitem(sys.modules, 'okww', pytypes.ModuleType('okww'))
    monkeypatch.setitem(sys.modules, 'okww.daily', fake_observe_mod)

    original_config = {
        'Which to Farm': 'Tacet Suppression',
        'Which Tacet Suppression to Farm': 1,
        'Farm Nightmare Nest for Daily Echo': True,
        fake_daily_mod.ADDITIONAL_TASKS: ['Check Weekly Garden'],
    }
    observed_during_run = {}

    def run_task():
        observed_during_run.update(task.config)

    task = SimpleNamespace(
        config=original_config,
        next_frame=lambda: None,
        in_team_and_world=lambda: True,
        run=run_task,
    )
    device = SimpleNamespace(armed=False, permit=lambda: None)
    checkpoints = []
    report = {}

    runner.run_daily(
        task,
        device,
        checkpoints.append,
        report,
        execute=True,
        skip_additional_tasks=True,
        daily_farm='simulation',
        no_daily_nightmare=True,
    )

    assert observed_during_run['Which to Farm'] == 'Simulation Challenge'
    assert observed_during_run['Farm Nightmare Nest for Daily Echo'] is False
    assert observed_during_run[fake_daily_mod.ADDITIONAL_TASKS] == []
    assert task.config is original_config
    assert original_config['Which to Farm'] == 'Tacet Suppression'
    assert not device.armed
    assert checkpoints == ['before', 'daily-verification']
    assert report['outcome'] == 'reward_review_required'
    assert report['daily_points'] == 100


def test_combat_device_get_frame_converts_cached_rgb_to_independent_bgr():
    pytest.importorskip('numpy')
    edges = []
    control = _make_control(edges)
    rgb = Image.new('RGB', (1920, 1080), (12, 34, 56))
    control.adapter = SimpleNamespace(
        last_frame=SimpleNamespace(width=1920, height=1080, _rgb=rgb),
    )
    device = CombatDevice(control, lambda: None)
    bgr = device.get_frame()
    assert bgr.shape == (1080, 1920, 3)
    assert tuple(int(v) for v in bgr[0, 0]) == (56, 34, 12)
    bgr[0, 0] = (0, 0, 0)
    assert rgb.getpixel((0, 0)) == (12, 34, 56)


def test_preload_feature_set_runs_single_full_pass(monkeypatch):
    from pathlib import Path

    monkeypatch.syspath_prepend(str(Path(__file__).resolve().parents[1] / 'tools'))
    import okww_rustdesk_combat as runner

    calls = []
    feature_set = SimpleNamespace(
        check_size=lambda frame: calls.append(('check_size', frame)) or True,
        process_data=lambda target: calls.append(('process_data', target)) or True,
    )
    task = SimpleNamespace(frame='1920x1080', executor=SimpleNamespace(feature_set=feature_set))
    assert runner.preload_feature_set(task) is True
    assert calls == [('check_size', '1920x1080'), ('process_data', None)]


def test_run_garden_verifies_weekly_points_and_disarms_device(monkeypatch):
    import sys
    import types as pytypes
    from pathlib import Path

    monkeypatch.syspath_prepend(str(Path(__file__).resolve().parents[1] / 'tools'))
    import okww_rustdesk_combat as runner

    fake_dualpc = pytypes.ModuleType('dualpc')
    fake_garden_mod = pytypes.ModuleType('dualpc.garden')
    fake_garden_mod.in_active_garden = lambda task: False
    monkeypatch.setitem(sys.modules, 'dualpc', fake_dualpc)
    monkeypatch.setitem(sys.modules, 'dualpc.garden', fake_garden_mod)

    ran = []
    device = SimpleNamespace(armed=False, permit=lambda: None)
    task = SimpleNamespace(
        frame=None,
        executor=None,
        next_frame=lambda: None,
        in_team_and_world=lambda: True,
        book_is_open=lambda: False,
        run=lambda: ran.append(device.armed),
        read_weekly_garden_progress=lambda: 6000,
    )
    checkpoints = []
    report = {}

    runner.run_garden(task, device, checkpoints.append, report, execute=True)

    assert ran == [True]
    assert not device.armed
    assert checkpoints == ['before', 'garden-verification']
    assert report['garden_points'] == 6000
    assert report['garden_completed'] is True
    assert report['outcome'] == 'reward_review_required'


def test_combat_device_refreshes_observation_after_long_menu_sleep():
    edges = []
    control = _make_control(edges)
    device = CombatDevice(control, lambda: None)
    device.armed = True
    # Without any initial observation, blind input is still rejected.
    with pytest.raises(RuntimeError, match='missing or expired'):
        device.send_key('esc', down_time=0)
    # After an initial observation, a >3.5s menu sleep refreshes the frame automatically.
    device.fault = None
    device.read_image()
    assert control.frame_generation == 1
    device.last_observation -= 4.5
    device.send_key('esc', down_time=0)
    assert control.frame_generation == 2
    assert edges == [('key_down', 'esc'), ('key_up', 'esc')]


def test_combat_device_clickable_release_all_and_continuous_swipe():
    edges = []
    control = _make_control(edges)
    device = CombatDevice(control, lambda: None)
    assert device.clickable() is False
    device.armed = True
    assert device.clickable() is True
    device.read_image()

    # RahaiBlocksTask passes float seconds (<10); Task.swipe passes integer ms (>=10).
    device.swipe(1500, 500, 900, 500, 0.08)
    assert edges[0] == ('move', 2048, 1500, 500)
    assert edges[1] == ('down', 'left')
    assert edges[-1] == ('up', 'left')
    assert all(e[0] == 'move' for e in edges[2:-1])

    edges.clear()
    device.mouse_down(400, 400)
    device.send_key_down('r')
    device.client.release_all()
    assert not device.buttons
    assert not device.keys
    assert ('up', 'left') in edges
    assert ('key_up', 'r') in edges


def test_run_event_galgame_verifies_start_state_and_records_result(monkeypatch):
    from pathlib import Path

    monkeypatch.syspath_prepend(str(Path(__file__).resolve().parents[1] / 'tools'))
    import okww_rustdesk_combat as runner

    edges = []
    control = _make_control(edges)
    device = CombatDevice(control, lambda: None)
    task = SimpleNamespace(
        executor=None,
        frame=None,
        _shores_start_distance=None,
        next_frame=lambda: device.read_image(),
        reset_to_start=lambda: None,
        verify_start_state=lambda: True,
        run=lambda: {'限时奖励': '14/14', '常驻奖励': '15/15'},
    )
    checkpoints = []
    report = {}

    runner.run_event(task, device, checkpoints.append, report, event_name='galgame', execute=True)

    assert not device.armed
    assert checkpoints == ['before', 'event-verification']
    assert report['event_ready'] is True
    assert report['event_result'] == {'限时奖励': '14/14', '常驻奖励': '15/15'}
    assert report['outcome'] == 'reward_review_required'


def test_install_galgame_hooks_scans_full_reward_list_and_remembers_skipped_points(monkeypatch):
    import sys
    import types as pytypes
    from pathlib import Path

    monkeypatch.syspath_prepend(str(Path(__file__).resolve().parents[1] / 'tools'))
    import okww_rustdesk_combat as runner

    class FakeBox:
        def __init__(self, name, x, y, w=40, h=24):
            self.name = name
            self.x = x
            self.y = y
            self.width = w
            self.height = h

        def center(self):
            return (self.x + self.width // 2, self.y + self.height // 2)

    class FakeGalGameTask:
        width = 1920
        height = 1080

        def _play_step(self, boxes, date):
            return False

        def _resume_state(self, boxes):
            return None

        def _tutorial(self, boxes):
            return False

        def _claim_rewards(self, title, button):
            return None

        def _play_anniversary_map(self, boxes):
            return False

        def _schedule_activity(self, tabs, activities, slot):
            return True

        def _skipped_outing(self, boxes, marker):
            return False

        def _enter_location(self, location):
            return True

        def _visit_location(self, boxes):
            return True

        def _buy_in_shop(self, boxes):
            pass

        def _reward_title(self, boxes):
            return None

        def _scan_reward_list(self, title, boxes):
            return None

    fake_gal_mod = pytypes.ModuleType('src.task.GalGameTask')
    fake_gal_mod.GalGameTask = FakeGalGameTask
    fake_gal_mod.COURSES = ('语言课程', '思考训练')
    monkeypatch.setitem(sys.modules, 'src', pytypes.ModuleType('src'))
    monkeypatch.setitem(sys.modules, 'src.task', pytypes.ModuleType('src.task'))
    monkeypatch.setitem(sys.modules, 'src.task.GalGameTask', fake_gal_mod)

    runner.install_galgame_hooks()
    task = FakeGalGameTask()
    task._claim_log = {'常驻奖励': '11/15'}
    task._skipped_outings = set()
    task._skipped_commissions = set()
    task._current_room = '综合教学楼'
    task._commission_offer = lambda b: None
    task._active_date = (10, 12)
    task._scanned_festival = False
    task._need_shop_buy = False
    task._shop_buys = 3
    logs = []
    scrolls = []
    clicks = []
    bars = iter([
        (150, 950, 150, 420),
        (150, 950, 150, 420),
        (150, 950, 420, 690),
        (150, 950, 680, 948),
    ])
    pages = [
        [
            FakeBox('a常驻奖励', 90, 50),
            FakeBox('通过天马集团的「最终考察」', 820, 230),
            FakeBox('进行中', 1650, 230),
        ],
        [
            FakeBox('a常驻奖励', 90, 50),
            FakeBox('累计达成2个不同故事结局', 820, 420),
        ],
        [
            FakeBox('a常驻奖励', 90, 50),
            FakeBox('达成任意一个故事结局', 820, 820),
        ],
    ]
    page_idx = [0]

    def label_lookup(boxes, text, region=None, contains=False):
        for box in boxes:
            cx, cy = box.center()
            if region is not None:
                x1, y1, x2, y2 = region
                if not (x1 * task.width <= cx <= x2 * task.width and y1 * task.height <= cy <= y2 * task.height):
                    continue
            if (text in box.name) if contains else (box.name == text):
                return box
        return None

    task._label = label_lookup
    task.ocr = lambda *a, **kw: []
    task._reward_page = lambda title, boxes=None: task._reward_title(boxes or pages[page_idx[0]]) == title
    task._reward_scrollbar = lambda: next(bars)
    task._row_has_astrite = lambda cy: False
    task._read = lambda: pages[page_idx[0]]
    task.scroll_relative = lambda rx, ry, step: (
        scrolls.append(step),
        page_idx.__setitem__(0, min(len(pages) - 1, page_idx[0] + (1 if step < 0 else 0))),
    )
    task.sleep = lambda s: None
    task.log_info = logs.append
    task.click = lambda *a, **kw: clicks.append((a, kw))

    # Header prefixed with icon glyph still resolves cleanly and full-list scan returns 0 with -6 wheel steps.
    assert task._reward_title(pages[0]) == '常驻奖励'
    assert task._scan_reward_list('常驻奖励', pages[0]) == 0
    assert scrolls == [-6, -6]
    assert any('已核对至列表底部' in line for line in logs)

    # Shop completion records venue coordinates so festival banners do not re-enter the same shop.
    shop_marker = FakeBox('学院商店', 960, 540)
    task._read = lambda: [FakeBox('个人背包', 1080, 70)]
    task._enter_location(shop_marker)
    task._buy_in_shop([])
    assert task._skipped_outing([], FakeBox('！', 968, 546)) is True

    # 3-commission cap confirmation dialog cancels cleanly and marks the date's commissions skipped.
    cap_boxes = [
        FakeBox('当前已接取3个「特别委托」，是否仍要继续接取？', 620, 460),
        FakeBox('取消', 560, 880),
    ]
    assert task._resume_state(cap_boxes) is True
    assert task._play_step(cap_boxes, (7, 6)) is True
    assert ((7, 6), '综合教学楼') in task._skipped_commissions
    assert clicks

