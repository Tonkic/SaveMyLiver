from types import SimpleNamespace

import pytest
from PIL import Image

from savemyliver.backends.rustdesk.dualpc_capture import DualPcCaptureChannel


def control():
    return SimpleNamespace(
        adapter=SimpleNamespace(read_only=True, actual_session='session-a'),
        connected=True, peer_id='peer', expected_size=(2, 1), frame_generation=1,
        wait_for_new_frame=lambda generation: True,
        capture_image=lambda: (Image.new('RGB', (2, 1), (1, 2, 3)), 0),
    )


def test_frame_layout_and_read_only_dispatch():
    channel = DualPcCaptureChannel(control(), 'peer')
    meta, data = channel.frame()
    assert meta['stride'] == 6 and data == bytes((3, 2, 1)) * 2
    assert channel.request('state')['armed'] is False
    with pytest.raises(RuntimeError):
        channel.request('key', down=True)


def test_peer_and_session_pinned():
    c = control()
    with pytest.raises(RuntimeError):
        DualPcCaptureChannel(c, 'other')
    channel = DualPcCaptureChannel(c, 'peer')
    c.adapter.actual_session = 'session-b'
    with pytest.raises(RuntimeError):
        channel.frame()
