from __future__ import annotations

import base64
import io
import json
from pathlib import Path

import pytest
from PIL import Image

from savemyliver.backends.yomori.observe import (
    CropRegion,
    build_focus_images,
    call_mcp,
    capture_and_save,
    connect_channel,
    disconnect_channel,
    send_input,
    stop_control,
)


def test_crop_region_must_fit_source_image() -> None:
    region = CropRegion(x=990, y=155, width=860, height=860)
    region.validate((1920, 1080))

    with pytest.raises(ValueError, match="outside source image"):
        CropRegion(x=1500, y=155, width=860, height=860).validate((1920, 1080))


def test_focus_images_preserve_native_crop_and_report_scaled_dimensions(tmp_path: Path) -> None:
    source = Image.new("RGB", (1920, 1080), "black")
    for x in range(100, 300):
        for y in range(100, 300):
            source.putpixel((x, y), (255, 180, 20))

    region = CropRegion(x=100, y=100, width=200, height=200)
    native, scaled = build_focus_images(source, region, scale=2)

    assert native.size == (200, 200)
    assert scaled.size == (400, 400)
    assert native.getpixel((50, 50)) == (255, 180, 20)
    assert scaled.getpixel((100, 100)) == (255, 180, 20)

    native.save(tmp_path / "focus.png")
    scaled.save(tmp_path / "focus-2x.png")


def test_local_mcp_works_without_token_and_uses_bearer_when_configured(monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.delenv("YOMORI_MCP_TOKEN", raising=False)
    seen_headers: list[dict[str, str]] = []

    def open_local(request, *, timeout):
        assert request.full_url == "http://127.0.0.1:23100/mcp/"
        seen_headers.append({k.casefold(): v for k, v in request.header_items()})
        return io.BytesIO(b'{"result":{"structuredContent":{"ok":true}}}')

    from savemyliver.backends.yomori import observe as client

    monkeypatch.setattr(client._LOCAL_MCP_OPENER, "open", open_local)
    assert call_mcp("yomori_input", {"action": "key", "key": "Esc"}) == {"structuredContent": {"ok": True}}
    assert "authorization" not in seen_headers[-1]

    monkeypatch.setenv("YOMORI_MCP_TOKEN", "secret-token")
    assert call_mcp("yomori_input", {"action": "key", "key": "Esc"}) == {"structuredContent": {"ok": True}}
    assert seen_headers[-1]["authorization"] == "Bearer secret-token"


def test_stateless_mcp_helpers_forward_clean_arguments(monkeypatch: pytest.MonkeyPatch) -> None:
    from savemyliver.backends.yomori import observe as client

    calls: list[tuple[str, dict[str, object]]] = []

    def fake_rpc(name: str, args: dict[str, object], **_kwargs) -> dict[str, object]:
        calls.append((name, dict(args)))
        return {"structuredContent": {"ok": True, "name": name}}

    monkeypatch.setattr(client, "call_mcp", fake_rpc)

    assert connect_channel("ChannelA") == {"ok": True, "name": "yomori_connect"}
    assert disconnect_channel("ChannelA") == {"ok": True, "name": "yomori_connect"}
    assert send_input("ChannelA", "click", x=960, y=540, button="left") == {"ok": True, "name": "yomori_input"}
    assert send_input("ChannelA", "key", key="Esc", end_x=None) == {"ok": True, "name": "yomori_input"}
    assert stop_control("ChannelA", stop_queue=True) == {"ok": True, "name": "yomori_stop"}

    assert calls == [
        ("yomori_connect", {"channel": "ChannelA"}),
        ("yomori_connect", {"channel": "ChannelA", "disconnect": True}),
        ("yomori_input", {"channel": "ChannelA", "action": "click", "x": 960, "y": 540, "button": "left"}),
        ("yomori_input", {"channel": "ChannelA", "action": "key", "key": "Esc"}),
        ("yomori_stop", {"channel": "ChannelA", "stop_queue": True}),
    ]


def test_capture_and_save_matches_channel_name_or_id(monkeypatch: pytest.MonkeyPatch, tmp_path: Path) -> None:
    from savemyliver.backends.yomori import observe as client

    buf = io.BytesIO()
    Image.new("RGB", (64, 48), (12, 34, 56)).save(buf, format="PNG")
    encoded = base64.b64encode(buf.getvalue()).decode("ascii")
    meta = {"channelId": "aa000001", "channelName": "ChannelA", "width": 64, "height": 48, "frameSeq": 7, "capturedAtMs": 1000, "state": "Connected", "clientMode": "mstscax"}

    def fake_rpc(name: str, args: dict[str, object], **_kwargs) -> dict[str, object]:
        if name == "yomori_status":
            return {"structuredContent": {"channels": [{"id": "aa000001", "name": "ChannelA", "user": "ChannelA", "state": "Connected", "width": 64, "height": 48}]}}
        assert name == "yomori_screenshot" and args == {"channel": "aa000001"}
        return {"content": [{"type": "image", "data": encoded, "mimeType": "image/png"}, {"type": "text", "text": json.dumps(meta)}], "structuredContent": meta}

    monkeypatch.setattr(client, "call_mcp", fake_rpc)
    saved = capture_and_save("ChannelA", tmp_path, CropRegion(8, 8, 16, 16), scale=2)
    assert saved["channelId"] == "aa000001"
    assert saved["source"]["frameSeq"] == 7
    assert (tmp_path / "focus-2x.png").is_file()
