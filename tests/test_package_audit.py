"""Tests for frame-diff guards, reflection distillation, L1 game indexes, advisories, and offline package audit."""

from __future__ import annotations

import asyncio
import io
import json
from pathlib import Path

import numpy as np
import pytest
import yaml
from PIL import Image, ImageDraw, PngImagePlugin

from savemyliver.backends.yomori.region import RegionFrame
from savemyliver.catalog.audit import audit_all_packages, audit_package
from savemyliver.catalog.policy import PolicyViolation, check_project
from savemyliver.catalog.scaffold import scaffold
from savemyliver.commands.main import dispatch, main, parser
from savemyliver.interfaces import game_mcp
from savemyliver.knowledge.reflections import (
    load_reflections,
    record_reflection,
    retrieve_reflections,
)
from savemyliver.knowledge.ui_templates import compute_frame_diff, mask_uid, save_candidate
from savemyliver.orchestration.graph_runner import run_event_graph

REPO_ROOT = Path(__file__).resolve().parents[1]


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

    # Small local change near click point (<0.2% of full frame, >1% of click ROI) is NOT flagged as no-effect.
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
    # Sequence: 1st frame matches press_btn -> next 2 frames stay unchanged (stall polls for finish) -> 4th frame reaches finish!
    seq = [(scene, scene_png), (scene, scene_png), (scene, scene_png), (done_scene, done_png), (done_scene, done_png)]

    async def cap_delayed():
        return seq.pop(0) if len(seq) > 1 else seq[0]

    res_ok, _, _ = asyncio.run(run_event_graph(tmp_path, "hsr.stuck-btn", cap_delayed, act_record))
    assert res_ok["status"] == "completed" and res_ok["terminal_node"] == "finish"

    with pytest.raises(ValueError, match="max_unchanged_actions"):
        asyncio.run(run_event_graph(tmp_path, "hsr.stuck-btn", cap_same, act_record, max_unchanged_actions=-1))


def test_reflection_distillation_supersedes_deduplicates_and_budgets_chars(monkeypatch, tmp_path: Path) -> None:
    pkg = Path(scaffold(tmp_path, "hsr", "distill", "提纯测试")["path"])
    fx_path = pkg / "fixtures" / "case1.png"
    fx_path.parent.mkdir(parents=True, exist_ok=True)
    mask_uid(Image.new("RGB", (64, 64), (20, 20, 20))).save(fx_path)

    r1 = record_reflection(tmp_path, "hsr.distill", "初版记录", "按钮需要短按", kind="note", node="start", fixture="fixtures/case1.png")
    # Identical entry deduplicates instead of appending duplicate line.
    dup = record_reflection(tmp_path, "hsr.distill", "初版记录", "按钮需要短按", kind="note", node="start")
    assert dup.get("deduplicated") is True and dup["id"] == r1["id"]
    assert len(load_reflections(tmp_path, "hsr.distill")) == 1

    r2 = record_reflection(tmp_path, "hsr.distill", "补充坑点", "按钮需 hold_ms>=80ms", kind="edge_case", node="start")
    assert len(load_reflections(tmp_path, "hsr.distill")) == 2

    # Distill r1 + r2 into one compact invariant; inherits the unique fixture automatically.
    merged = record_reflection(
        tmp_path,
        "hsr.distill",
        "统一按钮点击不变量",
        "所有 UGUI 按钮按 80ms 长按触发并避开渐变底纹。",
        kind="invariant",
        node="start",
        supersedes_id=f"{r1['id']}, {r2['id']}",
    )
    assert merged["supersedes"] == [r1["id"], r2["id"]]
    assert merged["fixture"] == "fixtures/case1.png"
    rows = load_reflections(tmp_path, "hsr.distill")
    assert len(rows) == 1 and rows[0]["id"] == merged["id"]

    # Unknown supersedes_id fails closed and does NOT clobber/create fixtures via MCP event_reflect.
    img = Image.new("RGB", (80, 60), (40, 50, 60))
    raw = _png_bytes(img)
    monkeypatch.setattr(game_mcp, "observe_channel", lambda *_a, **_kw: (raw, {"channelId": "c1", "width": 80, "height": 60}))
    srv = game_mcp.create_server(tmp_path)

    # Also test event_context includes L1 game_index when present.
    idx_file = tmp_path / "game_packs" / "hsr" / "index.md"
    idx_file.parent.mkdir(parents=True, exist_ok=True)
    idx_file.write_text("# HSR L1\n- 载体：Yomori\n", encoding="utf-8")

    async def run():
        obs = _unpack_mcp(await srv.call_tool("game_observe", {"target": "c1"}))
        with pytest.raises(Exception, match="not found to supersede"):
            await srv.call_tool(
                "event_reflect",
                {
                    "event_id": "hsr.distill",
                    "title": "失败合并",
                    "reflection": "不应落盘切片",
                    "snapshot_frame_id": obs["frame_id"],
                    "fixture_name": "should_not_exist",
                    "supersedes_id": "deadbeef0000",
                },
            )
        assert not (pkg / "fixtures" / "should_not_exist.png").exists()

        ctx = _unpack_mcp(await srv.call_tool("event_context", {"event_id": "hsr.distill"}))
        assert ctx["game_index_path"] == "game_packs/hsr/index.md"
        assert "HSR L1" in ctx["game_index"]

    asyncio.run(run())

    with pytest.raises(ValueError, match="no valid reflection IDs"):
        record_reflection(tmp_path, "hsr.distill", "无效分隔", "测试", supersedes_id=" , , ")

    # Character budget keeps top-ranked entry and trims overflow entries.
    record_reflection(tmp_path, "hsr.distill", "次要记录", "x" * 300, kind="note", node="other")
    budgeted = retrieve_reflections(tmp_path, "hsr.distill", node="start", limit=5, max_chars=120)
    assert len(budgeted) == 1 and budgeted[0]["id"] == merged["id"]


def test_l1_game_index_policy_enforces_30_line_cap(tmp_path: Path) -> None:
    # Real repository has all 4 L1 indexes and satisfies policy.
    for game in ("hsr", "zzz", "ef", "ww"):
        assert (REPO_ROOT / "game_packs" / game / "index.md").is_file()
    assert check_project(REPO_ROOT)["status"] == "ok"

    # Oversized L1 index (>30 non-empty lines) is rejected by policy.
    scaffold(tmp_path, "hsr", "pol", "策略检查")
    (tmp_path / "docs").mkdir()
    idx = tmp_path / "game_packs" / "hsr" / "index.md"
    idx.parent.mkdir(parents=True)
    idx.write_text("\n".join(f"- line {i}" for i in range(31)) + "\n", encoding="utf-8")
    with pytest.raises(PolicyViolation, match="exceeds 30 non-empty lines"):
        check_project(tmp_path)


def test_audit_package_real_repo_and_adversarial_cases(tmp_path: Path) -> None:
    pytest.importorskip("cv2")

    # 1) Real repository checks: hsr.ruffy-kitchen PASS, --all has zero FAIL.
    kitchen = audit_package(REPO_ROOT, "hsr.ruffy-kitchen")
    assert kitchen["verdict"] == "PASS"
    assert kitchen["success"] is True
    assert kitchen["replay_allowed"] is False
    assert kitchen["live_verification_required"] is True

    all_report = audit_all_packages(REPO_ROOT)
    assert all_report["counts"]["FAIL"] == 0
    assert all_report["replay_allowed"] is False

    # 2) Complete synthetic pack passes all offline checks (PASS) while never authorizing replay.
    pkg = Path(scaffold(tmp_path, "hsr", "clean-pack", "完整审计包")["path"])
    ev = yaml.safe_load((pkg / "event.yaml").read_text("utf-8"))
    ev["compatibility"]["resolution"] = [200, 140]
    ev["status"] = "candidate"
    (pkg / "event.yaml").write_text(yaml.safe_dump(ev, sort_keys=False), encoding="utf-8")

    scene_start = Image.new("RGB", (200, 140), (35, 40, 48))
    scene_start.paste(_textured_patch((230, 80, 50)), (30, 30))
    scene_done = Image.new("RGB", (200, 140), (35, 40, 48))
    scene_done.paste(_textured_patch((60, 220, 120)), (100, 30))

    save_candidate(tmp_path, "hsr.clean-pack", "start_tpl", scene_start, [30, 30, 20, 20], {"backend": "yomori"}, in_pack=True)
    save_candidate(tmp_path, "hsr.clean-pack", "done_tpl", scene_done, [100, 30, 20, 20], {"backend": "yomori"}, in_pack=True)

    (pkg / "skills" / "worker.py").write_text("async def step(ctx):\n    return 'done'\n", encoding="utf-8")
    graph = {
        "entry": "start",
        "max_steps": 10,
        "stall_polls": 2,
        "step_interval_ms": 0,
        "max_unchanged_actions": 3,
        "nodes": {
            "start": {
                "match": {"template": "start_tpl", "search_xywh": [0, 0, 200, 140], "threshold": 0.92},
                "action": {"kind": "skill", "call": "skills/worker.py:step"},
                "next": ["done"],
            },
            "done": {
                "match": {"template": "done_tpl", "search_xywh": [0, 0, 200, 140], "threshold": 0.92},
                "action": {"kind": "none"},
                "terminal": True,
            },
        },
    }
    (pkg / "graph.yaml").write_text(yaml.safe_dump(graph, sort_keys=False), encoding="utf-8")

    # Without fixtures -> PARTIAL (strict mode returns success=False).
    partial = audit_package(tmp_path, "hsr.clean-pack")
    assert partial["verdict"] == "PARTIAL" and partial["success"] is True
    assert audit_package(tmp_path, "hsr.clean-pack", strict=True)["success"] is False

    # Add UID-masked fixture -> PASS!
    fx_dir = pkg / "fixtures"
    fx_dir.mkdir(exist_ok=True)
    mask_uid(scene_start).save(fx_dir / "start_masked.png")
    passed = audit_package(tmp_path, "hsr.clean-pack")
    assert passed["verdict"] == "PASS" and passed["success"] is True and passed["replay_allowed"] is False

    # Unmasked fixture corner triggers WARN -> PARTIAL.
    unmasked = scene_done.copy()
    ImageDraw.Draw(unmasked).rectangle((0, 130, 48, 139), fill=(255, 255, 255))
    unmasked.save(fx_dir / "done_unmasked.png")
    warned = audit_package(tmp_path, "hsr.clean-pack")
    assert warned["verdict"] == "PARTIAL"
    fx_check = next(c for c in warned["checks"] if c["name"] == "fixture_regression")
    assert fx_check["status"] == "WARN"
    (fx_dir / "done_unmasked.png").unlink()

    # Static skill check catches syntax/missing callable WITHOUT executing top-level skill code.
    sentinel = tmp_path / "should_not_execute.txt"
    (pkg / "skills" / "worker.py").write_text(
        f"from pathlib import Path\nPath({str(sentinel)!r}).write_text('boom')\n"
        "async def wrong_name(ctx):\n    return 'done'\n",
        encoding="utf-8",
    )
    bad_skill = audit_package(tmp_path, "hsr.clean-pack")
    assert bad_skill["verdict"] == "FAIL"
    assert not sentinel.exists()
    (pkg / "skills" / "worker.py").write_text("async def step(ctx):\n    return 'done'\n", encoding="utf-8")

    # Broken reflection JSONL triggers FAIL.
    (pkg / "references" / "reflections.jsonl").write_text("{broken\n", encoding="utf-8")
    bad_ref = audit_package(tmp_path, "hsr.clean-pack")
    assert bad_ref["verdict"] == "FAIL" and bad_ref["success"] is False
    (pkg / "references" / "reflections.jsonl").unlink()

    # Search ROI smaller than template triggers structured FAIL instead of crashing.
    bad_graph = dict(graph)
    bad_graph["nodes"] = {
        **graph["nodes"],
        "start": {
            **graph["nodes"]["start"],
            "match": {"template": "start_tpl", "search_xywh": [30, 30, 10, 10], "threshold": 0.92},
        },
    }
    (pkg / "graph.yaml").write_text(yaml.safe_dump(bad_graph, sort_keys=False), encoding="utf-8")
    small_roi = audit_package(tmp_path, "hsr.clean-pack")
    assert small_roi["verdict"] == "FAIL"
    (pkg / "graph.yaml").write_text(yaml.safe_dump(graph, sort_keys=False), encoding="utf-8")

    # Leaked private source metadata in bundled template triggers FAIL.
    tpl_file = pkg / "templates" / "start_tpl.png"
    with Image.open(tpl_file) as im:
        meta = json.loads(im.info["savemyliver"])
        rgb = im.convert("RGB")
    meta["source"] = {"backend": "rustdesk", "peer_id": "999999"}
    tags = PngImagePlugin.PngInfo()
    tags.add_text("savemyliver", json.dumps(meta))
    rgb.save(tpl_file, format="PNG", pnginfo=tags)
    leaked = audit_package(tmp_path, "hsr.clean-pack")
    assert leaked["verdict"] == "FAIL"
    tpl_check = next(c for c in leaked["checks"] if c["name"] == "template_assets")
    assert tpl_check["status"] == "FAIL"

    # CLI validation: audit requires exactly one of <target> or --all.
    with pytest.raises(ValueError, match="exactly one"):
        dispatch(parser().parse_args(["--root", str(tmp_path), "audit"]))
    assert main(["--root", str(REPO_ROOT), "audit", "hsr.ruffy-kitchen"]) == 0
    assert np.asarray(scene_start).shape == (140, 200, 3)
