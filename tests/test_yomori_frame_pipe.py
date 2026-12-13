import time

import pytest

from savemyliver.backends.yomori import stream


@pytest.fixture
def fake(monkeypatch):
    meta = {'protocol': 'window_pipe_v1', 'channelId': 'one', 'sessionGeneration': 'f'*32,
            'adapterLuid': '-9', 'width': 320, 'height': 180, 'stream': '1'*32, 'format': 'd3d11',
            'forInput': False, 'secret': 'A'*64, 'serverPid': 10, 'serverStarted': '100',
            'pipe': 'YomoriFrames_' + 'e'*32}
    events = []
    queue = [b'a'*32 + b'b'*32]

    def rpc(name, args, *, url):
        assert url == 'http://127.0.0.1:23100/mcp/' and name == 'yomori_frame_stream'
        events.append(args['action'])
        if args['action'] == 'open':
            assert args['window'] == {'channel_id': 'one', 'adapter_luid': '-9', 'process_exe': 'test.exe'}
            return {'structuredContent': meta}
        return {'structuredContent': {'stream': args['stream'], 'closed': True}}

    class Pipe:
        def __init__(self, _meta, stack):
            stack.callback(events.append, 'disconnected')

        def transfer(self, arg):
            if isinstance(arg, int):
                return queue.pop(0)
            events.append(arg)

    class Slot:
        def __init__(self, luid, name, width, height):
            assert (luid, width, height) == (-9, 320, 180)
            assert isinstance(name, tuple) and len(name) == 2
            self.names = name

        def consume(self, callback, timeout, *, index):
            return callback(self.names[index][-1])

        def close(self):
            events.append('released')

    monkeypatch.setattr(stream, 'local_frame_rpc', lambda: rpc)
    monkeypatch.setattr(stream, 'TextureReader', Slot)
    monkeypatch.setattr(stream, '_Pipe', Pipe)
    return stream.BufferedWindowStream('one', 'test.exe', -9), events, queue, meta


def ticket(index, version, seq, delta=0):
    return stream._FRAME.pack(index, version, seq, time.time_ns() // 1_000_000 + delta)


def test_buffered_pipe_no_per_frame_rpc(fake):
    reader, events, queue, _ = fake
    a, b = ticket(0, 1, 30), ticket(1, 4, 80)
    queue.extend([a, b'\1', b, b'\1'])
    with reader:
        assert reader.read(str)[0] == 'a'
        assert reader.read(str)[0] == 'b'
    assert events == ['open', b'\1', a, b'\1', b, 'released', 'disconnected', 'close']
    with pytest.raises(RuntimeError):
        reader.__enter__()


@pytest.mark.parametrize(('field', 'value'), [('forInput', True), ('channelId', 'two'),
    ('adapterLuid', '9'), ('protocol', 'other'), ('pipe', r'\\remote\pipe\x'), ('secret', 'abc'),
    ('serverPid', 0), ('width', 99999), ('sessionGeneration', 'old')])
def test_invalid_handshake_closes(fake, field, value):
    reader, events, _, meta = fake
    meta[field] = value
    with pytest.raises(RuntimeError):
        reader.__enter__()
    assert events == ['open', 'close']


@pytest.mark.parametrize('bad', [(0, 1, 32), (0, 2, 30), (2, 2, 31), (1, 2, 33, -5000), (1, 2, 33, 60000)])
def test_invalid_ticket_does_not_reach_consumer(fake, bad):
    reader, events, queue, _ = fake
    queue.extend([ticket(0, 1, 30), b'\1', ticket(*bad)])
    with reader:
        reader.read(str)
        with pytest.raises(RuntimeError, match='ticket'):
            reader.read(lambda _: pytest.fail('bad frame'))
    assert events.count('close') == 1


def test_missing_ack_invalidates_result(fake):
    reader, events, queue, _ = fake
    queue.extend([ticket(0, 1, 30), b'\0'])
    with reader, pytest.raises(RuntimeError, match='unconfirmed'):
        reader.read(str)
    assert events[-1] == 'close'


def test_region_batch_deduplicates_only_this_frame(fake, monkeypatch):
    reader, events, queue, _ = fake
    calls = []

    class Frame:
        def read_bgra(self, *rect):
            calls.append(rect)
            return bytes([len(calls)]) * (4 * rect[2] * rect[3])

    monkeypatch.setattr(stream.TextureReader, 'consume', lambda self, cb, timeout, *, index: cb(Frame()))
    queue.extend([ticket(0, 1, 30), b'\1', ticket(1, 2, 32), b'\1', ticket(0, 3, 33), b'\0'])
    a, b = (0, 0, 1, 1), (318, 179, 2, 1)
    with reader:
        pixels, stamp = reader.read_regions([a, b, list(a)])
        assert stamp['sourceSize'] == (320, 180) and stamp['sourceSeq'] == 30
        assert pixels == {a: b'\1' * 4, b: b'\2' * 8}
        assert reader.read_regions([a])[0][a] == b'\3' * 4
        with pytest.raises(RuntimeError, match='unconfirmed'):
            reader.read_regions([b])
    assert calls == [a, b, a, b] and events.count('close') == 1


@pytest.mark.parametrize('regions', [[], [(0, 0, True, 1)], [(0, 0, 1, 1), (320, 0, 1, 1)],
    [(0, 0, 320, 180), (1, 1, 1, 1)], [(0, 0, 1, 1)] * 65, [(0, 0, 1)]])
def test_region_batch_rejected_before_borrow(fake, regions):
    reader, events, _, _ = fake
    with reader, pytest.raises(ValueError):
        reader.read_regions(regions)
    assert b'\1' not in events


def test_pipe_uses_precise_windows_time_when_standard_clock_lags(fake, monkeypatch):
    if not hasattr(stream.ct, 'WinDLL'):
        pytest.skip('Windows FILETIME')
    reader, _, queue, _ = fake
    stamp = time.time_ns() // 1_000_000
    queue.extend([stream._FRAME.pack(0, 1, 1, stamp), b'\1'])
    monkeypatch.setattr(time, 'time_ns', lambda: (stamp - 1) * 1_000_000)
    with reader:
        assert reader.read(lambda _: 42)[0] == 42


@pytest.mark.parametrize(('before', 'after'), [(999, 1000), (1000, 999), (1000, 6000)])
def test_ticket_time_bounds_before_and_after_ack(fake, monkeypatch, before, after):
    reader, events, queue, _ = fake
    times = iter((before, after))
    monkeypatch.setattr(stream, 'frame_utc_ms', lambda: next(times))
    frame = stream._FRAME.pack(1, 1, 1, 1000)
    queue.extend([frame, b'\1'])
    with reader, pytest.raises(RuntimeError, match='ticket' if before < 1000 else 'unconfirmed'):
        reader.read(str)
    assert (frame in events) == (before >= 1000)


def test_two_textures_use_one_device_and_separate_mutexes(monkeypatch):
    from savemyliver.backends.yomori import d3d11

    calls = []
    ptr = d3d11.ct.c_void_p

    def device(stack, luid):
        calls.append(('device', luid))
        return ptr(1), ptr(2)

    def method(obj, index, *_):
        def invoke(handle, *args):
            if index == 49:
                args[-1]._obj.value = {'a': 10, 'b': 20}[args[0]]
            elif index == 10:
                args[0][:8] = [320, 180, 1, 1, 87, 1, 0, 0]
            elif index in (8, 9):
                calls.append((index, handle.value))
            return 0
        return invoke

    monkeypatch.setattr(d3d11, '_device', device)
    monkeypatch.setattr(d3d11, '_method', method)
    monkeypatch.setattr(d3d11, '_query', lambda stack, obj, iid: ptr(obj.value + 1))
    reader = d3d11.TextureReader(1, ('a', 'b'), 320, 180)
    with pytest.raises(ValueError):
        reader.consume(str, 50, index=-1)
    assert reader.consume(lambda f: f.native, 50, index=1) == (1, 2, 20)
    assert reader.consume(lambda f: f.native, 50) == (1, 2, 10)
    assert calls == [('device', 1), (8, 21), (9, 21), (8, 11), (9, 11)]
    reader.close()
    with pytest.raises(RuntimeError, match='closed'):
        reader.consume(str, 50)
