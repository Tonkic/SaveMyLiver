from __future__ import annotations

import base64
import io
import json
from types import SimpleNamespace

import pytest
from PIL import Image

from savemyliver.backends.okww import yomori

CHANNEL = 'gamer-id'
GENERATION = '0123456789abcdef' * 2
ENDPOINT = 'http://127.0.0.1:32100/mcp/'


class FakeController:
    def __init__(self):
        self.calls = []
        self.seq = 0
        self.mono = 100.0
        self.frame_changes = {}
        self.fail_action = None
        self.stamp = 100_000
        buffer = io.BytesIO()
        Image.new('RGB', (1920, 1080), (0, 2, 4)).save(buffer, format='PNG')
        self.png = base64.b64encode(buffer.getvalue()).decode()

    def rpc(self, name, arguments, *, url):
        assert url == ENDPOINT
        assert arguments['channel_id'] == CHANNEL
        if name == 'yomori_window_screenshot':
            assert arguments['process_exe'] == 'Client-Win64-Shipping.exe'
            self.seq += 1
            meta = {'channelId': CHANNEL, 'sessionGeneration': GENERATION, 'windowBinding': 'window-a',
                    'width': 1920, 'height': 1080, 'frameSeq': self.seq, 'capturedAtMs': self.stamp}
            meta.update(self.frame_changes)
            self.calls.append(('observe', arguments))
            return {'structuredContent': meta, 'content': [
                {'type': 'text', 'text': json.dumps(meta)},
                {'type': 'image', 'mimeType': 'image/png', 'data': self.png},
            ]}
        assert name == 'yomori_window_input'
        assert arguments['session_generation'] == GENERATION
        action = arguments['action']
        self.calls.append((action, arguments))
        if action == self.fail_action:
            raise TimeoutError('lost input reply')
        if action in ('acquire', 'renew', 'key_down', 'mouse_down', 'move', 'wheel'):
            assert arguments['frame_seq'] == self.seq and arguments['window_binding'] == 'window-a'
        else:
            assert 'frame_seq' not in arguments
        if action != 'acquire':
            assert arguments['lease_id'] == 'mock-lease'
        result = {'action': action, 'channelId': CHANNEL, 'sessionGeneration': GENERATION}
        if action in ('acquire', 'renew'):
            result.update(leaseMs=5000, leaseId='mock-lease')
        return {'structuredContent': result}

    @property
    def actions(self):
        return [action for action, _ in self.calls]

    def control(self, *, execute=True):
        return yomori.YomoriOkwwControl(CHANNEL, lambda: None, url=ENDPOINT, execute=execute, rpc=self.rpc)


@pytest.fixture
def controller(monkeypatch):
    fake = FakeController()
    monkeypatch.setattr(yomori, 'time', SimpleNamespace(monotonic=lambda: fake.mono,
                                                      sleep=lambda duration: setattr(fake, 'mono', fake.mono + duration),
                                                      time_ns=lambda: 100_000_000_000))
    return fake


def test_okww_bgr_frame_is_fresh_writable_and_separate_from_checkpoint(controller):
    with controller.control(execute=False) as control:
        device = yomori.YomoriOkwwDevice(control, lambda: None)
        frame = device.get_frame()
        assert frame.shape == (1080, 1920, 3) and frame.dtype.name == 'uint8'
        assert frame.flags.c_contiguous and frame[0, 0].tolist() == [4, 2, 0]
        frame[0, 0] = 255
        assert control.capture_image()[0].getpixel((0, 0)) == (0, 2, 4)
        assert device.get_frame()[0, 0].tolist() == [4, 2, 0]
        assert device.last_frame_generation == 2
        controller.frame_changes = {'windowBinding': 'window-b'}
        with pytest.raises(RuntimeError, match='connection or window changed'):
            device.get_frame()
        assert device.fault and device.attempts == 0
    assert controller.actions == ['observe'] * 3


def test_okww_device_renews_without_replaying_a_held_key(controller):
    with controller.control() as control:
        device = yomori.YomoriOkwwDevice(control, lambda: None)
        device.armed = True
        assert device.read_image().size == (1920, 1080)
        device.send_key_down('w')
        controller.mono += 3.6
        device.get_frame()
        device.send_key_up('w')
    assert controller.actions == ['observe', 'acquire', 'key_down', 'observe', 'renew', 'key_up', 'close']


def test_mouse_drag_and_wheel_keep_the_lease_and_client_coordinates(controller):
    with controller.control() as control:
        device = yomori.YomoriOkwwDevice(control, lambda: None)
        device.armed = True
        device._pause = lambda _duration: None
        device.read_image()
        device.swipe(20, 30, 40, 50, 0)
        device.scroll(80, 90, -26)
    assert controller.actions == ['observe', 'acquire', 'move', 'mouse_down', 'move', 'mouse_up', 'wheel', 'wheel', 'close']
    _, press = controller.calls[3]
    assert (press['x'], press['y'], press['button']) == (20, 30, 'left')
    assert [args['delta'] for name, args in controller.calls if name == 'wheel'] == [-24, -2]


def test_first_unpositioned_combat_click_pins_window_center(controller):
    with controller.control() as control:
        device = yomori.YomoriOkwwDevice(control, lambda: None)
        device.armed = True
        device._pause = lambda _duration: None
        device.read_image()
        device.click(move=False)
        device.click(move=False)
    assert controller.actions == [
        'observe', 'acquire', 'move', 'mouse_down', 'mouse_up', 'mouse_down', 'mouse_up', 'close',
    ]
    for action, args in controller.calls:
        if action in ('move', 'mouse_down'):
            assert (args['x'], args['y']) == (960, 540)


def test_unpositioned_click_in_read_only_mode_does_not_move_pointer(controller):
    with controller.control(execute=False) as control:
        device = yomori.YomoriOkwwDevice(control, lambda: None)
        device.armed = True
        device.read_image()
        with pytest.raises(RuntimeError, match='observation-only'):
            device.click(move=False)
    assert controller.actions == ['observe']


def test_read_only_mode_never_sends_input(controller):
    with controller.control(execute=False) as control:
        control.wait_for_new_frame(None)
        with pytest.raises(RuntimeError, match='observation-only'):
            control.send_key_down('w')
        control.send_key_up('w')
    assert controller.actions == ['observe']


@pytest.mark.parametrize('changes', [{'channelId': 'different'}, {'capturedAtMs': 95_000},
                                    {'frameSeq': 0}, {'width': 1280}, {'windowBinding': ''}])
def test_unverified_frame_cannot_authorize_input(controller, changes):
    controller.frame_changes = changes
    with controller.control() as control:
        with pytest.raises((RuntimeError, ValueError)):
            control.wait_for_new_frame(None)
        with pytest.raises(RuntimeError, match='no fallback'):
            control.send_key_down('w')
    assert controller.actions == ['observe']


def test_lost_reply_stops_without_replaying_a_down(controller):
    controller.fail_action = 'key_down'
    with controller.control() as control:
        control.wait_for_new_frame(None)
        with pytest.raises(TimeoutError, match='lost input reply'):
            control.send_key_down('w')
        with pytest.raises(RuntimeError, match='do not retry'):
            control.send_key_down('w')
    assert controller.actions == ['observe', 'acquire', 'key_down', 'close']


def test_reconnect_does_not_redirect_releases(controller):
    with controller.control() as control:
        control.wait_for_new_frame(None)
        control.send_key_down('w')
        controller.frame_changes = {'sessionGeneration': 'f' * 32}
        with pytest.raises(RuntimeError, match='connection or window changed'):
            control.wait_for_new_frame(1)
        with pytest.raises(RuntimeError, match='no fallback'):
            control.send_key_down('e')
    assert controller.actions == ['observe', 'acquire', 'key_down', 'observe', 'close']
    assert controller.calls[-1][1]['session_generation'] == GENERATION


def test_idle_expiry_allows_new_lease_only_after_fresh_observation(controller):
    with controller.control() as control:
        control.wait_for_new_frame(None)
        control.send_key_down('w')
        control.send_key_up('w')
        controller.mono += 6
        control.send_key_down('e')
    assert controller.actions == ['observe', 'acquire', 'key_down', 'key_up', 'observe', 'acquire', 'key_down', 'close']


def test_expiring_held_lease_fails_closed(controller):
    with controller.control() as control:
        control.wait_for_new_frame(None)
        control.send_key_down('w')
        controller.mono += 6
        with pytest.raises(RuntimeError, match='ownership cannot be confirmed'):
            control.renew_if_needed()
    assert controller.actions == ['observe', 'acquire', 'key_down', 'close']


NO_GPU_FRAME = 'MCP rejected yomori_window_screenshot: 显存取帧失败，请核对代理版本和窗口：未等到新的窗口 GPU 帧'


def stall_png(control, controller, count, message=NO_GPU_FRAME):
    def rpc(name, arguments, *, url):
        nonlocal count
        if name == 'yomori_window_screenshot' and count:
            count -= 1
            controller.calls.append(('timeout', arguments.copy()))
            controller.mono += 1.2
            raise RuntimeError(message)
        return controller.rpc(name, arguments, url=url)

    control._rpc = rpc


@pytest.mark.parametrize('stalls', [1, 5])
def test_loading_pause_recovers_new_frame_without_replaying_click(controller, stalls):
    with controller.control() as control:
        assert control.configure_frames({'frameProtocol': 'direct_gpu_v1', 'tokenRequired': False}) == 'png'
        device = yomori.YomoriOkwwDevice(control, lambda: None)
        device.armed = True
        device._pause = lambda _duration: None
        device.get_frame()
        device.click(400, 300)
        stall_png(control, controller, stalls)
        device.get_frame()
        assert device.last_frame_generation == controller.seq > 1
        assert not control.fault and not device.fault
        assert controller.actions.count('mouse_down') == controller.actions.count('mouse_up') == 1
        assert controller.actions.count('timeout') == stalls
        assert next(args for op, args in controller.calls if op == 'timeout')['lease_id'] == 'mock-lease'
        assert all(op in ('timeout', 'observe') for op in controller.actions[controller.actions.index('timeout'):])
        device.send_key_down('e')
        device.send_key_up('e')
        assert controller.actions.count('acquire') == (2 if stalls == 5 else 1)
    assert controller.actions[-1] == 'close'


@pytest.mark.parametrize('changes', [{'frameSeq': 1}, {'sessionGeneration': 'f' * 32},
                                     {'windowBinding': 'other'}, {'capturedAtMs': 95000}, {'width': 1280}])
def test_loading_pause_never_accepts_invalid_recovery_frame(controller, changes):
    with controller.control() as control:
        control.configure_frames({'frameProtocol': 'direct_gpu_v1'})
        control.wait_for_new_frame(None)
        controller.frame_changes = changes
        stall_png(control, controller, 1)
        with pytest.raises(RuntimeError):
            control.wait_for_new_frame(1, timeout=12)
        assert control.fault and control.frame_generation == 1
        assert controller.actions == ['observe', 'timeout', 'observe']


@pytest.mark.parametrize('held', ['key', 'button'])
def test_loading_pause_with_held_input_stops_and_closes_original_lease(controller, held):
    with controller.control() as control:
        control.configure_frames({'frameProtocol': 'direct_gpu_v1'})
        control.wait_for_new_frame(None)
        if held == 'key':
            control.send_key_down('w')
        else:
            control.send_mouse(yomori.PTR_MOVE, 10, 10)
            control.button_down('left')
        stall_png(control, controller, 1)
        with pytest.raises(RuntimeError, match='GPU'):
            control.wait_for_new_frame(1, timeout=12)
    assert controller.actions[-2:] == ['timeout', 'close']


@pytest.mark.parametrize('message, timeout', [(NO_GPU_FRAME, 2), (NO_GPU_FRAME, None),
                                              ('lost reply', 12), (NO_GPU_FRAME + ' (cancelled)', 12)])
def test_loading_pause_no_retry_for_short_budget_input_refresh_or_other_error(controller, message, timeout):
    with controller.control() as control:
        control.configure_frames({'frameProtocol': 'direct_gpu_v1'})
        control.wait_for_new_frame(None)
        stall_png(control, controller, 1, message)
        with pytest.raises(RuntimeError) as err:
            control.wait_for_new_frame(1, timeout=timeout)
        assert str(err.value) == message and controller.actions == ['observe', 'timeout']


def test_loading_pause_is_bounded_even_if_no_new_frame_ever_arrives(controller):
    with controller.control() as control:
        control.configure_frames({'frameProtocol': 'direct_gpu_v1'})
        control.wait_for_new_frame(None)
        stall_png(control, controller, 100)
        with pytest.raises(RuntimeError, match='GPU'):
            control.wait_for_new_frame(1, timeout=12)
        assert 1 < controller.actions.count('timeout') <= 9
        assert controller.mono <= 112 and control.fault


def test_loading_pause_obeys_stop_during_idle_expiry_wait(controller):
    with controller.control() as control:
        control.configure_frames({'frameProtocol': 'direct_gpu_v1'})
        control.wait_for_new_frame(None)
        control.send_key_down('w')
        control.send_key_up('w')
        controller.mono += 2.6
        stall_png(control, controller, 1)

        def permit():
            if controller.mono >= 103.85:
                raise RuntimeError('STOP requested')

        control.permit = permit
        with pytest.raises(RuntimeError, match='STOP requested'):
            control.wait_for_new_frame(1, timeout=12)
    assert controller.actions[-2:] == ['timeout', 'close']
