import json
import runpy
import struct
import time
from contextlib import contextmanager
from pathlib import Path

import pytest

from savemyliver.backends.yomori import frames

ROOT = Path(__file__).resolve().parents[1] / 'benchmarks/yomori'
transport = runpy.run_path(str(ROOT / 'transport.py'))


@pytest.mark.parametrize('masked', [False, True])
def test_matching_checks_location_and_competing_peak(masked):
    pytest.importorskip("cv2")
    vision = runpy.run_path(str(ROOT / 'vision.py'))
    fixture = vision['fixture'](160, 90, 3, 32, 4)
    result = vision['measure'](fixture, 'cpu', masked, 2, 1)
    assert result['min_best'] > .999 and result['max_second'] < .95
    assert len(result['p50_p95_p99_ms']) == 3
    fixture[0][0][50:82, 4:36] = fixture[1][0]
    with pytest.raises(ValueError, match='ambiguous'):
        vision['measure'](fixture, 'cpu', masked, 2, 1)


@pytest.mark.parametrize('mode', transport['MODES'])
@pytest.mark.parametrize('failure', [None, 'busy', 'acquire', 'release', 'close', 'expired',
                                     'generation', 'size', 'both', 'bad_ack', 'duplicate', 'binding'])
def test_read_benchmark_only_counts_confirmed_frames(monkeypatch, failure, mode):
    cpu = mode == 'bgra8'
    events = []
    meta = {'stream': 'a'*32, 'sessionGeneration': 'b'*32, 'channelId': 'demo', 'format': 'd3d11',
            'adapterLuid': '17', 'width': 1920, 'height': 1080, 'scope': 'window', 'forInput': False}
    if cpu:
        meta['format'] = 'bgra8'

    @contextmanager
    def mapping(name, length):
        assert cpu and length == 1920*1080*4 + 16
        view = bytearray(length)
        for offset in (0, length - 8):
            struct.pack_into('<q', view, offset, meta['sourceSeq'])
        yield view

    class Texture:
        size = (1920, 1080)

        def __init__(self, *args):
            pass

        def consume(self, callback, timeout):
            return callback(self)

        def read_bgra(self, *rect):
            assert mode != 'borrow'
            assert rect == (transport['ROI'] if mode == 'roi' else (0, 0, 1920, 1080))
            return bytes(rect[2]*rect[3]*4)

        def close(self):
            events.append('dispose')

    def rpc(name, args, **kw):
        if name == 'yomori_status':
            return {'structuredContent': {
                'frameProtocol': 'direct_gpu_v1', 'frameAccess': 'loopback', 'tokenRequired': False,
                'frameFormats': [meta['format']], 'queue': {'isRunning': failure == 'busy'},
                'channels': [{'id': 'demo', 'state': 'Connected', 'clientMode': 'direct_gpu',
                              'mcpReady': True, 'agentOnline': True}]}}
        assert name == 'yomori_frames'
        action = args['action']
        events.append(action)
        if action == failure or (failure == 'both' and action in ('release', 'close')):
            raise TimeoutError('private-error-text')
        if action == 'open':
            assert args['scope'] == 'window' and args['for_input'] is False
            assert args['format'] == meta['format']
            if failure == 'size':
                meta['width'] -= 1
        elif action == 'acquire':
            meta.update(sourceSeq=args['after_seq'] + 1, capturedAtMs=time.time_ns() // 10**6,
                        resource='Local\\YomoriRead_'+'c'*32, slotGeneration=meta['stream'],
                        length=0, stride=0, acquireKey=1, releaseKey=0)
            if cpu:
                meta.update(length=1920*1080*4+16, stride=1920*4, acquireKey=None, releaseKey=None)
            if failure == 'expired':
                meta['capturedAtMs'] -= 5000
            if failure == 'generation':
                meta['sessionGeneration'] = 'd'*32
            if failure == 'duplicate':
                meta['sourceSeq'] = 1
        elif action == 'release':
            meta.update(frameSeq=args['source_seq'], windowBinding='private-binding')
            if failure == 'binding' and args['source_seq'] > 1:
                meta['windowBinding'] = 'new-private-binding'
        else:
            assert action == 'close'
            meta.update(closed=failure != 'bad_ack')
        return {'structuredContent': meta.copy()}

    monkeypatch.setattr(frames, 'TextureReader', Texture)
    monkeypatch.setattr(frames, '_open_view', mapping)
    report = transport['run']('demo', 'sample.exe', mode, 2, 1, rpc=rpc)
    assert 'private' not in json.dumps(report) and 'YomoriRead' not in json.dumps(report)
    if failure == 'busy':
        assert events == [] and report['status'] == 'failed'
    elif failure:
        assert report['fps'] is None and events.count('close') == 1
        assert report['closed'] is (failure not in ('close', 'both', 'bad_ack'))
        if failure in ('close', 'both', 'bad_ack'):
            assert report['close_error'] in ('TimeoutError', 'InvalidReceipt')
        if failure not in ('close', 'bad_ack'):
            expected = {'both': 'release', 'size': 'open', 'binding': 'release',
                        'acquire': 'acquire', 'release': 'release'}
            assert report['failed_stage'] == expected.get(failure, 'validate_or_consume')
            assert report['confirmed'] == 0
            assert events.count('acquire') == {'size': 0, 'duplicate': 2, 'binding': 2}.get(failure, 1)
    else:
        assert report['fps'] > 0 and report['confirmed'] == 2 and report['closed']
        assert events.count('release') == 3
        assert report['client_pixel_bytes'] == {'roi': 320*180*4, 'full': 1920*1080*4,
                                                'borrow': 0, 'bgra8': 1920*1080*3}[mode]
        assert report['readback_bytes'] == (1920*1080*4 if cpu else report['client_pixel_bytes'])
        assert report['open_rpc_ms'] >= 0 and report['close_rpc_ms'] >= 0


@pytest.mark.parametrize('exe', ['', '../a.exe', 'a.*', 'x.png'])
def test_never_uses_channel_as_window_fallback(exe):
    with pytest.raises(ValueError):
        transport['run']('demo', exe, 'borrow', rpc=lambda *_: pytest.fail('unexpected RPC'))


def test_timed_transport_counts_only_completed_windows(monkeypatch):
    from types import SimpleNamespace

    now = 0
    clock = SimpleNamespace(perf_counter_ns=lambda: now, time_ns=time.time_ns)
    run = transport['run']
    monkeypatch.setitem(run.__globals__, 'time', clock)

    class Reader:
        format = 'd3d11'

        def __init__(self, *args, rpc, **kwargs):
            self.rpc = rpc

        def read(self, callback):
            nonlocal now
            for action in ('acquire', 'release'):
                self.rpc('yomori_frames', {'action': action}, url='')
            now += 2_000_000_000
            return 0, {'capturedAtMs': time.time_ns() // 10**6}

        def close(self):
            self.rpc('yomori_frames', {'action': 'close', 'stream': 'mock'}, url='')

    def rpc(name, args, **kwargs):
        return {'structuredContent': {
            'frameProtocol': 'direct_gpu_v1', 'frameAccess': 'loopback', 'tokenRequired': False,
            'frameFormats': ['d3d11'], 'queue': {'isRunning': False}, 'stream': 'mock', 'closed': True,
            'channels': [{'id': 'demo', 'state': 'Connected', 'clientMode': 'direct_gpu',
                          'mcpReady': True, 'agentOnline': True}]}}

    monkeypatch.setitem(run.__globals__, 'GpuStream', Reader)
    report = run('demo', 'sample.exe', 'borrow', seconds=21, rpc=rpc)
    assert report['confirmed_per_10s'] == [5, 5] and report['confirmed'] == 11
    assert report['max_gap_ms'] == 2000 and report['fps'] == .5
    assert report['elapsed_s'] == 22 and now == 52_000_000_000
    with pytest.raises(ValueError):
        run('demo', 'sample.exe', 'borrow', seconds=60, warmup=30, rpc=rpc)
