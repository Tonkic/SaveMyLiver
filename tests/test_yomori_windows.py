import importlib.util
from pathlib import Path
from types import SimpleNamespace

import pytest

from savemyliver.backends.yomori.frames import GpuStream, WindowStream
from savemyliver.backends.yomori.stream import BufferedWindowStream
from savemyliver.backends.yomori.windows import Windows

spec = importlib.util.spec_from_file_location('window_check', Path(__file__).parents[1] / 'benchmarks/yomori/windows.py')
check = importlib.util.module_from_spec(spec)
spec.loader.exec_module(check)
REF = 'a' * 32


def test_default_list_redacted(monkeypatch):
    calls = []
    client = Windows('a', 'demo.exe')
    row = {'width': 30, 'height': 40, 'minimized': False, 'foreground': True}

    def rpc(name, args, **kwargs):
        calls.append(name)
        return {'structuredContent': {'windows': [dict(row, visible=True, window_ref=REF)]}}

    client.rpc = rpc
    monkeypatch.setattr(check, 'Windows', lambda *a, **kw: client)
    assert check.run(SimpleNamespace(channel='a', exe='demo.exe', port=23100, action='list')) == [row]
    assert calls == ['yomori_windows_list']
    with pytest.raises(ValueError):
        check.choose([row, row], [30, 40])


@pytest.mark.parametrize('fields', [{'access': 'control'}, {'window_ref': REF},
                                    {'access': 'observe', 'window_ref': 'bad'}])
def test_observer_is_not_control(fields):
    with pytest.raises(ValueError):
        BufferedWindowStream('a', 'demo.exe', 7, **fields)
    with pytest.raises(ValueError):
        GpuStream('a', process_exe='demo.exe', adapter_luid=7, **fields)


def test_v2_selector_and_adapter_pinning():
    reader = BufferedWindowStream('a', 'demo.exe', 7, access='observe', window_ref=REF)
    assert reader._window['window_ref'] == REF and reader._window['access'] == 'observe'

    def rpc(name, args, **kwargs):
        assert name == 'yomori_window_frames_open'
        assert args == dict(reader._window, format='bgra8', access='control')
        return {'structuredContent': {'stream': REF, 'sessionGeneration': REF, 'adapterLuid': '8', 'channelId': 'a',
                                          'width': 20, 'height': 30, 'scope': 'window', 'format': 'bgra8', 'forInput': True}}

    stream = WindowStream(rpc, 'http://127.0.0.1:23100/mcp/', 'a', 'demo.exe', None, control=True,
                          adapter_luid=7, access='control', window_ref=REF)
    with pytest.raises(RuntimeError, match='negotiation'):
        stream._open()


@pytest.mark.parametrize('method,point,ticket', [('restore', (1, 2), None), ('pointer', None, REF),
                                                ('pointer', (False, 1), REF), ('pointer', (1, 2), None)])
def test_no_implicit_activation(method, point, ticket):
    client = Windows('a', 'demo.exe')
    client.rpc = lambda *a, **kw: pytest.fail('unexpected dispatch')
    with pytest.raises(ValueError):
        client.activate(method, point=point, ticket=ticket)
    with pytest.raises(ValueError):
        client.screenshot(7, lease='not-allowed')


def test_uncertain_click_never_retried():
    client = Windows('a', 'demo.exe')
    calls = []

    def rpc(name, args, **kwargs):
        calls.append(name)
        return {'structuredContent': {'status': 'pointer', 'released': False}}

    client.rpc = rpc
    with pytest.raises(RuntimeError, match='uncertain'):
        client.activate('pointer', ref=REF, ticket=REF, point=(1, 2))
    assert calls == ['yomori_window_activate']
