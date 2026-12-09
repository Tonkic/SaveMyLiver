"""Tests for post-action frame-diff diagnostics, unchanged-action graph guard, and MCP advisories."""

from __future__ import annotations

import asyncio
import io
import json
from pathlib import Path

import numpy as np
import pytest
import yaml
from PIL import Image, ImageDraw

from savemyliver.backends.yomori.region import RegionFrame
from savemyliver.catalog.scaffold import scaffold
from savemyliver.interfaces import game_mcp
from savemyliver.knowledge.ui_templates import compute_frame_diff, save_candidate
from savemyliver.orchestration.graph_runner import run_event_graph


def _png_bytes(img: Image.Image) -> bytes:
    buf = io.BytesIO()
    img.save(buf, format="PNG")
    return buf.getvalue()


def _textured_patch(seed: tuple[int, int, int], size: tuple[int, int] = (20, 20)) -> Image.Image:
    w, h = size
    img = Image.new("RGB", (w, h), (18, 22, 28))
    draw = ImageDraw.Draw(img)
    draw.rectangle((2, 2, w - 3, h - 3), outline=seed, width=2)
    draw.line((2, 2, w - 3, h - 3), fill=(240, 240, 240), width=2)
    draw.line((2, h - 3, w - 3, 2), fill=(seed[2], seed[0], seed[1]), width=1)
    return img


def _unpack_mcp(res) -> dict:
    if isinstance(res, tuple):
        return res[1] if len(res) > 1 and isinstance(res[1], dict) else json.loads(res[0][0].text)
    return json.loads(res[0].text)


def test_compute_frame_diff_handles_identical_local_roi_distant_change_and_mismatch() -> None:
    base = Image.new("RGB", (600, 400), (30, 35, 40))

    same = compute_frame_diff(base, base.copy(), focus_points=[(100, 100)])
    assert same["comparable"] is True
    assert same["full_diff_ratio"] == 0.0
    assert same["action_roi_diff_ratio"] == 0.0
    assert same["likely_no_effect"] is True

    # Small local change near click point (<0.2% of full frame, >2% of click ROI) is NOT flagged as no-effect.
    local_changed = base.copy()
    ImageDraw.Draw(local_changed).rectangle((92, 92, 108, 108), fill=(240, 180, 60))
    local_diff = compute_frame_diff(base, local_changed, focus_points=[(100, 100)], focus_radius=40)
    assert local_diff["comparable"] is True
    assert local_diff["full_diff_ratio"] < 0.002
    assert local_diff["action_roi_diff_ratio"] > 0.02
    assert local_diff["likely_no_effect"] is False

    # Distant modal change (click ROI untouched, full screen changed) is also NOT flagged as no-effect.
    distant = base.copy()
    ImageDraw.Draw(distant).rectangle((300, 150, 560, 360), fill=(210, 220, 230))
    distant_diff = compute_frame_diff(base, distant, focus_points=[(50, 50)], focus_radius=30)
    assert distant_diff["action_roi_diff_ratio"] == 0.0
    assert distant_diff["full_diff_ratio"] > 0.1
    assert distant_diff["likely_no_effect"] is False

    # RegionFrame respects ROI origin when mapping full-frame focus points.
    roi_a = RegionFrame(base.crop((80, 80, 180, 180)), (80, 80), base.size)
    roi_b = RegionFrame(local_changed.crop((80, 80, 180, 180)), (80, 80), base.size)
    roi_diff = compute_frame_diff(roi_a, roi_b, focus_points=[(100, 100)], focus_radius=20)
    assert roi_diff["comparable"] is True and roi_diff["likely_no_effect"] is False

    # Different sizes or regions return comparable=False cleanly.
    smaller = Image.new("RGB", (320, 200), (30, 35, 40))
    mismatch = compute_frame_diff(base, smaller)
    assert mismatch == {
        "comparable": False,
        "reason": "frame_dimensions_or_region_changed",
        "likely_no_effect": False,
    }

    with pytest.raises(ValueError, match="focus_radius"):
        compute_frame_diff(base, base, focus_radius=0)
    with pytest.raises(ValueError, match="channel_tol"):
        compute_frame_diff(base, base, channel_tol=300)
    with pytest.raises(ValueError, match="unchanged_threshold"):
        compute_frame_diff(base, base, unchanged_threshold=True)
    with pytest.raises(ValueError, match="unchanged_threshold"):
        compute_frame_diff(base, base, unchanged_threshold=float("nan"))
    with pytest.raises(ValueError, match="non-empty"):
        compute_frame_diff(np.zeros((0, 0, 3), dtype=np.uint8), base)


def test_game_mcp_reports_frame_diff_and_anti_spin_advisories(monkeypatch, tmp_path: Path) -> None:
    size = (160, 120)
    frame_a = Image.new("RGB", size, (25, 30, 35))
    frame_b = Image.new("RGB", size, (180, 120, 60))
    ImageDraw.Draw(frame_a).rectangle((20, 20, 44, 44), outline=(220, 110, 40), width=3)
    png_a, png_b = _png_bytes(frame_a), _png_bytes(frame_b)

    state = {"raw": png_a, "seq": 0}

    def fake_obs(channel="", *, xywh=None, url=""):
        state["seq"] += 1
        return state["raw"], {"channelId": "c1", "channelName": "Chan", "width": size[0], "height": size[1], "frameSeq": state["seq"]}

    def fake_pixels(channel, xywh, *, url=""):
        img = Image.open(io.BytesIO(state["raw"])).convert("RGB")
        patch = img.crop((xywh[0], xywh[1], xywh[0] + xywh[2], xywh[1] + xywh[3]))
        return RegionFrame(patch, (xywh[0], xywh[1]), size), _png_bytes(patch), {"channelId": "c1", "channelName": "Chan"}

    def fake_rpc(name, args, **kw):
        if name == "yomori_status":
            return {"structuredContent": {"queue": {"isRunning": False}}}
        return {"structuredContent": {"dispatched": True}}

    monkeypatch.setattr(game_mcp, "observe_channel", fake_obs)
    monkeypatch.setattr(game_mcp, "observe_pixels", fake_pixels)
    monkeypatch.setattr(game_mcp, "call_mcp", fake_rpc)

    srv = game_mcp.create_server(tmp_path)

    async def run():
        # 4 consecutive full-frame observes emit ROI advisory; ROI observe resets counter.
        for idx in range(4):
            obs = _unpack_mcp(await srv.call_tool("game_observe", {"target": "Chan"}))
            if idx < 3:
                assert "advisory" not in obs
            else:
                assert "xywh ROI" in obs["advisory"][0]

        roi_obs = _unpack_mcp(await srv.call_tool("game_observe", {"target": "Chan", "xywh": [16, 16, 40, 40]}))
        assert "advisory" not in roi_obs

        # 2 consecutive unchanged acts emit no-effect advisory with frame_diff.
        obs1 = _unpack_mcp(await srv.call_tool("game_observe", {"target": "Chan"}))
        act1 = _unpack_mcp(await srv.call_tool("game_act", {"frame_id": obs1["frame_id"], "action": "click", "x": 30, "y": 30, "observe_after_ms": 1}))
        assert act1["game_response_verified"] is False
        assert act1["frame_diff"]["likely_no_effect"] is True
        assert "advisory" not in act1

        act2 = _unpack_mcp(await srv.call_tool("game_act", {"frame_id": act1["after_frame_id"], "action": "click", "x": 30, "y": 30, "observe_after_ms": 1}))
        assert act2["frame_diff"]["likely_no_effect"] is True
        assert any("near-zero pixel change" in msg for msg in act2["advisory"])

        # Frame change resets no-effect streak; 8 manual acts trigger crystallization advisory.
        cur_fid = act2["after_frame_id"]
        saw_crystallize = False
        for step in range(3, 9):
            state["raw"] = png_b if step % 2 == 1 else png_a
            res = _unpack_mcp(await srv.call_tool("game_act", {"frame_id": cur_fid, "action": "key", "key": "Space", "observe_after_ms": 1}))
            assert res["frame_diff"]["likely_no_effect"] is False
            if step == 8:
                saw_crystallize = any("template_save" in msg for msg in res.get("advisory", []))
            cur_fid = res["after_frame_id"]
        assert saw_crystallize is True

    asyncio.run(run())


def test_graph_runner_max_unchanged_actions_handoffs_without_counting_stall_polls(tmp_path: Path) -> None:
    pytest.importorskip("cv2")
    pkg = Path(scaffold(tmp_path, "hsr", "stuck-btn", "按钮卡顿")["path"])
    btn = _textured_patch((220, 90, 50))
    scene = Image.new("RGB", (160, 120), (30, 35, 45))
    scene.paste(btn, (40, 40))
    scene_png = _png_bytes(scene)
    save_candidate(tmp_path, "hsr.stuck-btn", "btn", scene, [40, 40, 20, 20], {}, in_pack=True)

    # Case A: identical frame on repeated clicks triggers handoff after 2 unchanged actions (< max_triggers=10).
    graph = {
        "entry": "press_btn",
        "max_steps": 15,
        "stall_polls": 2,
        "step_interval_ms": 0,
        "max_unchanged_actions": 2,
        "nodes": {
            "press_btn": {
                "match": {"template": "btn", "search_xywh": [0, 0, 160, 120], "threshold": 0.9},
                "action": {"kind": "click_match"},
                "next": ["press_btn"],
                "max_triggers": 10,
            },
        },
    }
    (pkg / "graph.yaml").write_text(yaml.safe_dump(graph, sort_keys=False), encoding="utf-8")

    clicks: list[dict] = []

    async def cap_same():
        return scene, scene_png

    async def act_record(kind: str, **kw):
        clicks.append({"kind": kind, **kw})
        return {"ok": True}

    res, _, _ = asyncio.run(run_event_graph(tmp_path, "hsr.stuck-btn", cap_same, act_record))
    assert res["status"] == "handoff"
    assert res["unchanged_actions"] == 2
    assert res["last_frame_diff"]["likely_no_effect"] is True
    assert len(clicks) == 2

    # Case B: stall polls after ONE click do NOT double-count toward max_unchanged_actions.
    other = _textured_patch((60, 200, 120))
    done_scene = Image.new("RGB", (160, 120), (30, 35, 45))
    done_scene.paste(other, (100, 40))
    done_png = _png_bytes(done_scene)
    save_candidate(tmp_path, "hsr.stuck-btn", "done", done_scene, [100, 40, 20, 20], {}, in_pack=True)

    graph_stall = {
        "entry": "press_btn",
        "max_steps": 10,
        "stall_polls": 4,
        "step_interval_ms": 0,
        "max_unchanged_actions": 2,
        "nodes": {
            "press_btn": {
                "match": {"template": "btn", "search_xywh": [0, 0, 160, 120], "threshold": 0.9},
                "action": {"kind": "click_match"},
                "next": ["finish"],
            },
            "finish": {
                "match": {"template": "done", "search_xywh": [0, 0, 160, 120], "threshold": 0.9},
                "action": {"kind": "none"},
                "terminal": True,
            },
        },
    }
    (pkg / "graph.yaml").write_text(yaml.safe_dump(graph_stall, sort_keys=False), encoding="utf-8")
    seq = [(scene, scene_png), (scene, scene_png), (scene, scene_png), (done_scene, done_png), (done_scene, done_png)]

    async def cap_delayed():
        return seq.pop(0) if len(seq) > 1 else seq[0]

    res_ok, _, _ = asyncio.run(run_event_graph(tmp_path, "hsr.stuck-btn", cap_delayed, act_record))
    assert res_ok["status"] == "completed" and res_ok["terminal_node"] == "finish"

    with pytest.raises(ValueError, match="max_unchanged_actions"):
        asyncio.run(run_event_graph(tmp_path, "hsr.stuck-btn", cap_same, act_record, max_unchanged_actions=-1))


def test_graph_runner_terminal_wins_over_unchanged_guard_and_delayed_change_resets_streak(tmp_path: Path) -> None:
    pytest.importorskip("cv2")
    pkg = Path(scaffold(tmp_path, "hsr", "subtle-done", "微弱终点")["path"])
    # Large frame where a small 16x16 terminal badge changes < 0.05% of pixels (below threshold 0.002).
    size = (640, 480)
    start_icon = _textured_patch((220, 90, 50), size=(16, 16))
    mid_icon = _textured_patch((50, 150, 230), size=(16, 16))
    done_badge = _textured_patch((80, 230, 100), size=(16, 16))

    s0 = Image.new("RGB", size, (30, 35, 45))
    s0.paste(start_icon, (40, 40))
    s_done = s0.copy()
    s_done.paste(done_badge, (580, 40))  # 256 / 307200 = 0.00083 < 0.002 threshold!

    save_candidate(tmp_path, "hsr.subtle-done", "start_btn", s0, [40, 40, 16, 16], {}, in_pack=True)
    save_candidate(tmp_path, "hsr.subtle-done", "done_badge", s_done, [580, 40, 16, 16], {}, in_pack=True)

    # Case 1: max_unchanged_actions=1; subtle terminal badge appears (<0.002 full diff) -> MUST return completed, not handoff!
    graph_subtle = {
        "entry": "step1",
        "max_steps": 6,
        "stall_polls": 1,
        "step_interval_ms": 0,
        "max_unchanged_actions": 1,
        "unchanged_diff_threshold": 0.002,
        "nodes": {
            "step1": {
                "match": {"template": "start_btn", "search_xywh": [0, 0, 120, 120], "threshold": 0.9},
                "action": {"kind": "click_match"},
                "next": ["done"],
            },
            "done": {
                "match": {"template": "done_badge", "search_xywh": [540, 0, 100, 120], "threshold": 0.9},
                "action": {"kind": "none"},
                "terminal": True,
            },
        },
    }
    (pkg / "graph.yaml").write_text(yaml.safe_dump(graph_subtle, sort_keys=False), encoding="utf-8")
    seq_subtle = [(s0, _png_bytes(s0)), (s_done, _png_bytes(s_done)), (s_done, _png_bytes(s_done))]

    async def cap_subtle():
        return seq_subtle.pop(0) if len(seq_subtle) > 1 else seq_subtle[0]

    async def act_noop(kind: str, **kw):
        return {"ok": True}

    res_done, _, _ = asyncio.run(run_event_graph(tmp_path, "hsr.subtle-done", cap_subtle, act_noop))
    assert res_done["status"] == "completed" and res_done["terminal_node"] == "done"

    # Case 2: delayed UI response on stall poll resets unchanged_streak before the next action!
    s1 = Image.new("RGB", size, (90, 95, 110))
    s1.paste(mid_icon, (200, 200))
    s2 = Image.new("RGB", size, (150, 160, 170))
    s2.paste(done_badge, (580, 40))
    save_candidate(tmp_path, "hsr.subtle-done", "mid_btn", s1, [200, 200, 16, 16], {}, in_pack=True)

    graph_delayed = {
        "entry": "step1",
        "max_steps": 8,
        "stall_polls": 3,
        "step_interval_ms": 0,
        "max_unchanged_actions": 2,
        "nodes": {
            "step1": {
                "match": {"template": "start_btn", "search_xywh": [0, 0, 120, 120], "threshold": 0.9},
                "action": {"kind": "click_match"},
                "next": ["step2"],
            },
            "step2": {
                "match": {"template": "mid_btn", "search_xywh": [160, 160, 120, 120], "threshold": 0.9},
                "action": {"kind": "click_match"},
                "next": ["done"],
            },
            "done": {
                "match": {"template": "done_badge", "search_xywh": [540, 0, 100, 120], "threshold": 0.9},
                "action": {"kind": "none"},
                "terminal": True,
            },
        },
    }
    (pkg / "graph.yaml").write_text(yaml.safe_dump(graph_delayed, sort_keys=False), encoding="utf-8")
    # step1 clicks on s0 -> poll 1 still s0 (unchanged_streak=1) -> poll 2 sees s1 (resets streak to 0!)
    # -> step2 clicks on s1 -> poll 3 still s1 (unchanged_streak=1 < 2, must NOT handoff!) -> poll 4 sees s2 -> completed!
    seq_delayed = [
        (s0, _png_bytes(s0)),
        (s0, _png_bytes(s0)),
        (s1, _png_bytes(s1)),
        (s1, _png_bytes(s1)),
        (s2, _png_bytes(s2)),
        (s2, _png_bytes(s2)),
    ]

    async def cap_delayed2():
        return seq_delayed.pop(0) if len(seq_delayed) > 1 else seq_delayed[0]

    res_delayed, _, _ = asyncio.run(run_event_graph(tmp_path, "hsr.subtle-done", cap_delayed2, act_noop))
    assert res_delayed["status"] == "completed" and res_delayed["terminal_node"] == "done"

    # Case 3: alternating click node and action.kind=="none" node on a static screen must NOT reset unchanged_streak!
    graph_alt = {
        "entry": "click_step",
        "max_steps": 12,
        "stall_polls": 2,
        "step_interval_ms": 0,
        "max_unchanged_actions": 2,
        "nodes": {
            "click_step": {
                "match": {"template": "start_btn", "search_xywh": [0, 0, 120, 120], "threshold": 0.9},
                "action": {"kind": "click_match"},
                "next": ["noop_step"],
                "max_triggers": 6,
            },
            "noop_step": {
                "match": {"template": "start_btn", "search_xywh": [0, 0, 120, 120], "threshold": 0.9},
                "action": {"kind": "none"},
                "next": ["click_step"],
                "max_triggers": 6,
            },
        },
    }
    (pkg / "graph.yaml").write_text(yaml.safe_dump(graph_alt, sort_keys=False), encoding="utf-8")
    alt_clicks: list[dict] = []
    s0_png = _png_bytes(s0)

    async def cap_static():
        return s0, s0_png

    async def act_count(kind: str, **kw):
        alt_clicks.append({"kind": kind, **kw})
        return {"ok": True}

    res_alt, _, _ = asyncio.run(run_event_graph(tmp_path, "hsr.subtle-done", cap_static, act_count))
    assert res_alt["status"] == "handoff"
    assert res_alt["unchanged_actions"] == 2
    assert len(alt_clicks) == 2


def test_mcp_advisories_are_isolated_per_target_and_reset_when_reobserve_skipped(monkeypatch, tmp_path: Path) -> None:
    size = (120, 90)
    static_png = _png_bytes(Image.new("RGB", size, (30, 30, 35)))

    def fake_obs(channel="", *, xywh=None, url=""):
        cid = "id-a" if channel in {"ChanA", "id-a"} else "id-b"
        cname = "ChanA" if cid == "id-a" else "ChanB"
        return static_png, {"channelId": cid, "channelName": cname, "width": size[0], "height": size[1], "frameSeq": 1}

    def fake_rpc(name, _args, **_kw):
        if name == "yomori_status":
            return {"structuredContent": {"queue": {"isRunning": False}}}
        return {"structuredContent": {"dispatched": True}}

    monkeypatch.setattr(game_mcp, "observe_channel", fake_obs)
    monkeypatch.setattr(game_mcp, "call_mcp", fake_rpc)
    srv = game_mcp.create_server(tmp_path)

    async def run():
        # 1 unchanged act on ChanA -> no advisory yet.
        obs_a = _unpack_mcp(await srv.call_tool("game_observe", {"target": "ChanA"}))
        act_a1 = _unpack_mcp(await srv.call_tool("game_act", {"frame_id": obs_a["frame_id"], "action": "click", "x": 20, "y": 20, "observe_after_ms": 1}))
        assert "advisory" not in act_a1

        # 1 unchanged act on ChanB must NOT inherit ChanA's streak!
        obs_b = _unpack_mcp(await srv.call_tool("game_observe", {"target": "ChanB"}))
        act_b1 = _unpack_mcp(await srv.call_tool("game_act", {"frame_id": obs_b["frame_id"], "action": "click", "x": 20, "y": 20, "observe_after_ms": 1}))
        assert "advisory" not in act_b1

        # Skipping post-action observation (observe_after_ms=0) resets ChanB's no-effect streak.
        act_b_skip = _unpack_mcp(await srv.call_tool("game_act", {"frame_id": act_b1["after_frame_id"], "action": "key", "key": "Space", "observe_after_ms": 0}))
        assert "frame_diff" not in act_b_skip and "advisory" not in act_b_skip

        obs_b2 = _unpack_mcp(await srv.call_tool("game_observe", {"target": "ChanB"}))
        act_b2 = _unpack_mcp(await srv.call_tool("game_act", {"frame_id": obs_b2["frame_id"], "action": "click", "x": 20, "y": 20, "observe_after_ms": 1}))
        assert "advisory" not in act_b2  # streak restarted from 0 -> now 1, not 2!

    asyncio.run(run())
