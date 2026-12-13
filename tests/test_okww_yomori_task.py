from __future__ import annotations

import time
from pathlib import Path
from types import SimpleNamespace

import pytest


@pytest.fixture
def runner(monkeypatch):
    monkeypatch.syspath_prepend(str(Path(__file__).resolve().parents[1] / 'tools'))
    import okww_yomori_task

    return okww_yomori_task


READY = {'id': 'gamer', 'clientMode': 'direct_gpu', 'mcpReady': True, 'width': 1920, 'height': 1080}


@pytest.mark.parametrize(('changes', 'execute', 'reject'), [
    ({}, True, False),
    ({'controlAllowed': False}, False, False),
    ({'controlAllowed': False}, True, True),
    ({'channels': [dict(READY, id='wrong')]}, True, True),
    ({'channels': [dict(READY, width=1280, height=720)]}, True, True),
    ({'channels': [dict(READY, mcpReady=False)]}, True, True),
    ({'channels': [dict(READY, clientMode='embedded')]}, True, True),
    ({'channels': [dict(READY, clientMode='embedded')]}, False, True),
    ({'channels': [{k: v for k, v in READY.items() if k != 'clientMode'}]}, False, True),
    ({'channels': [{}, {}]}, False, True),
    ({'queue': {'isRunning': True}}, True, True),
    ({'queue': {}}, False, True),
])
def test_channel_preflight(runner, monkeypatch, changes, execute, reject):
    def rpc(tool, args, *, url):
        assert tool == 'yomori_status'
        assert args == {'channel': 'gamer', 'log_lines': 0}
        assert url == 'http://configured-controller/'
        return {'structuredContent': {
            'clientMode': 'direct_gpu', 'channels': [READY],
            'controlAllowed': True,
            'queue': {'isRunning': False},
            **changes,
        }}

    monkeypatch.setattr(runner, 'call_mcp', rpc)
    if reject:
        with pytest.raises(RuntimeError):
            runner.require_ready_channel('gamer', 'http://configured-controller/', execute=execute)
    else:
        runner.require_ready_channel('gamer', 'http://configured-controller/', execute=execute)


@pytest.mark.parametrize(('execute', 'start', 'transition', 'sent', 'labels', 'result'), [
    (False, 'world', {}, [], ['before'], 'observation_only'),
    (True, 'guide', {}, [], ['before'], 'requires the open world'),
    (True, 'world', {'f2': None}, ['f2'], ['before'], 'did not dispatch F2'),
    (True, 'world', {'f2': 'unknown'}, ['f2'], ['before'], 'Guide did not become visible'),
    (True, 'world', {'esc': 'unknown'}, ['f2', 'esc'], ['before', 'guide-open'], 'Could not confirm return'),
    (True, 'world', {}, ['f2', 'esc'], ['before', 'guide-open', 'guide-closed'], 'control_verified'),
])
def test_guide_check_only_sends_verified_transitions(runner, execute, start, transition, sent, labels, result):
    device = SimpleNamespace(armed=False, permit=lambda: None)
    scene, keys, checkpoints, report = start, [], [], {}

    def send_key(key, *, down_time):
        nonlocal scene
        assert device.armed and down_time == 0.09
        keys.append(key)
        scene = transition.get(key, {'f2': 'guide', 'esc': 'world'}[key])
        return scene is not None

    task = SimpleNamespace(next_frame=lambda: None, in_team_and_world=lambda: scene == 'world',
                           book_is_open=lambda: scene == 'guide', send_key=send_key,
                           wait_until=lambda condition, **_: condition())
    if result in ('control_verified', 'observation_only'):
        runner.run_guide_check(task, device, checkpoints.append, report, execute=execute)
        assert report['outcome'] == result
    else:
        with pytest.raises(RuntimeError, match=result):
            runner.run_guide_check(task, device, checkpoints.append, report, execute=execute)
        assert 'outcome' not in report
    assert not device.armed
    assert keys == sent
    assert checkpoints == labels


def test_cooperative_stop_is_scoped_and_honors_deadline(runner, monkeypatch, tmp_path):
    monkeypatch.setattr(runner, 'require_no_safety_stop', lambda _: None)
    run_dir = tmp_path / 'task'
    run_dir.mkdir()
    panel_stop = tmp_path / 'STOP'
    deadline = time.monotonic() + 30
    runner.require_run_active(run_dir, panel_stop, deadline)
    panel_stop.touch()
    with pytest.raises(RuntimeError, match='STOP requested'):
        runner.require_run_active(run_dir, panel_stop, deadline)
    runner.require_run_active(run_dir, tmp_path / 'other-run-STOP', deadline)
    (run_dir / 'STOP').touch()
    with pytest.raises(RuntimeError, match='STOP requested'):
        runner.require_run_active(run_dir, None, deadline)
    (run_dir / 'STOP').unlink()
    with pytest.raises(RuntimeError, match='deadline'):
        runner.require_run_active(run_dir, None, time.monotonic() - 1)


def test_yomori_entrypoint_loads_in_isolated_interpreter():
    import subprocess
    import sys

    script = Path(__file__).resolve().parents[1] / 'tools' / 'okww_yomori_task.py'
    result = subprocess.run(
        [sys.executable, '-I', '-B', str(script), '--help'],
        capture_output=True, timeout=20, check=True,
    )
    assert b'--channel-id' in result.stdout and b'--peer-id' not in result.stdout


def test_frame_sample_uses_disarmed_device_and_excludes_warmup(runner, monkeypatch):
    samples = iter([0.5] * 5 + [0.05] * 19 + [0.15])
    now = 0.0

    def read():
        nonlocal now
        now += next(samples)

    monkeypatch.setattr(runner, 'time', SimpleNamespace(perf_counter=lambda: now))
    device = SimpleNamespace(get_frame=read, armed=True, attempts=0)
    with pytest.raises(RuntimeError, match='read-only'):
        runner.sample_frames(device, 20)
    device.armed = False
    result = runner.sample_frames(device, 20)
    assert result['frames'] == 20 and result['p50_ms'] == 50
    assert result['fps'] == pytest.approx(20 / 1.1, abs=0.001)
    assert next(samples, None) is None


@pytest.mark.parametrize('args', [['0'], ['1'], ['101'], ['50', '--execute']])
def test_invalid_frame_sampling_does_not_start_a_task(runner, monkeypatch, args):
    monkeypatch.setattr(runner.sys, 'argv', ['okww', 'daily', '--channel-id', 'game', '--sample-frames', *args])
    monkeypatch.setattr(runner, 'run', lambda *a, **kw: pytest.fail('unexpected run'))
    with pytest.raises(SystemExit) as err:
        runner.main()
    assert err.value.code == 2


@pytest.mark.parametrize('execute, world, points, outcome', [
    (False, True, 120, 'observation_only'),
    (True, False, 120, None),
    (True, True, 99, 'unconfirmed'),
    (True, True, 100, 'reward_review_required'),
    (True, True, 120, 'reward_review_required'),
])
def test_claim_after_combat_cannot_run_farming_or_refill(runner, execute, world, points, outcome):
    events, report = [], {}
    device = SimpleNamespace(armed=False, permit=lambda: None)
    original = {'Use Stamina Cubes for Daily': True}

    def claim():
        assert task.config['Use Stamina Cubes for Daily'] is False and device.armed
        events.append('claim')

    task = SimpleNamespace(config=original, next_frame=lambda: None, in_team_and_world=lambda: world,
                           book_is_open=lambda: 'open' in events, openF2Book=lambda _: events.append('open'),
                           get_stamina=lambda: (1, 480, 481), open_daily=lambda: (0, True),
                           get_total_daily_points=lambda: points, claim_daily=claim)
    if execute and not world:
        with pytest.raises(RuntimeError, match='world'):
            runner.run_daily_claim(task, device, events.append, report, execute=execute)
    else:
        runner.run_daily_claim(task, device, events.append, report, execute=execute)
        assert report['outcome'] == outcome
    assert task.config is original and not device.armed
    if execute and world:
        assert events == ['before', 'open', 'stamina', 'activity-before', 'claim', 'daily-verification']
        assert report['daily_points'] == points and report['rewards_require_visual_review'] is True
        assert (report['stamina'], report['backup_stamina']) == (1, 480)
    else:
        assert events == ['before']


@pytest.mark.parametrize('route', ['native', 'bound', 'missing', 'wrong_owner', 'read_only'])
def test_garden_shop_is_close_only_and_restored(runner, monkeypatch, route):
    events, report = [], {}

    class Garden:
        def run_garden_shop(self):
            pytest.fail('native purchase path reached')

        def next_frame(self):
            events.append('new frame')

        def find_one(self, name, *, threshold):
            assert name == 'garden_shop_close' and threshold >= 0.82
            assert events == ['new frame']
            return None if route == 'missing' else 'close'

        def click(self, target, **kwargs):
            events.append(target)

        def log_info(self, message):
            pass

    task = Garden()
    shop = SimpleNamespace(run_shop=Garden.run_garden_shop)
    garden = SimpleNamespace(use_garden_blessing=None)
    monkeypatch.setitem(runner.sys.modules, 'dualpc', SimpleNamespace(garden_shop=shop, garden=garden))

    def run(owner, *args, execute):
        if not execute:
            assert shop.run_shop is Garden.run_garden_shop
        elif route == 'bound':
            owner.run_garden_shop()
        else:
            shop.run_shop(Garden() if route == 'wrong_owner' else owner)

    monkeypatch.setattr(runner, 'run_garden', run)
    if route in ('missing', 'wrong_owner'):
        with pytest.raises(RuntimeError, match='Garden shop'):
            runner.run_garden_without_purchases(task, None, None, report, execute=True)
        assert 'close' not in events
    else:
        runner.run_garden_without_purchases(task, None, None, report, execute=route != 'read_only')
        assert events == ([] if route == 'read_only' else ['new frame', 'close'])
    assert shop.run_shop is Garden.run_garden_shop and 'run_garden_shop' not in vars(task)
    assert bool(report.get('garden_purchases_disabled')) == (route != 'read_only')
    assert garden.use_garden_blessing is None


def test_garden_blessing_once_per_stage_day_and_round(runner, monkeypatch):
    calls, report = [], {}
    turn = (1, 1)

    class Garden:
        def run_garden_shop(self):
            pytest.fail('unexpected purchase')

    task = Garden()
    task._garden_skill_attempts = {}

    def native(owner, already_open=False):
        if not already_open:
            if turn is None:
                return False
            owner._garden_skill_attempts[turn] = owner._garden_skill_attempts.get(turn, 0) + 1
        calls.append((turn, already_open))
        return True  # Upstream may not confirm any uses and try again next frame.

    garden = SimpleNamespace(use_garden_blessing=native, garden_turn=lambda owner: turn)
    shop = SimpleNamespace(run_shop=Garden.run_garden_shop)
    monkeypatch.setitem(runner.sys.modules, 'dualpc', SimpleNamespace(garden_shop=shop, garden=garden))

    def run(owner, *args, execute):
        nonlocal turn
        for step in ((1, 1), (1, 2), (2, 2)):
            turn = step
            assert garden.use_garden_blessing(owner)
            assert not garden.use_garden_blessing(owner)
            assert not garden.use_garden_blessing(owner)
        assert garden.use_garden_blessing(owner, already_open=True)
        turn = None
        assert not garden.use_garden_blessing(owner)
        turn = (1, 1)
        owner._garden_skill_attempts = {}
        assert garden.use_garden_blessing(owner)
        assert not hasattr(owner, '_garden_skill_checked_turn')

    monkeypatch.setattr(runner, 'run_garden', run)
    runner.run_garden_without_purchases(task, None, None, report, execute=True)
    assert garden.use_garden_blessing is native
    assert calls == [((1, 1), False), ((1, 2), False), ((2, 2), False), ((2, 2), True), ((1, 1), False)]
    assert report['garden_blessing_opens'] == 4


@pytest.mark.parametrize('configured', [None, '3'])
def test_worker_blas_default_preserves_explicit_settings(configured):
    import subprocess
    import sys

    script = Path(__file__).resolve().parents[1] / 'tools' / 'okww_yomori_task.py'
    check = '''
import os, runpy, sys
script, requested = sys.argv[1:]
if requested:
    os.environ['OPENBLAS_NUM_THREADS'] = requested
else:
    os.environ.pop('OPENBLAS_NUM_THREADS', None)
sys.argv = [script, '--help']
try:
    runpy.run_path(script, run_name='__main__')
except SystemExit as exc:
    assert exc.code == 0
assert os.environ['OPENBLAS_NUM_THREADS'] == (requested or '1')
'''
    subprocess.run([sys.executable, '-I', '-B', '-c', check, str(script), configured or ''],
                   capture_output=True, timeout=20, check=True)


@pytest.mark.parametrize('second', ['点击连接', '同意', '登录', '验证码', '移动'])
def test_daily_connect_requires_stable_prompt_and_world(runner, second):
    presses = []
    frames = iter(['点击连接', second])
    device = SimpleNamespace(armed=False, permit=lambda: None, width=1920, height=1080)

    def ocr(*args, **kw):
        text = next(frames)
        return [SimpleNamespace(name='点击连接' if text == '移动' else text,
                                x=800 if text == '移动' else 900, y=930, width=110, height=32)]

    def click(box):
        assert device.armed
        presses.append(box.name)

    task = SimpleNamespace(next_frame=lambda: None, in_team_and_world=lambda: bool(presses),
                           ocr=ocr, click=click, sleep=lambda _: None)
    report = {}
    if second == '点击连接':
        runner.connect_daily(task, device, report)
        assert presses == ['点击连接'] and report['connect_clicked']
    else:
        with pytest.raises(RuntimeError, match='connect'):
            runner.connect_daily(task, device, report)
        assert not presses
    assert not device.armed
