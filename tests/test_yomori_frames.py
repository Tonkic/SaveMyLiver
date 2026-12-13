from __future__ import annotations

import mmap
import struct
import sys
import time
from contextlib import nullcontext
from uuid import uuid4

import pytest

from savemyliver.backends.okww.yomori import YomoriOkwwControl, YomoriOkwwDevice
from savemyliver.backends.yomori import frames


class Service:
    def __init__(self):
        self.events = []
        self.control = False
        self.seq = 0
        self.changes = {}
        self.identity = {'stream': 'a' * 32, 'sessionGeneration': 'b' * 32, 'channelId': 'game'}
        self.slot = {'width': 1920, 'height': 1080, 'format': 'bgra8', 'adapterLuid': '123'}
        self.view = bytearray(1920 * 1080 * 4 + 16)
        self.view[8:12] = bytes((3, 7, 11, 255))

    def rpc(self, name, args, *, url):
        action = args['action']
        self.events.append((name, action))
        if name == 'yomori_window_input':
            assert self.control and args['session_generation'] == 'b' * 32
            if action in ('acquire', 'key_down', 'renew'):
                assert args['frame_seq'] == self.seq and args['window_binding'] == 'window'
            if action != 'acquire':
                assert args['lease_id'] == 'owner'
            return {'structuredContent': {'action': action, 'channelId': 'game', 'sessionGeneration': 'b' * 32,
                                          'leaseId': 'owner', 'leaseMs': 5000}}
        assert name == 'yomori_frames'
        data = self.identity.copy()
        if action == 'open':
            assert args['scope'] == 'window' and args['process_exe'] == YomoriOkwwControl.process_exe
            self.control = args['for_input']
            data.update(self.slot, scope='window', forInput=self.control)
        else:
            assert args['stream'] == 'a' * 32
            if action == 'acquire':
                assert args['after_seq'] == (self.seq * 100)
                self.seq += 1
                self.stamp = time.time_ns() // 1_000_000
                for offset in (0, len(self.view) - 8):
                    struct.pack_into('<q', self.view, offset, self.seq * 100)
                data.update(self.slot, sourceSeq=self.seq * 100, capturedAtMs=self.stamp,
                            slotGeneration='a' * 32, resource='Local\\YomoriRead_' + 'c' * 32,
                            length=len(self.view), stride=7680)
            elif action == 'release':
                assert args['source_seq'] == self.seq * 100
                data.update(sourceSeq=self.seq * 100, capturedAtMs=self.stamp, windowBinding='window',
                            frameSeq=self.seq if self.control else self.seq * 100)
            else:
                assert action == 'close'
                data.update(closed=True)
        data.update(self.changes.get(action, {}))
        return {'structuredContent': data}

    def client(self, execute=False):
        client = YomoriOkwwControl('game', lambda: None, execute=execute, rpc=self.rpc)
        assert client.configure_frames({'frameProtocol': 'direct_gpu_v1', 'tokenRequired': True}) == 'bgra8'
        return client


@pytest.fixture
def service(monkeypatch):
    s = Service()
    monkeypatch.setattr(frames, '_open_view', lambda name, length: nullcontext(s.view))
    return s


def test_shared_frame_is_owned_and_never_replays_held_input(service):
    with service.client(execute=True) as client:
        device = YomoriOkwwDevice(client, lambda: None)
        device.armed = True
        bgr = device.get_frame()
        assert bgr.flags.c_contiguous and bgr.flags.writeable and bgr[0, 0].tolist() == [3, 7, 11]
        bgr[0, 0] = 0
        assert client.capture_image()[0].getpixel((0, 0)) == (11, 7, 3)
        client.send_key_down('w')
        client._expires = time.monotonic() + 1
        device.get_frame()
        assert device.last_frame_generation == 2
    assert [action for name, action in service.events if name == 'yomori_window_input'] == [
        'acquire', 'key_down', 'renew', 'close']
    assert service.events[-1] == ('yomori_frames', 'close')


def test_read_only_stream_cannot_acquire_a_lease(service):
    with service.client() as client:
        client.wait_for_new_frame(None)
        assert client.frame_generation == 100
        with pytest.raises(RuntimeError, match='observation-only'):
            client.send_key_down('w')
    assert not service.control and all(name == 'yomori_frames' for name, _ in service.events)


@pytest.mark.parametrize(('action', 'bad'), [
    ('open', {'adapterLuid': '0'}), ('open', {'scope': 'channel'}), ('open', {'forInput': False}),
    ('acquire', {'format': 'd3d11'}), ('acquire', {'length': 10}), ('acquire', {'stride': 1024}),
    ('acquire', {'sourceSeq': 0}), ('acquire', {'capturedAtMs': 1}), ('acquire', {'width': 1919}),
    ('acquire', {'sessionGeneration': 'f' * 32}), ('acquire', {'slotGeneration': 'x' * 32}),
    ('acquire', {'resource': 'Global\\YomoriFrame_' + 'a' * 32}), ('acquire', {'adapterLuid': '124'}),
    ('release', {'sourceSeq': 101}), ('release', {'channelId': 'other'}), ('release', {'windowBinding': ''}),
])
def test_invalid_slot_faults_without_retry_or_png(service, action, bad):
    service.changes[action] = bad
    with service.client(execute=True) as client:
        with pytest.raises(RuntimeError):
            client.wait_for_new_frame(None)
        with pytest.raises(RuntimeError, match='no fallback'):
            client.send_key_down('w')
    assert service.events[-1] == ('yomori_frames', 'close')
    assert all(name == 'yomori_frames' for name, _ in service.events)


def test_changed_window_and_replayed_source(service):
    for action, bad in [('release', {'windowBinding': 'other'}), ('acquire', {'sourceSeq': 100})]:
        service.seq = 0
        service.changes.clear()
        with service.client(execute=True) as client:
            client.wait_for_new_frame(None)
            service.changes[action] = bad
            with pytest.raises(RuntimeError):
                client.wait_for_new_frame(1)
            assert not client.connected


def test_stop_before_ack_discards_unconfirmed_frame(service):
    def permit():
        if service.seq:
            raise RuntimeError('stopped')
    with service.client(execute=True) as client:
        client.permit = permit
        with pytest.raises(RuntimeError, match='stopped'):
            client.wait_for_new_frame(None)
    assert [action for _, action in service.events] == ['open', 'acquire', 'close']


@pytest.mark.parametrize('start,end', [(0, 7), (7, 6)])
def test_torn_frame(start, end):
    with pytest.raises(RuntimeError, match='slot'):
        frames._copy_bgr(struct.pack('<q4xq', start, end), 1, 1, 7)


@pytest.mark.skipif(sys.platform != 'win32', reason='Windows named memory')
def test_open_existing_windows_slot_without_creating_a_replacement():
    name = 'Local\\YomoriRead_' + uuid4().hex
    with mmap.mmap(-1, 20, tagname=name) as writer:
        writer[:] = struct.pack('<q4Bq', 7, 1, 2, 3, 255, 7)
        with frames._open_view(name, 20) as view:
            result = frames._copy_bgr(view, 1, 1, 7)
    assert result.tolist() == [[[1, 2, 3]]]
    with pytest.raises(OSError), frames._open_view(name, 20):
        pytest.fail('missing mapping was recreated')


GPU_TIMEOUT = 'MCP rejected yomori_frames: 显存取帧失败，请核对代理版本和窗口：未等到新的窗口 GPU 帧'


def simulate_retired_stream(service, *, fail='acquire', changes=None, message=GPU_TIMEOUT):
    # The controller retires the failed slot; the next one has its own after_seq origin.
    original = service.rpc
    retired = False
    new_stream = 'd' * 32

    def rpc(name, args, *, url):
        nonlocal retired
        action = args['action']
        if name == 'yomori_frames' and not retired and service.seq == (2 if fail == 'release' else 1) and action == fail:
            retired = True
            service.events.append((name, 'timeout'))
            raise RuntimeError(message)
        if name == 'yomori_frames' and retired and (action == 'open' or args.get('stream') == new_stream):
            if action != 'open':
                args = dict(args, stream='a' * 32)
            if action == 'acquire' and service.seq == 1:
                assert args['after_seq'] == 0
                args = dict(args, after_seq=100)
            data = original(name, args, url=url)['structuredContent']
            data['stream'] = new_stream
            if action == 'acquire':
                data.update(slotGeneration=new_stream, resource='Local\\YomoriRead_' + 'e' * 32)
            data.update((changes or {}).get(action, {}))
            return {'structuredContent': data}
        return original(name, args, url=url)

    service.rpc = rpc


def test_bgra_pause_opens_new_slot_after_idle_lease_no_replay(service):
    simulate_retired_stream(service)
    with service.client(execute=True) as client:
        device = YomoriOkwwDevice(client, lambda: None)
        device.armed = True
        device.get_frame()
        client.send_key_down('w')
        client.send_key_up('w')
        client._expires = client._expires_latest = time.monotonic() - 1
        assert device.get_frame()[0, 0].tolist() == [3, 7, 11]
        assert device.last_frame_generation == 2
        client.send_key_down('e')
        client.send_key_up('e')
    assert [a for name, a in service.events if name == 'yomori_frames'] == [
        'open', 'acquire', 'release', 'timeout', 'close', 'open', 'acquire', 'release', 'close']
    assert [a for name, a in service.events if name == 'yomori_window_input'] == [
        'acquire', 'key_down', 'key_up', 'acquire', 'key_down', 'key_up', 'close']


@pytest.mark.parametrize('changes', [
    {'open': {'sessionGeneration': 'f' * 32}}, {'open': {'adapterLuid': '456'}},
    {'acquire': {'sourceSeq': 100}}, {'release': {'windowBinding': 'different'}},
])
def test_bgra_reopen_pins_original_identity_and_source(service, changes):
    simulate_retired_stream(service, changes=changes)
    with service.client(execute=True) as client:
        client.wait_for_new_frame(None)
        with pytest.raises(RuntimeError):
            client.wait_for_new_frame(1, timeout=12)
        assert client.fault and client.frame_generation == 1
    assert service.events.count(('yomori_frames', 'open')) == 2
    assert all(name == 'yomori_frames' for name, _ in service.events)


@pytest.mark.parametrize('case', ['held', 'close', 'release'])
def test_bgra_no_reopen_for_uncertain_ownership_or_ack(service, case):
    simulate_retired_stream(service, fail='release' if case == 'release' else 'acquire')
    if case == 'close':
        service.changes['close'] = {'closed': False}
    with service.client(execute=True) as client:
        client.wait_for_new_frame(None)
        if case == 'held':
            client.send_key_down('w')
        with pytest.raises(RuntimeError):
            client.wait_for_new_frame(1, timeout=12)
        assert client.fault
    assert service.events.count(('yomori_frames', 'open')) == 1
    if case == 'held':
        assert service.events[-2:] == [('yomori_window_input', 'close'), ('yomori_frames', 'close')]


@pytest.mark.parametrize('lead, recover', [('296070', True), ('500000', True), ('0', False),
                                           ('500001', False), ('-1', False), ('296070 extra', False)])
def test_wgc_wait_budget_before_delivery(service, lead, recover):
    message = f'MCP rejected yomori_frames: 显存取帧失败，请核对代理版本和窗口：WGC 取帧剩余时间不足：领先 {lead} × 100 ns'
    simulate_retired_stream(service, message=message)
    with service.client(execute=True) as client:
        client.wait_for_new_frame(None)
        if recover:
            assert client.wait_for_new_frame(1, timeout=12)
            assert client.capture_retries == 1 and client.frame_generation == 2
        else:
            with pytest.raises(RuntimeError):
                client.wait_for_new_frame(1, timeout=12)
            assert client.fault and not client.capture_retries


@pytest.mark.parametrize('case', ['refresh', 'observe', 'stop', 'deadline', 'cancel', 'held', 'changed'])
def test_bgra_observation_near_lease_expiry(service, monkeypatch, case):
    from types import SimpleNamespace

    from savemyliver.backends.okww import combat, remote_device, yomori

    clock = SimpleNamespace(now=100.0, time_ns=time.time_ns)
    clock.monotonic = lambda: clock.now
    clock.sleep = lambda secs: setattr(clock, 'now', clock.now + secs)
    for module in (combat, remote_device, yomori):
        monkeypatch.setattr(module, 'time', clock)
    rpc = service.rpc
    reads = []

    def timed_rpc(name, args, *, url):
        if name == 'yomori_frames' and args['action'] == 'acquire' and service.seq:
            reads.append(clock.now)
            start = clock.now
            clock.now += 0.08
            if start < 105 <= clock.now or case == 'cancel':
                raise RuntimeError('取帧已取消或输入代次已变化')
        return rpc(name, args, url=url)

    service.rpc = timed_rpc
    with service.client(execute=True) as client:
        device = YomoriOkwwDevice(client, lambda: None)
        device.armed = True
        device.get_frame()
        client.send_key_down('w')
        if case != 'held':
            client.send_key_up('w')
        clock.now = 104.97
        if case == 'stop':
            def permit():
                if clock.now >= 105:
                    raise RuntimeError('STOP requested')
            client.permit = permit
        if case == 'changed':
            service.changes['release'] = {'windowBinding': 'changed'}
        if case == 'refresh':
            device.send_key_down('e')  # stale observation: refresh before dispatch
            device.send_key_up('e')
        elif case == 'observe':
            device.get_frame()
        else:
            reason = {'stop': 'STOP', 'deadline': 'budget', 'held': '代次', 'cancel': '代次', 'changed': 'on release'}
            with pytest.raises(RuntimeError, match=reason[case]):
                client.wait_for_new_frame(1, timeout=0.1 if case == 'deadline' else 12)
            assert client.fault and client.frame_generation == 1
        assert client.capture_retries == 0
    if case in ('stop', 'deadline'):
        assert reads == []
    elif case == 'held':
        assert reads == [104.97]
    else:
        assert len(reads) == 1 and reads[0] >= 105.15
    actions = [a for name, a in service.events if name == 'yomori_window_input']
    if case == 'refresh':
        assert actions == ['acquire', 'key_down', 'key_up'] * 2 + ['close']
    elif case == 'held':
        assert actions == ['acquire', 'key_down', 'close']
    else:
        assert actions == ['acquire', 'key_down', 'key_up'] + (['close'] if case in ('deadline', 'stop') else [])
