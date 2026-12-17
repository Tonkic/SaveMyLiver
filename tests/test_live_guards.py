"""Regression coverage for the restored preview and connection guards, without game input."""

import asyncio
import io
import json

import pytest
from PIL import Image

from savemyliver.execution.live_guard import check_preview
from savemyliver.interfaces import game_mcp


@pytest.mark.parametrize("action", ["drag", "double_click", "wheel", "click"])
def test_roi_restricts_pointer_and_drag_end(action):
    with pytest.raises(ValueError, match="outside reviewed preview"):
        check_preview((10, 10, 20, 20), action, 15 if action == 'drag' else 30, 15, 30, 15)
    check_preview((10, 10, 20, 20), action, 10, 10, 29, 29)


@pytest.mark.parametrize("field", ["connectionGeneration", "windowId", "windowRef"])
def test_recheck_single_step_binding(tmp_path, monkeypatch, field):
    stream = io.BytesIO()
    Image.new("RGB", (160, 120)).save(stream, "PNG")
    meta = {"channelId": "A", field: 1}
    calls = []

    def rpc(name, args, **kwargs):
        calls.append(name)
        return {"structuredContent": {"queue": {"isRunning": False}}}

    monkeypatch.setattr(game_mcp, "call_mcp", rpc)
    monkeypatch.setattr(game_mcp, "observe_channel", lambda *a, **k: (stream.getvalue(), meta.copy()))
    server = game_mcp.create_server(tmp_path)

    async def run():
        reply = await server.call_tool("game_observe", {"target": "A"})
        data = reply[1] if isinstance(reply, tuple) else json.loads(reply[0].text)
        meta[field] = 2
        with pytest.raises(Exception, match="connection changed"):
            await server.call_tool("game_act", {"frame_id": data["frame_id"], "action": "key", "key": "Esc"})

    asyncio.run(run())
    assert "yomori_input" not in calls


def test_queue_that_starts_during_identity_recapture_cannot_receive_input(tmp_path, monkeypatch):
    stream = io.BytesIO()
    Image.new("RGB", (160, 120)).save(stream, "PNG")
    calls = []

    def capture(*args, **kwargs):
        calls.append("capture")
        return stream.getvalue(), {"channelId": "A", "connectionGeneration": 1}

    def rpc(name, args, **kwargs):
        calls.append(name)
        return {"structuredContent": {"queue": {"isRunning": calls.count("capture") >= 2}}}

    monkeypatch.setattr(game_mcp, "call_mcp", rpc)
    monkeypatch.setattr(game_mcp, "observe_channel", capture)
    server = game_mcp.create_server(tmp_path)

    async def run():
        reply = await server.call_tool("game_observe", {"target": "A"})
        data = reply[1] if isinstance(reply, tuple) else json.loads(reply[0].text)
        with pytest.raises(Exception, match="queue"):
            await server.call_tool("game_act", {"frame_id": data["frame_id"], "action": "key", "key": "Esc"})

    asyncio.run(run())
    assert calls.count("capture") == 2
    assert "yomori_input" not in calls
