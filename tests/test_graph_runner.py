"""Tests for the declarative state-graph + Python micro-skill runner, reflections, and UID masking."""

from __future__ import annotations

import asyncio
import io
import json
from pathlib import Path

import pytest
import yaml
from PIL import Image, ImageDraw

from savemyliver.catalog.scaffold import scaffold
from savemyliver.interfaces.game_mcp import create_server
from savemyliver.knowledge.reflections import record_reflection, retrieve_reflections
from savemyliver.knowledge.ui_templates import mask_uid, save_candidate
from savemyliver.orchestration.graph_runner import run_event_graph

SIZE = (160, 120)


def _textured_icon(seed_color: tuple[int, int, int]) -> Image.Image:
    icon = Image.new("RGB", (16, 16), (15, 15, 20))
    draw = ImageDraw.Draw(icon)
    draw.rectangle((2, 2, 13, 13), outline=seed_color, width=2)
    draw.line((2, 2, 13, 13), fill=(250, 250, 250), width=2)
    return icon


def _scene_with(icon: Image.Image | None, pos: tuple[int, int] = (40, 50)) -> tuple[Image.Image, bytes]:
    canvas = Image.new("RGB", SIZE, (30, 35, 45))
    # Bright fake UID pixels in bottom-right & bottom-left corners to verify UID masking.
    draw = ImageDraw.Draw(canvas)
    draw.rectangle((140, 114, 159, 119), fill=(255, 255, 255))
    draw.rectangle((0, 115, 25, 119), fill=(255, 220, 100))
    if icon is not None:
        canvas.paste(icon, pos)
    buf = io.BytesIO()
    canvas.save(buf, format="PNG")
    return canvas, buf.getvalue()


def test_uid_mask_strips_bottom_corners_only():
    raw_img, _ = _scene_with(_textured_icon((200, 80, 40)), (40, 50))
    assert raw_img.getpixel((150, 117)) == (255, 255, 255)
    assert raw_img.getpixel((5, 117)) == (255, 220, 100)
    masked = mask_uid(raw_img)
    assert masked.getpixel((150, 117)) == (24, 24, 28)
    assert masked.getpixel((5, 117)) == (24, 24, 28)
    assert masked.getpixel((42, 52)) == raw_img.getpixel((42, 52))


def test_flickering_template_is_rejected_while_static_template_succeeds(tmp_path: Path):
    scaffold(tmp_path, "hsr", "flicker-test", "闪烁测试")
    base, _ = _scene_with(_textured_icon((80, 200, 120)), (20, 20))
    noisy = Image.new("RGB", (16, 16), (250, 10, 10))
    with pytest.raises(ValueError, match="dynamic/flickering"):
        save_candidate(tmp_path, "hsr.flicker-test", "bad_btn", base, [20, 20, 16, 16], {}, in_pack=True, second_patch=noisy)

    steady = base.crop((20, 20, 36, 36))
    meta = save_candidate(tmp_path, "hsr.flicker-test", "good_btn", base, [20, 20, 16, 16], {}, in_pack=True, second_patch=steady)
    assert meta["in_pack"] is True and meta["flicker_ratio"] == 0.0
    assert (tmp_path / "event_packs/hsr/flicker-test/templates/good_btn.png").is_file()


def test_graph_runner_executes_nodes_micro_skills_and_handoff(tmp_path: Path):
    pkg = Path(scaffold(tmp_path, "hsr", "kitchen", "欢闹厨房")["path"])
    start_icon = _textured_icon((220, 90, 50))
    board_icon = _textured_icon((50, 180, 230))
    done_icon = _textured_icon((90, 230, 100))

    s_img, s_png = _scene_with(start_icon, (30, 40))
    b_img, b_png = _scene_with(board_icon, (60, 40))
    d_img, d_png = _scene_with(done_icon, (90, 40))
    _u_img, u_png = _scene_with(None)

    save_candidate(tmp_path, "hsr.kitchen", "start_btn", s_img, [30, 40, 16, 16], {}, in_pack=True)
    save_candidate(tmp_path, "hsr.kitchen", "board_anchor", b_img, [60, 40, 16, 16], {}, in_pack=True)
    save_candidate(tmp_path, "hsr.kitchen", "done_anchor", d_img, [90, 40, 16, 16], {}, in_pack=True)

    (pkg / "skills" / "cook.py").write_text(
        "async def serve_dish(ctx):\n"
        "    if ctx.state.get('force_handoff'):\n"
        "        ctx.handoff('unexpected customer order')\n"
        "    await ctx.key('Space')\n"
        "    return 'victory'\n",
        encoding="utf-8",
    )
    graph = {
        "entry": "enter",
        "max_steps": 10,
        "stall_polls": 2,
        "step_interval_ms": 0,
        "nodes": {
            "enter": {
                "match": {"template": "start_btn", "search_xywh": [0, 0, 160, 120], "threshold": 0.9},
                "action": {"kind": "click_match"},
                "next": ["cook"],
            },
            "cook": {
                "match": {"template": "board_anchor", "search_xywh": [0, 0, 160, 120], "threshold": 0.9},
                "action": {"kind": "skill", "call": "skills/cook.py:serve_dish"},
                "next": ["victory"],
            },
            "victory": {
                "match": {"template": "done_anchor", "search_xywh": [0, 0, 160, 120], "threshold": 0.9},
                "action": {"kind": "none"},
                "terminal": True,
            },
        },
    }
    (pkg / "graph.yaml").write_text(yaml.safe_dump(graph, sort_keys=False), encoding="utf-8")

    # 1) Happy path: enter -> click_match -> cook (Python micro-skill presses Space) -> victory!
    frames_seq = [(s_img, s_png), (b_img, b_png), (d_img, d_png), (d_img, d_png)]
    actions: list[tuple[str, dict]] = []

    async def capture_ok():
        return frames_seq.pop(0) if len(frames_seq) > 1 else frames_seq[0]

    async def act_ok(kind: str, **kw):
        actions.append((kind, kw))
        return {"ok": True}

    res, final_img, _ = asyncio.run(run_event_graph(tmp_path, "hsr.kitchen", capture_ok, act_ok))
    assert res["status"] == "completed" and res["terminal_node"] == "victory"
    assert actions == [
        ("click", {"x": 38, "y": 48, "button": "left", "hold_ms": 0}),
        ("key", {"key": "Space", "hold_ms": 0}),
    ]
    assert final_img.size == SIZE

    # 2) Unknown popup after 'enter' triggers clean handoff + recalls relevant reflection via MCP!
    record_reflection(tmp_path, "hsr.kitchen", "未满编弹窗", "队伍少于4人时点击进入后会弹出确认框，按 Enter 即可跳过", kind="popup", node="enter")
    stuck_frames = [s_png, u_png, u_png, u_png]

    from savemyliver.interfaces import game_mcp

    def fake_observe_channel(channel="", *, xywh=None, url=""):
        raw = stuck_frames.pop(0) if len(stuck_frames) > 1 else stuck_frames[0]
        return raw, {"channelId": "20a1dbbf", "channelName": "Gamer", "width": SIZE[0], "height": SIZE[1], "frameSeq": 1}

    srv = create_server(tmp_path)
    orig_obs = game_mcp.observe_channel
    orig_rpc = game_mcp.call_mcp
    def fake_call_mcp(name, args, **kw):
        if name == "yomori_status":
            return {"structuredContent": {"queue": {"isRunning": False}, "channels": [{"id": "20a1dbbf", "name": "Gamer"}]}}
        return {"structuredContent": {"dispatched": True}}

    game_mcp.observe_channel = fake_observe_channel
    game_mcp.call_mcp = fake_call_mcp
    try:
        blocks = asyncio.run(srv.call_tool("event_run", {"event_id": "hsr.kitchen", "target": "Gamer"}))
        payload = json.loads(blocks[0].text)
        assert payload["status"] == "handoff"
        assert payload["stuck_after_node"] == "enter"
        assert payload["relevant_reflections"][0]["title"] == "未满编弹窗"

        # Save reflection + UID-masked fixture from the handoff frame_id, then inspect via event_context!
        ref_blocks = asyncio.run(
            srv.call_tool(
                "event_reflect",
                {
                    "event_id": "hsr.kitchen",
                    "title": "新弹窗记录",
                    "reflection": "遇到未知提示框需新增恢复边",
                    "node": "enter",
                    "snapshot_frame_id": payload["frame_id"],
                    "fixture_name": "popup_case",
                },
            )
        )
        def _unpack_dict(res):
            if isinstance(res, tuple):
                return res[1] if len(res) > 1 and isinstance(res[1], dict) else json.loads(res[0][0].text)
            return json.loads(res[0].text)

        saved_ref = _unpack_dict(ref_blocks)
        assert saved_ref["fixture"] == "fixtures/popup_case.png"
        with Image.open(pkg / "fixtures/popup_case.png") as fx:
            assert fx.getpixel((150, 117)) == (24, 24, 28)

        ctx_blocks = asyncio.run(srv.call_tool("event_context", {"event_id": "hsr.kitchen", "node": "enter"}))
        ctx_data = _unpack_dict(ctx_blocks)
        assert set(ctx_data["graph"]["nodes"]) == {"enter", "cook", "victory"}
        assert len(ctx_data["reflections"]) == 2
    finally:
        game_mcp.observe_channel = orig_obs
        game_mcp.call_mcp = orig_rpc
        assert len(retrieve_reflections(tmp_path, "hsr.kitchen", query="未满编")) >= 1


def test_event_run_auto_discovers_sole_connected_yomori_channel_and_fails_closed(
    monkeypatch, tmp_path: Path
):
    from savemyliver.catalog.profile import build_profile, save_profile
    from savemyliver.interfaces import game_mcp

    pkg = Path(scaffold(tmp_path, "hsr", "solo-chan", "单通道自动发现")["path"])
    done_icon = _textured_icon((90, 230, 100))
    d_img, d_png = _scene_with(done_icon, (40, 40))
    save_candidate(tmp_path, "hsr.solo-chan", "done_anchor", d_img, [40, 40, 16, 16], {}, in_pack=True)
    graph = {
        "entry": "victory",
        "max_steps": 5,
        "stall_polls": 1,
        "step_interval_ms": 0,
        "nodes": {
            "victory": {
                "match": {"template": "done_anchor", "search_xywh": [0, 0, 160, 120], "threshold": 0.9},
                "action": {"kind": "none"},
                "terminal": True,
            },
        },
    }
    (pkg / "graph.yaml").write_text(yaml.safe_dump(graph, sort_keys=False), encoding="utf-8")

    # Also scaffold a RustDesk-backed WW event pack to verify ww never auto-guesses Yomori channels.
    ww_pkg = Path(scaffold(tmp_path, "ww", "solo-ww", "鸣潮不自动猜")["path"])
    save_candidate(tmp_path, "ww.solo-ww", "done_anchor", d_img, [40, 40, 16, 16], {}, in_pack=True)
    (ww_pkg / "graph.yaml").write_text(yaml.safe_dump(graph, sort_keys=False), encoding="utf-8")

    channels_state: dict[str, list[dict]] = {"channels": []}
    observed_channels: list[str] = []

    def fake_call_mcp(name, args, **kw):
        if name == "yomori_status":
            return {"structuredContent": {"queue": {"isRunning": False}, "channels": channels_state["channels"]}}
        return {"structuredContent": {"dispatched": True}}

    def fake_observe_channel(channel="", *, xywh=None, url=""):
        observed_channels.append(channel)
        return d_png, {"channelId": channel, "channelName": "OnlyChan", "width": SIZE[0], "height": SIZE[1], "frameSeq": 1}

    monkeypatch.setattr(game_mcp, "call_mcp", fake_call_mcp)
    monkeypatch.setattr(game_mcp, "observe_channel", fake_observe_channel)
    srv = create_server(tmp_path)

    # 1) Exactly 1 connected ready Yomori channel (plus a disconnected one) -> auto-resolves without profile.yaml.
    channels_state["channels"] = [
        {"id": "chan-1", "name": "OnlyChan", "state": "Connected", "agentOnline": True},
        {"id": "chan-off", "name": "OfflineChan", "state": "Disconnected", "agentOnline": False},
    ]
    blocks = asyncio.run(srv.call_tool("event_run", {"event_id": "hsr.solo-chan"}))
    payload = json.loads(blocks[0].text)
    assert payload["status"] == "completed"
    assert payload["terminal_node"] == "victory"
    assert observed_channels and set(observed_channels) == {"chan-1"}

    # 2) WW (RustDesk backend) NEVER auto-discovers a Yomori channel.
    with pytest.raises(Exception, match="target is required"):
        asyncio.run(srv.call_tool("event_run", {"event_id": "ww.solo-ww"}))

    # 3) 2 connected Yomori channels -> fails closed and lists both choices, even if only one agent is online or one lacks an ID.
    channels_state["channels"] = [
        {"id": "chan-1", "name": "ChanA", "state": "Connected", "agentOnline": True},
        {"id": "chan-2", "name": "ChanB", "state": "Connected", "agentOnline": True},
    ]
    with pytest.raises(Exception, match="multiple connected Yomori channels"):
        asyncio.run(srv.call_tool("event_run", {"event_id": "hsr.solo-chan"}))

    channels_state["channels"] = [
        {"id": "chan-1", "name": "ChanA", "state": "Connected", "agentOnline": True},
        {"id": "chan-2", "name": "ChanB", "state": "Connected", "agentOnline": False},
    ]
    with pytest.raises(Exception, match="multiple connected Yomori channels"):
        asyncio.run(srv.call_tool("event_run", {"event_id": "hsr.solo-chan"}))

    channels_state["channels"] = [
        {"id": "chan-1", "name": "ChanA", "state": "Connected", "agentOnline": True},
        {"id": "", "name": "UnnamedConnected", "state": "Connected", "agentOnline": True},
    ]
    with pytest.raises(Exception, match="multiple connected Yomori channels"):
        asyncio.run(srv.call_tool("event_run", {"event_id": "hsr.solo-chan"}))

    # 4) Single connected channel must explicitly report agentOnline is True and a non-empty ID.
    for bad_channel in (
        {"id": "chan-1", "name": "ChanA", "state": "Connected", "agentOnline": False},
        {"id": "chan-1", "name": "ChanA", "state": "Connected"},
        {"id": "chan-1", "name": "ChanA", "state": "Connected", "agentOnline": None},
        {"id": "chan-1", "name": "ChanA", "state": "Connected", "agentOnline": "true"},
        {"id": "", "name": "ChanA", "state": "Connected", "agentOnline": True},
    ):
        channels_state["channels"] = [bad_channel]
        with pytest.raises(Exception, match="target is required"):
            asyncio.run(srv.call_tool("event_run", {"event_id": "hsr.solo-chan"}))

    # 5) Explicitly disabled game in local/profile.yaml -> fails closed even with 1 connected channel.
    channels_state["channels"] = [
        {"id": "chan-1", "name": "OnlyChan", "state": "Connected", "agentOnline": True},
    ]
    prof = build_profile(["hsr"], enable_daily=False)
    prof.games["hsr"].enabled = False
    save_profile(tmp_path, prof)
    with pytest.raises(Exception, match="disabled in local/profile.yaml"):
        asyncio.run(srv.call_tool("event_run", {"event_id": "hsr.solo-chan"}))
