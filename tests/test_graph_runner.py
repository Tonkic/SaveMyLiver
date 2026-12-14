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
        return raw, {"channelId": "aa000001", "channelName": "ChannelA", "width": SIZE[0], "height": SIZE[1], "frameSeq": 1}

    srv = create_server(tmp_path)
    orig_obs = game_mcp.observe_channel
    orig_rpc = game_mcp.call_mcp
    def fake_call_mcp(name, args, **kw):
        if name == "yomori_status":
            return {"structuredContent": {"queue": {"isRunning": False}, "channels": [{"id": "aa000001", "name": "ChannelA"}]}}
        return {"structuredContent": {"dispatched": True}}

    game_mcp.observe_channel = fake_observe_channel
    game_mcp.call_mcp = fake_call_mcp
    try:
        blocks = asyncio.run(srv.call_tool("event_run", {"event_id": "hsr.kitchen", "target": "ChannelA"}))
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


def test_event_run_requires_explicit_target_or_profile_binding(
    monkeypatch, tmp_path: Path
):
    from savemyliver.catalog.profile import build_profile, save_profile
    from savemyliver.interfaces import game_mcp

    pkg = Path(scaffold(tmp_path, "hsr", "solo-chan", "目标显式绑定")["path"])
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

    observed_channels: list[str] = []

    def fake_call_mcp(name, args, **kw):
        if name == "yomori_status":
            return {
                "structuredContent": {
                    "queue": {"isRunning": False},
                    "channels": [
                        {"id": "chan-zzz", "name": "ZzzOnly", "state": "Connected", "agentOnline": True},
                    ],
                }
            }
        return {"structuredContent": {"dispatched": True}}

    def fake_observe_channel(channel="", *, xywh=None, url=""):
        observed_channels.append(channel)
        return d_png, {"channelId": channel, "channelName": "ZzzOnly", "width": SIZE[0], "height": SIZE[1], "frameSeq": 1}

    monkeypatch.setattr(game_mcp, "call_mcp", fake_call_mcp)
    monkeypatch.setattr(game_mcp, "observe_channel", fake_observe_channel)
    srv = create_server(tmp_path)

    # 1) Even with a single connected Yomori channel, omitting target without profile binding FAILS CLOSED
    #    (prevents binding an HSR event to a channel currently running another game such as ZZZ).
    with pytest.raises(Exception, match="target is required"):
        asyncio.run(srv.call_tool("event_run", {"event_id": "hsr.solo-chan"}))
    assert observed_channels == []

    # 2) Passing explicit target works without requiring local/profile.yaml.
    blocks = asyncio.run(srv.call_tool("event_run", {"event_id": "hsr.solo-chan", "target": "ZzzOnly"}))
    payload = json.loads(blocks[0].text)
    assert payload["status"] == "completed" and payload["terminal_node"] == "victory"
    assert observed_channels and set(observed_channels) == {"chan-zzz"}

    compact = asyncio.run(srv.call_tool("event_run", {
        "event_id": "hsr.solo-chan", "target": "ZzzOnly", "include_final_frame": False,
    }))
    assert len(compact) == 1 and "frame_id" not in json.loads(compact[0].text)
    assert json.loads(compact[0].text)["status"] == "completed"

    # Transient terminal text must neither report success nor suppress evidence.
    from io import BytesIO

    from savemyliver.orchestration.task_status import get_task

    buffer = BytesIO()
    Image.new("RGB", SIZE, "#272727").save(buffer, format="PNG")
    blank = buffer.getvalue()
    frames = iter((d_png, blank))

    def transient_scene(channel="", *, xywh=None, url=""):
        return next(frames), {"channelId": channel, "width": SIZE[0], "height": SIZE[1]}

    with monkeypatch.context() as transient:
        transient.setattr(game_mcp, "observe_channel", transient_scene)
        blocks = asyncio.run(srv.call_tool("event_run", {
            "event_id": "hsr.solo-chan", "target": "ZzzOnly", "include_final_frame": False,
        }))
    handoff = json.loads(blocks[0].text)
    assert len(blocks) == 2
    assert handoff["status"] == "handoff" and handoff["reason"] == "terminal_not_confirmed"
    assert handoff["actions"] == 0
    assert get_task(tmp_path, handoff["run_id"])["status"] == "waiting_user"

    # 3) Binding hsr in local/profile.yaml allows omitting target for hsr (while disabled games fail closed).
    observed_channels.clear()
    prof = build_profile(["hsr"], enable_daily=False, target_overrides={"hsr": "ZzzOnly"})
    save_profile(tmp_path, prof)
    blocks_bound = asyncio.run(srv.call_tool("event_run", {"event_id": "hsr.solo-chan"}))
    assert json.loads(blocks_bound[0].text)["status"] == "completed"
    assert observed_channels and set(observed_channels) == {"chan-zzz"}

    prof.games["hsr"].enabled = False
    save_profile(tmp_path, prof)
    with pytest.raises(Exception, match="target is required"):
        asyncio.run(srv.call_tool("event_run", {"event_id": "hsr.solo-chan"}))


def test_graph_runner_preflight_checks_optional_cv2_dependency_before_acting(
    monkeypatch, tmp_path: Path
):
    import importlib.util

    pkg = Path(scaffold(tmp_path, "hsr", "cv2-skill", "可选视觉依赖检查")["path"])
    btn = _textured_icon((220, 90, 50))
    s_img, s_png = _scene_with(btn, (30, 40))
    save_candidate(tmp_path, "hsr.cv2-skill", "start_btn", s_img, [30, 40, 16, 16], {}, in_pack=True)

    (pkg / "skills" / "needs_cv2.py").write_text(
        "import cv2\n\nasync def run_step(ctx):\n    return None\n",
        encoding="utf-8",
    )
    graph = {
        "entry": "enter",
        "max_steps": 5,
        "stall_polls": 1,
        "step_interval_ms": 0,
        "nodes": {
            "enter": {
                "match": {"template": "start_btn", "search_xywh": [0, 0, 160, 120], "threshold": 0.9},
                "action": {"kind": "skill", "call": "skills/needs_cv2.py:run_step"},
                "terminal": True,
            },
        },
    }
    (pkg / "graph.yaml").write_text(yaml.safe_dump(graph, sort_keys=False), encoding="utf-8")

    orig_find_spec = importlib.util.find_spec

    def hide_cv2(name, package=None):
        if name == "cv2" or name.startswith("cv2."):
            return None
        return orig_find_spec(name, package)

    monkeypatch.setattr(importlib.util, "find_spec", hide_cv2)

    calls: list[str] = []

    async def capture_never():
        calls.append("capture")
        return s_img, s_png

    async def act_never(kind: str, **kw):
        calls.append(kind)
        return {"ok": True}

    with pytest.raises(RuntimeError, match="--extra vision"):
        asyncio.run(run_event_graph(tmp_path, "hsr.cv2-skill", capture_never, act_never))
    assert calls == []

    # Guarded optional import (try/except ImportError) is NOT blocked by preflight.
    (pkg / "skills" / "needs_cv2.py").write_text(
        "try:\n    import cv2\nexcept ImportError:\n    cv2 = None\n\n"
        "async def run_step(ctx):\n    return None\n",
        encoding="utf-8",
    )
    res, _, _ = asyncio.run(run_event_graph(tmp_path, "hsr.cv2-skill", capture_never, act_never))
    assert res["status"] == "completed" and calls and set(calls) == {"capture"}


def test_offline_preflight_and_content_invalidation(tmp_path, monkeypatch):
    from savemyliver.interfaces import game_mcp
    from savemyliver.knowledge.ui_templates import load_matcher, template_path
    from savemyliver.orchestration.event_context import event_details

    event = "hsr.inspect"
    pkg = Path(scaffold(tmp_path, "hsr", "inspect", "Inspect")["path"])
    monkeypatch.setattr(game_mcp, "call_mcp", lambda *a, **kw: pytest.fail("unexpected RPC"))
    srv = create_server(tmp_path)
    args = {"event_id": event, "target": "offline"}
    assert json.loads(asyncio.run(srv.call_tool("event_run", args))[0].text)["status"] == "not_ready"
    script = pkg / "skills" / "test.py"
    source = "raise AssertionError('must not import')\ndef go(ctx): pass\n"
    script.write_text(source, encoding="utf-8")
    (pkg / "graph.yaml").write_text(
        "entry: test\nnodes:\n  test:\n    match: {template: icon, search_xywh: [0, 0, 160, 120]}\n"
        "    action: {kind: skill, call: 'skills/test.py:go'}\n    next: [test]\n", encoding="utf-8",
    )
    def details(mode="summary"):
        return event_details(tmp_path, event, "", "", mode)

    assert not details()["readiness"]["ready"]
    img, _ = _scene_with(_textured_icon((20, 100, 210)))
    save_candidate(tmp_path, event, "icon", img, [40, 50, 16, 16], {})
    assert details()["readiness"] == {"ready": True, "local_templates": ["icon"]}
    assert "manifest" not in details() and "graph" in details("normal")
    assert details("full")["pack_templates"] == []
    assert load_matcher(tmp_path, event, "icon") is load_matcher(tmp_path, event, "icon")
    script.write_text(source + "del go\n", encoding="utf-8")
    assert not details()["readiness"]["ready"]
    script.write_text(source, encoding="utf-8")
    path = template_path(tmp_path, event, "icon")
    path.write_bytes(b"broken")
    assert not details()["readiness"]["ready"]
    path.unlink()
    assert json.loads(asyncio.run(srv.call_tool("event_run", args))[0].text)["status"] == "not_ready"


def test_installed_event_context_and_event_run_share_trust_readiness(tmp_path, monkeypatch):
    from savemyliver.catalog.distribution import approve_local_pack
    from savemyliver.catalog.manifest import load_package
    from savemyliver.interfaces import game_mcp
    from savemyliver.orchestration.event_context import event_details

    home = tmp_path / "writable"
    home.mkdir()
    resources = tmp_path / "resources"
    resources.mkdir()
    monkeypatch.setenv("SAVEMYLIVER_RESOURCE_ROOT", str(resources))
    event = "hsr.context-trust"
    path = Path(scaffold(home, "hsr", "context-trust", "Trust")["path"])
    (path / "graph.yaml").write_text(
        "entry: test\nnodes:\n  test:\n    match: {template: icon, search_xywh: [0, 0, 160, 120]}\n"
        "    action: {kind: none}\n    terminal: true\n", encoding="utf-8",
    )
    img, _ = _scene_with(_textured_icon((20, 100, 210)))
    save_candidate(home, event, "icon", img, [40, 50, 16, 16], {})
    monkeypatch.setattr(game_mcp, "call_mcp", lambda *a, **kw: pytest.fail("unexpected RPC"))
    srv = create_server(home)
    for detail in ("summary", "normal", "full"):
        readiness = event_details(home, event, "", "", detail)["readiness"]
        assert not readiness["ready"] and "Unreviewed local activity" in readiness["reason"]
    result = json.loads(asyncio.run(srv.call_tool("event_run", {"event_id": event, "target": "offline"}))[0].text)
    assert result["status"] == "not_ready" and result["readiness"] == readiness
    approve_local_pack(home, event, load_package(path)[1])
    assert event_details(home, event, "", "", "summary")["readiness"]["ready"]
    (path / "SKILL.md").write_text("# modified draft\n", encoding="utf-8")
    assert not event_details(home, event, "", "", "summary")["readiness"]["ready"]
