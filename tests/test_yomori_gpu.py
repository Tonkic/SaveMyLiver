from __future__ import annotations

import time

import pytest

from savemyliver.backends.okww.yomori import YomoriOkwwControl
from savemyliver.backends.yomori import d3d11, frames


@pytest.fixture
def service(monkeypatch):
    events = []
    status = {'frameProtocol': 'direct_gpu_v1', 'tokenRequired': False,
              'frameAccess': 'loopback', 'frameFormats': ['d3d11', 'bgra8']}
    identity = {'stream': 'a' * 32, 'sessionGeneration': 'b' * 32, 'channelId': 'game'}
    slot = {'width': 64, 'height': 8, 'format': 'd3d11', 'adapterLuid': '-123'}
    changes = {}
    pending = {}

    class Reader:
        def __init__(self, luid, name, width, height):
            assert (luid, width, height) == (-123, 64, 8)
            assert name == 'Local\\YomoriRead_' + 'c' * 32
            events.append('device')

        def consume(self, callback, timeout):
            assert 1 <= timeout <= 1000
            events.append('lock')
            try:
                return callback(self)
            finally:
                events.append('unlock')

        def close(self):
            events.append('dispose')

    def rpc(name, args, *, url):
        assert url == frames.DEFAULT_YOMORI_MCP_URL
        if name == 'yomori_status':
            events.append('status')
            return {'structuredContent': status}
        assert name == 'yomori_frames'
        action = args['action']
        events.append(action)
        data = identity.copy()
        if action == 'open':
            assert args['for_input'] is False and args['format'] == 'd3d11'
            assert args['channel_id'] == 'game'
            if args['scope'] == 'window':
                assert args['process_exe'] == 'demo.exe'
                pending['windowBinding'] = 'window'
            else:
                assert args['scope'] == 'channel' and 'process_exe' not in args
            data.update(slot, scope=args['scope'], forInput=False)
        elif action == 'acquire':
            assert args['after_seq'] == pending.get('sourceSeq', 0)
            pending.update(sourceSeq=args['after_seq'] + 1, capturedAtMs=time.time_ns() // 1_000_000)
            data.update(slot, sourceSeq=pending['sourceSeq'], capturedAtMs=pending['capturedAtMs'],
                        resource='Local\\YomoriRead_' + 'c' * 32, slotGeneration=identity['stream'],
                        length=0, stride=0, acquireKey=1, releaseKey=0)
        elif action == 'release':
            assert args['source_seq'] == pending['sourceSeq'] and events[-2] == 'unlock'
            data.update(pending, frameSeq=pending['sourceSeq'])
        else:
            assert action == 'close'
            data.update(closed=True)
        data.update(changes.get(action, {}))
        return {'structuredContent': data}

    monkeypatch.setattr(frames, 'TextureReader', Reader)
    monkeypatch.setattr(frames, '_open_view', lambda *_: pytest.fail('unexpected CPU mapping'))
    return rpc, events, status, changes


@pytest.mark.parametrize('exe', [None, 'demo.exe'])
def test_gpu_stream_reuses_one_device_and_confirms_after_unlock(service, exe):
    rpc, events, _, _ = service
    with frames.GpuStream('game', process_exe=exe, rpc=rpc) as stream:
        def inspect(frame):
            with pytest.raises(RuntimeError, match='busy'):
                stream.close()
            with pytest.raises(RuntimeError, match='busy'):
                stream.read(inspect)
            return 42

        assert stream.read(inspect)[0] == 42
        assert stream.read(inspect)[1]['sourceSeq'] == 2
    assert events == ['status', 'open', 'acquire', 'device', 'lock', 'unlock', 'release',
                      'acquire', 'lock', 'unlock', 'release', 'dispose', 'close']


def test_access_discovery_and_okww_legacy_selection(service):
    rpc, events, status, _ = service
    with YomoriOkwwControl('game', lambda: None, execute=False, rpc=rpc) as okww:
        assert okww.configure_frames(status) == 'bgra8'
    status.pop('frameAccess')
    status.pop('frameFormats')
    with YomoriOkwwControl('game', lambda: None, rpc=rpc) as okww:
        assert okww.configure_frames(status) == 'png'
    with pytest.raises(RuntimeError, match='advertise'):
        frames.GpuStream('game', rpc=rpc).read(lambda _: 0)
    assert events == ['status']
    status['tokenRequired'] = True
    with frames.GpuStream('game', rpc=rpc) as stream:
        assert stream.read(lambda _: 1)[0] == 1


@pytest.mark.parametrize('update, expected', [
    ({'frameAccess': 'bearer', 'tokenRequired': True}, 'bgra8'),
    ({'frameAccess': 'loopback', 'tokenRequired': True}, 'png'),
    ({'frameAccess': 'bearer'}, 'png'), ({'tokenRequired': 0}, 'png'),
    ({'frameFormats': ['d3d11']}, 'png'), ({'frameFormats': 'bgra8'}, 'png'),
    ({'frameProtocol': 'unknown'}, 'png'), ({'frameAccess': 'unknown'}, 'png'),
])
def test_okww_requires_explicit_matching_bgra_access(service, update, expected):
    rpc, events, status, _ = service
    with YomoriOkwwControl('game', lambda: None, execute=True, rpc=rpc) as control:
        assert control.configure_frames({**status, **update}) == expected
    assert events == []


def test_okww_loopback_never_opens_remote_stream(service):
    rpc, events, status, _ = service
    with (YomoriOkwwControl('game', lambda: None, url='http://remote/mcp/', rpc=rpc) as control,
          pytest.raises(ValueError, match='local')):
        control.configure_frames(status)
    assert events == []


@pytest.mark.parametrize('update', [{'frameAccess': 'bearer'}, {'frameFormats': ['bgra8']},
                                    {'frameProtocol': 'unknown'}, {'tokenRequired': 0}])
def test_bad_discovery_never_opens_a_slot(service, update):
    rpc, events, status, _ = service
    status.update(update)
    with pytest.raises(RuntimeError, match='advertise'):
        frames.GpuStream('game', rpc=rpc).read(lambda _: 0)
    assert events == ['status']


@pytest.mark.parametrize('action,update', [
    ('open', {'forInput': True}), ('open', {'width': True}), ('open', {'channelId': 'other'}),
    ('open', {'adapterLuid': '0'}), ('acquire', {'adapterLuid': '124'}),
    ('acquire', {'acquireKey': True}), ('acquire', {'releaseKey': 1}), ('acquire', {'length': 4}),
    ('acquire', {'capturedAtMs': 1}), ('acquire', {'format': 'bgra8'}),
    ('acquire', {'slotGeneration': 'f' * 32}), ('acquire', {'sourceSeq': 0}),
    ('release', {'frameSeq': True}), ('release', {'windowBinding': 'unexpected'}),
])
def test_bad_texture_never_retries_or_switches_source(service, action, update):
    rpc, events, _, changes = service
    changes[action] = update
    stream = frames.GpuStream('game', rpc=rpc)
    with pytest.raises(RuntimeError):
        stream.read(lambda _: 1)
    with pytest.raises(RuntimeError, match='closed'):
        stream.read(lambda _: 2)
    assert events[-1] == 'close' and events.count('open') == 1
    if action != 'release':
        assert 'device' not in events


def test_window_cannot_change_midstream(service):
    rpc, events, _, changes = service
    with frames.GpuStream('game', process_exe='demo.exe', rpc=rpc) as stream:
        stream.read(lambda _: 1)
        changes['release'] = {'windowBinding': 'changed'}
        with pytest.raises(RuntimeError, match='different'):
            stream.read(lambda _: 2)
    assert events[-2:] == ['dispose', 'close']


def test_callback_failure_does_not_ack(service):
    rpc, events, _, _ = service
    with pytest.raises(ZeroDivisionError):
        frames.GpuStream('game', rpc=rpc).read(lambda _: 1 / 0)
    assert events[-3:] == ['unlock', 'dispose', 'close'] and 'release' not in events


@pytest.mark.parametrize('url', ['http://example.org/mcp/', 'http://localhost@remote/',
                                 'http://127.0.0.1/mcp/?token=a'])
def test_nonlocal_or_ambiguous_endpoint(url):
    with pytest.raises(ValueError):
        frames.GpuStream('game', url=url)


def test_native_view_expires_and_nonzero_wait_is_not_success():
    with pytest.raises(RuntimeError, match='AcquireSync'):
        d3d11._check(258, 'AcquireSync')
    view = d3d11.BorrowedTexture(type('Stub', (), {'size': (1, 1), '_owner': None})())
    with pytest.raises(RuntimeError, match='borrowed'):
        view.read_bgra(0, 0, 1, 1)
