import base64
import io
import json
from pathlib import Path
from runpy import run_path

import pytest
from PIL import Image

from savemyliver.backends.yomori import observe


@pytest.fixture
def probe():
    return run_path(str(Path(__file__).resolve().parents[1] / 'tools/okww_yomori_probe.py'))


def image_bytes(size, fmt='PNG'):
    buffer = io.BytesIO()
    Image.new('RGB', size, (1, 2, 3)).save(buffer, format=fmt)
    return buffer.getvalue()


@pytest.mark.parametrize('case', ['ok', 'wrong_channel', 'changed_status', 'stale', 'invalid_seq'])
def test_live_uses_only_read_calls(probe, monkeypatch, case):
    raw = image_bytes(probe['SIZE'])
    endpoint = 'http://127.0.0.1:12345/mcp/'
    monkeypatch.setattr(probe['time'], 'time_ns', lambda: 10_000_000_000)
    row = {'id': 'a', 'name': 'Game', 'user': 'Player', 'state': 'Connected',
           'mcpReady': True, 'width': 1920, 'height': 1080, 'clientMode': 'direct_gpu'}
    meta = {'channelId': 'a', 'state': 'Connected', 'width': 1920, 'height': 1080,
            'clientMode': 'direct_gpu', 'capturedAtMs': 9950, 'frameSeq': 123}
    if case == 'wrong_channel':
        meta['channelId'] = 'b'
    elif case == 'stale':
        meta['capturedAtMs'] = 0
    elif case == 'invalid_seq':
        meta['frameSeq'] = True
    names = []

    def rpc(name, args, *, url):
        assert url == endpoint
        names.append(name)
        if name == 'yomori_status':
            assert args == {'channel': 'a', 'log_lines': 0}
            after = len(names) > 1 and case == 'changed_status'
            return {'structuredContent': {'channels': [dict(row, user='Other') if after else row]}}
        assert name == 'yomori_screenshot' and args == {'channel': 'a'}
        return {'content': [{'type': 'image', 'mimeType': 'image/png',
                             'data': base64.b64encode(raw).decode()},
                            {'type': 'text', 'text': json.dumps(meta)}]}

    monkeypatch.setattr(observe, 'call_mcp', rpc)
    if case == 'ok':
        data, report = probe['capture_live']('a', endpoint)
        assert data == raw
        assert report == {'source': 'yomori_channel', 'channel_id': 'a',
                          'frame_seq': 123, 'age_ms_at_capture': 50}
    else:
        with pytest.raises(RuntimeError, match='channel|stale'):
            probe['capture_live']('a', endpoint)
    assert names == ['yomori_status', 'yomori_screenshot', 'yomori_status']


@pytest.mark.parametrize('mode', ['embedded', None])
def test_probe_rejects_non_gpu_before_screenshot(probe, monkeypatch, mode):
    def rpc(name, args, *, url):
        assert name == 'yomori_status'
        row = {'id': 'a', 'state': 'Connected', 'mcpReady': True,
               'width': 1920, 'height': 1080, 'clientMode': mode}
        return {'structuredContent': {'channels': [row]}}

    monkeypatch.setattr(observe, 'call_mcp', rpc)
    with pytest.raises(RuntimeError, match='direct_gpu'):
        probe['capture_live']('a', 'http://127.0.0.1:12345/mcp/')


def test_decode_requires_full_native_png(probe):
    assert probe['decode_frame'](image_bytes(probe['SIZE'])).getpixel((25, 25)) == (1, 2, 3)
    for raw in (image_bytes((800, 600)), image_bytes(probe['SIZE'], 'JPEG')):
        with pytest.raises(ValueError, match='1920×1080 PNG'):
            probe['decode_frame'](raw)


def test_offline_matches_cannot_authorize_input(probe, monkeypatch, tmp_path, capsys):
    frame = tmp_path / 'frame.png'
    frame.write_bytes(image_bytes(probe['SIZE']))
    namespace = probe['main'].__globals__
    monkeypatch.setitem(namespace, 'run_matcher', lambda *args: {
        'party_template_hits': list(probe['PARTY_LABELS']), 'active_team_world': True,
    })
    monkeypatch.setitem(namespace, 'capture_live', lambda *args: pytest.fail('network access'))
    assert probe['main'](['--png', str(frame)]) == 0
    assert json.loads(capsys.readouterr().out) == {
        'source': 'offline_png', 'size': [1920, 1080],
        'party_template_hits': list(probe['PARTY_LABELS']),
        'active_team_world': True,
        'window_identity_verified': False, 'input_enabled': False,
    }


def test_empty_box_lists_are_not_party_hits(probe):
    class Features:
        def find_one_feature(self, frame, label, **kwargs):
            return [object()] if frame and label == 'char_2_text' else []

    assert probe['party_template_hits'](Features(), False) == []
    assert probe['party_template_hits'](Features(), True) == ['char_2_text']


def test_read_only_party_frame_adapts_upstream_box_results(probe):
    from types import SimpleNamespace

    frame = SimpleNamespace(shape=(1080, 1920, 3))
    box_a, box_b = SimpleNamespace(confidence=.8), SimpleNamespace(confidence=.9)

    def find_feature(image, label, *, limit):
        assert image is frame and limit == 1
        return [box_a, box_b] if label == 'hit' else []

    snapshot = probe['ReadOnlyPartyFrame'](
        SimpleNamespace(find_feature=find_feature), frame,
        lambda self: self.find_one('hit') is box_b and self.find_one('miss') is None,
    )
    assert snapshot.in_team() is True
    assert (snapshot.width_of_screen(.5), snapshot.height_of_screen(.5)) == (960, 540)
    assert not hasattr(snapshot, 'interaction')
