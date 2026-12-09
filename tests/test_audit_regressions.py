"""Regression tests covering core MCP, backend, catalog, knowledge, and tool audit fixes."""

from __future__ import annotations

import asyncio
import importlib
import io
import json
import threading
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path
from types import SimpleNamespace

import pytest
import yaml
from PIL import Image, ImageDraw
from pydantic import ValidationError

from savemyliver.backends.okww.combat import CombatDevice
from savemyliver.backends.okww.remote_device import OkwwRemoteDevice
from savemyliver.backends.rustdesk.client import RustDeskMcpAdapter, RustDeskMcpError
from savemyliver.backends.rustdesk.combat import CombatControl
from savemyliver.backends.yomori.observe import call_mcp, validate_yomori_url
from savemyliver.backends.yomori.region import RegionFrame, verify_channel_identity
from savemyliver.catalog.manifest import load_package
from savemyliver.catalog.profile import (
    UserProfile,
    build_profile,
    resolve_game_target,
    save_profile,
)
from savemyliver.catalog.registry import Registry
from savemyliver.catalog.scaffold import scaffold
from savemyliver.commands.main import dispatch, parser
from savemyliver.execution.window_lease import WindowLease, window_lock_dir
from savemyliver.interfaces import game_mcp
from savemyliver.knowledge.grid_route import Board, actions_for
from savemyliver.knowledge.reflections import record_reflection, retrieve_reflections
from savemyliver.knowledge.storage import safe_path
from savemyliver.knowledge.ui_templates import load_matcher, mask_uid, save_candidate
from savemyliver.orchestration.graph_runner import HandoffRequired, run_event_graph


def _png_bytes(img: Image.Image) -> bytes:
    buf = io.BytesIO()
    img.save(buf, format="PNG")
    return buf.getvalue()


def test_yomori_url_validation_and_propagation_in_game_mcp(monkeypatch, tmp_path: Path) -> None:
    assert validate_yomori_url("http://127.0.0.1:23199/mcp/") == "http://127.0.0.1:23199/mcp/"
    with pytest.raises(ValueError, match="loopback"):
        validate_yomori_url("http://192.168.1.50:23100/mcp/")

    custom_url = "http://127.0.0.1:23999/mcp/"
    seen_urls: list[tuple[str, str]] = []
    sample = Image.new("RGB", (64, 48), (40, 50, 60))
    raw = _png_bytes(sample)

    def fake_obs(channel="", *, xywh=None, url=""):
        seen_urls.append(("observe_channel", url))
        return raw, {"channelId": "c1", "channelName": "Chan", "width": 64, "height": 48}

    def fake_pixels(channel, xywh, *, url=""):
        seen_urls.append(("observe_pixels", url))
        patch = sample.crop((xywh[0], xywh[1], xywh[0] + xywh[2], xywh[1] + xywh[3]))
        return RegionFrame(patch, (xywh[0], xywh[1]), sample.size), _png_bytes(patch), {"channelId": "c1", "channelName": "Chan"}

    def fake_stop(channel="", *, stop_queue=False, url=""):
        seen_urls.append(("stop_control", url))
        return {"stopped": True}

    monkeypatch.setattr(game_mcp, "observe_channel", fake_obs)
    monkeypatch.setattr(game_mcp, "observe_pixels", fake_pixels)
    monkeypatch.setattr(game_mcp, "stop_control", fake_stop)

    srv = game_mcp.create_server(tmp_path, yomori_url=custom_url)

    async def run():
        await srv.call_tool("game_observe", {"target": "Chan"})
        await srv.call_tool("game_observe", {"target": "Chan", "xywh": [4, 4, 16, 16]})
        await srv.call_tool("game_stop", {"target": "Chan"})

    asyncio.run(run())
    assert seen_urls == [
        ("observe_channel", custom_url),
        ("observe_pixels", custom_url),
        ("stop_control", custom_url),
    ]


def test_verify_channel_identity_fails_closed_and_matches_user() -> None:
    verify_channel_identity("Gamer", {"user": "Gamer"})
    verify_channel_identity("", {})
    with pytest.raises(ValueError, match="unexpected observation channel"):
        verify_channel_identity("Gamer", {})
    with pytest.raises(ValueError, match="unexpected observation channel"):
        verify_channel_identity("Gamer", {"channelId": "other", "channelName": "Other"})


def test_game_stop_empty_target_distinguishes_partial_failed_and_not_enabled(monkeypatch, tmp_path: Path) -> None:
    stopped_peers: list[str] = []

    class FakeRd:
        def __init__(self, *, url="", **_kw):
            self.session = None
            self.stopped = False
            self.last_frame = None

        async def connect(self, peer_id):
            self.session = f"s-{peer_id}"
            self.peer_id = peer_id

        async def observe(self):
            img = Image.new("RGB", (64, 48), (10, 20, 30))
            self.last_frame = SimpleNamespace(
                width=64, height=48, capture_unix_ms=1000, png=_png_bytes(img), copy_image=lambda: img.copy(),
            )

        async def stop(self):
            stopped_peers.append(self.peer_id)
            self.stopped = True
            self.session = None

    monkeypatch.setattr(game_mcp, "RustDeskMcpAdapter", FakeRd)
    monkeypatch.setattr(game_mcp, "call_mcp", lambda *_a, **_kw: (_ for _ in ()).throw(ConnectionRefusedError("yomori down")))

    srv = game_mcp.create_server(tmp_path)
    srv_rd_only = game_mcp.create_server(tmp_path, yomori_url="")

    def _unpack(res):
        return res[1] if isinstance(res, tuple) else json.loads(res[0].text)

    async def run():
        # 1) RustDesk stops, Yomori fails -> partial stop (top-level stopped MUST be False)
        await srv.call_tool("game_observe", {"target": "rustdesk:999888"})
        partial = _unpack(await srv.call_tool("game_stop", {"target": ""}))
        assert partial["status"] == "partial"
        assert partial["stopped"] is False
        assert partial["rustdesk"] == {"status": "stopped", "stopped": True, "sessions": {"999888": {"status": "stopped", "stopped": True}}}
        assert partial["yomori"]["status"] == "failed"
        assert partial["yomori"]["stopped"] is False
        assert "yomori" in partial["errors"]

        # 2) No active RustDesk + Yomori fails -> overall failed
        failed = _unpack(await srv.call_tool("game_stop", {"target": ""}))
        assert failed["status"] == "failed"
        assert failed["stopped"] is False
        assert failed["rustdesk"]["status"] == "not_active"

        # 3) Targeted RustDesk without an active session -> not_active & stopped=False
        targeted_missing = _unpack(await srv.call_tool("game_stop", {"target": "rustdesk:999888"}))
        assert targeted_missing["status"] == "not_active"
        assert targeted_missing["stopped"] is False
        assert targeted_missing["active_session_found"] is False

        # 4) Yomori explicitly disabled (not_enabled) + RustDesk stops -> fully stopped
        await srv_rd_only.call_tool("game_observe", {"target": "rustdesk:777666"})
        disabled_ok = _unpack(await srv_rd_only.call_tool("game_stop", {"target": ""}))
        assert disabled_ok["status"] == "stopped"
        assert disabled_ok["stopped"] is True
        assert disabled_ok["yomori"] == {"status": "not_enabled", "stopped": False}
        assert disabled_ok["rustdesk"]["status"] == "stopped"

    asyncio.run(run())
    assert stopped_peers == ["999888", "777666"]


def test_event_run_reacquires_canonical_lease_on_status_fallback(monkeypatch, tmp_path: Path) -> None:
    pkg = Path(scaffold(tmp_path, "hsr", "lease-upgrade", "租约升级")["path"])
    img = Image.new("RGB", (120, 80), (20, 25, 30))
    draw = ImageDraw.Draw(img)
    draw.rectangle((20, 20, 40, 40), outline=(220, 120, 40), width=3)
    draw.line((20, 20, 40, 40), fill=(250, 250, 250), width=2)
    raw = _png_bytes(img)
    save_candidate(tmp_path, "hsr.lease-upgrade", "anchor", img, [20, 20, 20, 20], {}, in_pack=True)

    graph = {
        "entry": "step1",
        "max_steps": 4,
        "stall_polls": 1,
        "step_interval_ms": 0,
        "nodes": {
            "step1": {
                "match": {"template": "anchor", "search_xywh": [0, 0, 120, 80], "threshold": 0.9},
                "action": {"kind": "click_match"},
                "next": ["done"],
            },
            "done": {
                "match": {"template": "anchor", "search_xywh": [0, 0, 120, 80], "threshold": 0.9},
                "action": {"kind": "none"},
                "terminal": True,
            },
        },
    }
    (pkg / "graph.yaml").write_text(yaml.safe_dump(graph, sort_keys=False), encoding="utf-8")

    dispatched: list[dict] = []
    lease_observations: list[tuple[bool, bool]] = []
    lock_dir = window_lock_dir(tmp_path)

    def fake_obs(channel="", *, xywh=None, url=""):
        return raw, {"channelId": "canon-1", "channelName": "AliasGamer", "width": 120, "height": 80}

    def fake_rpc(name, args, **kw):
        if name == "yomori_status":
            # Reachable & queue confirmed idle, but alias missing from channel list -> forces alias->canonical lease upgrade
            return {"structuredContent": {"queue": {"isRunning": False}, "channels": []}}
        if name == "yomori_input":
            # Verify canonical lease is held and alias lease was released BEFORE any input!
            canon_held = False
            try:
                with WindowLease(lock_dir, "yomori:canon-1"):
                    pass
            except RuntimeError:
                canon_held = True
            alias_held = False
            try:
                with WindowLease(lock_dir, "yomori:AliasGamer"):
                    pass
            except RuntimeError:
                alias_held = True
            lease_observations.append((canon_held, alias_held))
            dispatched.append(args)
            return {"structuredContent": {"dispatched": True}}
        return {"structuredContent": {}}

    monkeypatch.setattr(game_mcp, "observe_channel", fake_obs)
    monkeypatch.setattr(game_mcp, "call_mcp", fake_rpc)
    srv = game_mcp.create_server(tmp_path)

    # Sub-case A: canonical lease already held by another caller -> fail before ANY input
    with WindowLease(lock_dir, "yomori:canon-1"):
        with pytest.raises(Exception, match="active input owner"):
            asyncio.run(srv.call_tool("event_run", {"event_id": "hsr.lease-upgrade", "target": "AliasGamer"}))
    assert dispatched == []

    # Sub-case B: canonical lease free -> upgrades from alias lease to canonical lease before dispatching
    blocks = asyncio.run(srv.call_tool("event_run", {"event_id": "hsr.lease-upgrade", "target": "AliasGamer"}))
    payload = json.loads(blocks[0].text)
    assert payload["status"] == "completed"
    assert len(dispatched) == 1
    assert dispatched[0]["channel"] == "canon-1"
    assert lease_observations == [(True, False)]


def test_mask_uid_projects_region_frame_and_in_pack_scrubs_private_metadata(tmp_path: Path) -> None:
    full_size = (1920, 1080)
    # Bottom-left ROI overlapping full-frame UID strip (y >= 1015, x < 460)
    bl_patch = Image.new("RGB", (400, 130), (255, 255, 255))
    bl_region = RegionFrame(bl_patch, (0, 950), full_size)
    masked_bl = mask_uid(bl_region)
    assert masked_bl.getpixel((100, 1040 - 950)) == (24, 24, 28)
    assert masked_bl.getpixel((100, 10)) == (255, 255, 255)

    # Center ROI must NOT get its own bottom corners masked out
    center_patch = Image.new("RGB", (200, 200), (200, 150, 100))
    center_region = RegionFrame(center_patch, (500, 300), full_size)
    masked_center = mask_uid(center_region)
    assert masked_center.getpixel((10, 195)) == (200, 150, 100)
    assert masked_center.getpixel((190, 195)) == (200, 150, 100)

    # in_pack=True requires existing event.yaml, rejects UID-strip overlap, scrubs IDs, and keeps .locks out of event_packs/
    img = Image.new("RGB", (200, 200), (30, 30, 30))
    draw = ImageDraw.Draw(img)
    draw.rectangle((40, 40, 70, 70), fill=(220, 120, 40))
    draw.rectangle((45, 45, 55, 55), fill=(40, 200, 220))
    draw.rectangle((2, 188, 25, 199), fill=(250, 250, 250))

    with pytest.raises(FileNotFoundError, match="event package manifest not found"):
        save_candidate(tmp_path, "hsr.missing-pack", "btn", img, [40, 40, 20, 20], {}, in_pack=True)

    pkg = Path(scaffold(tmp_path, "hsr", "pack-clean", "清理测试")["path"])
    with pytest.raises(ValueError, match="UID/version strip"):
        save_candidate(tmp_path, "hsr.pack-clean", "uid_leak", img, [0, 186, 24, 14], {}, in_pack=True)

    meta = save_candidate(
        tmp_path,
        "hsr.pack-clean",
        "safe_btn",
        img,
        [40, 40, 20, 20],
        {"backend": "rustdesk", "peer_id": "123456789", "channel_id": "ch1", "channel_name": "Gamer", "frame_id": "abc"},
        in_pack=True,
    )
    assert meta["source"] == {"backend": "rustdesk"}
    assert not list(pkg.rglob(".locks"))


def test_load_package_ignores_locks_sorts_posix_and_validates_graph(tmp_path: Path) -> None:
    pkg = Path(scaffold(tmp_path, "hsr", "graph-check", "状态图校验")["path"])
    # Verify scaffolded terminal node explicitly uses action.kind == "none"
    graph_data = yaml.safe_load((pkg / "graph.yaml").read_text(encoding="utf-8"))
    assert graph_data["nodes"]["complete"]["action"] == {"kind": "none"}

    _, digest_clean = load_package(pkg)
    lock_dir = pkg / "references" / ".locks"
    lock_dir.mkdir(parents=True)
    (lock_dir / "dummy.lock").write_bytes(b"0")
    _, digest_with_lock = load_package(pkg)
    assert digest_with_lock == digest_clean

    # Invalid graph.yaml (unknown next node) must be rejected by load_package
    bad_graph = dict(graph_data)
    bad_graph["nodes"]["start"]["next"] = ["nonexistent"]
    (pkg / "graph.yaml").write_text(yaml.safe_dump(bad_graph), encoding="utf-8")
    with pytest.raises(ValidationError, match="unknown next node"):
        load_package(pkg)


def test_adaptive_nms_avoids_false_ambiguous_on_large_single_template(tmp_path: Path) -> None:
    pytest.importorskip("cv2")
    canvas = Image.new("RGB", (400, 200), (120, 120, 125))
    draw = ImageDraw.Draw(canvas)
    # Build a 120x40 template with soft border + distinct inner icon so ±3px shift stays high correlation
    for dx in range(120):
        for dy in range(40):
            dist = min(dx, 119 - dx, dy, 39 - dy)
            val = 120 + min(dist * 3, 25)
            canvas.putpixel((80 + dx, 60 + dy), (val, val, val + 5))
    draw.rectangle((120, 72, 160, 88), fill=(230, 90, 40))

    save_candidate(tmp_path, "hsr.nms-test", "wide_card", canvas, [80, 60, 120, 40], {})
    matcher = load_matcher(tmp_path, "hsr.nms-test", "wide_card")
    hit = matcher(canvas, [0, 0, 400, 200], threshold=0.92)
    assert hit["status"] == "unique"
    assert hit["xywh"] == [80, 60, 120, 40]


def test_graph_runner_supports_dataclass_skill_enforces_budget_and_reports_diagnostics(tmp_path: Path) -> None:
    pytest.importorskip("cv2")
    pkg = Path(scaffold(tmp_path, "hsr", "dc-skill", "数据类技能")["path"])
    img = Image.new("RGB", (160, 120), (20, 25, 30))
    draw = ImageDraw.Draw(img)
    draw.rectangle((20, 20, 40, 40), outline=(240, 100, 50), width=3)
    draw.line((20, 20, 40, 40), fill=(255, 255, 255), width=2)
    png = _png_bytes(img)
    save_candidate(tmp_path, "hsr.dc-skill", "anchor", img, [20, 20, 20, 20], {}, in_pack=True)

    (pkg / "skills" / "dc.py").write_text(
        "from __future__ import annotations\n"
        "from dataclasses import dataclass\n"
        "@dataclass\n"
        "class Item:\n"
        "    x: int\n"
        "async def run_dc(ctx):\n"
        "    item = Item(x=30)\n"
        "    await ctx.click(item.x, 30)\n"
        "    await ctx.click(item.x, 30)\n"
        "    return 'done'\n",
        encoding="utf-8",
    )
    graph = {
        "entry": "start",
        "max_steps": 5,
        "stall_polls": 1,
        "step_interval_ms": 0,
        "nodes": {
            "start": {
                "match": {"template": "anchor", "search_xywh": [0, 0, 160, 120], "threshold": 0.9},
                "action": {"kind": "skill", "call": "skills/dc.py:run_dc"},
                "next": ["done"],
            },
            "done": {
                "match": {"template": "anchor", "search_xywh": [0, 0, 160, 120], "threshold": 0.9},
                "action": {"kind": "none"},
                "terminal": True,
            },
        },
    }
    (pkg / "graph.yaml").write_text(yaml.safe_dump(graph, sort_keys=False), encoding="utf-8")

    async def cap():
        return img, png

    async def act(_kind, **_kw):
        return {"ok": True}

    # Budget of 1 action triggers clean handoff on the 2nd click inside the @dataclass skill
    res, _, _ = asyncio.run(run_event_graph(tmp_path, "hsr.dc-skill", cap, act, max_actions=1))
    assert res["status"] == "handoff"
    assert "max_actions (1) reached" in res["reason"]

    # Non-matching frame includes candidate_diagnostics
    blank = Image.new("RGB", (160, 120), (0, 0, 0))
    blank_png = _png_bytes(blank)

    async def cap_blank():
        return blank, blank_png

    res_miss, _, _ = asyncio.run(run_event_graph(tmp_path, "hsr.dc-skill", cap_blank, act))
    assert res_miss["status"] == "handoff"
    assert res_miss["candidate_diagnostics"][0]["node"] == "start"
    assert res_miss["candidate_diagnostics"][0]["status"] == "not_found"


def test_reflections_hardening_registry_path_swap_and_grid_route_teleport(tmp_path: Path) -> None:
    pkg_a = Path(scaffold(tmp_path, "hsr", "alpha", "活动A")["path"])
    pkg_b = Path(scaffold(tmp_path, "hsr", "beta", "活动B")["path"])

    with pytest.raises(ValueError, match="unsupported reflection kind"):
        record_reflection(tmp_path, "hsr.alpha", "t", "body", kind="invalid_kind")
    with pytest.raises(FileNotFoundError, match="event package manifest not found"):
        record_reflection(tmp_path, "hsr.unknown", "t", "body")

    record_reflection(tmp_path, "hsr.alpha", "有效条目", "内容正常", kind="rule", node="start")
    ref_file = pkg_a / "references" / "reflections.jsonl"
    ref_file.write_text(ref_file.read_text("utf-8") + "{corrupted-json\n123\n", encoding="utf-8")
    assert retrieve_reflections(tmp_path, "hsr.alpha", limit=0) == []
    rows = retrieve_reflections(tmp_path, "hsr.alpha", limit=5)
    assert len(rows) == 1 and rows[0]["title"] == "有效条目"
    assert not list(pkg_a.rglob(".locks"))

    # Registry path swap between two indexed packages must not fail UNIQUE(path)
    with Registry(tmp_path / "data" / "events.sqlite") as reg:
        reg.index(tmp_path / "event_packs")
        reg.mark_stale("hsr.alpha")
        data_a = yaml.safe_load((pkg_a / "event.yaml").read_text("utf-8"))
        data_b = yaml.safe_load((pkg_b / "event.yaml").read_text("utf-8"))
        data_a["id"], data_b["id"] = data_b["id"], data_a["id"]
        (pkg_a / "event.yaml").write_text(yaml.safe_dump(data_a), encoding="utf-8")
        (pkg_b / "event.yaml").write_text(yaml.safe_dump(data_b), encoding="utf-8")
        indexed = reg.index(tmp_path / "event_packs")
        assert {item["id"] for item in indexed} == {"hsr.alpha", "hsr.beta"}

    # Unsettled teleport prefix raises ValueError instead of KeyError
    board = Board(1, 4, frozenset(), frozenset(), (0, 3), teleports={(0, 1): (0, 2), (0, 2): (0, 1)})
    with pytest.raises(ValueError, match="settled cell"):
        list(actions_for(board, [(0, 0), (0, 1), (0, 2), (0, 3)], prefix_length=2))


def test_profile_cli_guards_and_safe_path_reentry(tmp_path: Path) -> None:
    with pytest.raises(ValidationError):
        UserProfile.model_validate({"version": 1, "unknown_key": True})

    prof = build_profile(["hsr"], channel_id_overrides={"hsr": "20a1dbbf"})
    save_profile(tmp_path, prof)
    assert resolve_game_target(tmp_path, "hsr") == "yomori:20a1dbbf"

    with pytest.raises(ValueError, match="timeout"):
        dispatch(parser().parse_args(["--root", str(tmp_path), "sra", "probe", "--timeout", "nan"]))
    with pytest.raises(ValueError, match="--show cannot be combined"):
        dispatch(parser().parse_args(["--root", str(tmp_path), "setup", "--show", "--games", "hsr"]))
    with pytest.raises(ValueError, match="--games is required"):
        dispatch(parser().parse_args(["--root", str(tmp_path), "setup", "--target", "hsr=ChanA"]))

    # WindowLease re-entry raises instead of leaking prior FD
    lease = WindowLease(tmp_path / "locks", "win:1")
    with lease:
        with pytest.raises(RuntimeError, match="already active"):
            lease.__enter__()

    # safe_path works normally inside tmp_path
    assert safe_path(tmp_path, "a", "b") == (tmp_path / "a" / "b").absolute()


def test_okww_renew_holds_rustdesk_held_buttons_and_remote_release_on_fault() -> None:
    # 1) CombatDevice._renew_holds clears key from self.keys after send_key_up even if re-press fails
    events: list[tuple[str, str]] = []

    class FakeCtrl:
        expected_size = (32, 24)
        remote_size = (32, 24)
        connected = True
        supports_desktop_input = True

        def send_key_up(self, k):
            events.append(("up", k))
            return 0.1

        def send_key_down(self, k):
            events.append(("down", k))
            raise RuntimeError("press failed")

    ctrl = FakeCtrl()
    dev = CombatDevice(ctrl, lambda: None)
    dev.armed = True
    dev.last_observation = 1e12
    dev.keys.add("w")
    dev._key_held_since["w"] = 0.0
    with pytest.raises(RuntimeError, match="press failed"):
        dev._renew_holds()
    assert "w" not in dev.keys and events == [("up", "w"), ("down", "w")]

    # 2) OkwwRemoteDevice.on_destroy releases held keys/buttons even when faulted
    rel_events: list[object] = []

    class FaultedRemote:
        connected = False
        remote_size = (32, 24)

        def send_key(self, **kw):
            rel_events.append(kw)
            return 0.1

        def send_mouse(self, *args):
            rel_events.append(args)
            return 0.1

    rd = OkwwRemoteDevice(FaultedRemote(), lambda: (_ for _ in ()).throw(RuntimeError("STOP")), (32, 24))
    rd.fault = "already faulted"
    rd.point = (10, 10)
    rd.keys.add("w")
    rd.buttons.add("left")
    rd.on_destroy()
    assert not rd.keys and not rd.buttons and len(rel_events) == 2

    # 3) RustDeskMcpAdapter.stop counts _held_buttons alongside _held_keys
    class CountingAdapter(RustDeskMcpAdapter):
        async def _desktop_input(self, target, action, **values):
            return {"success": True, "released": 0, "queued": False}

    adapter = CountingAdapter()
    adapter._desktop_owner = ("s", "a")
    adapter._held_buttons["left"] = "pid-1"
    with pytest.raises(RustDeskMcpError, match="not all confirmed inputs"):
        asyncio.run(adapter.stop())

    # CombatControl.disconnect clears self.buttons even when stop fails
    ctrl2 = CombatControl(CountingAdapter())
    ctrl2.buttons["left"] = "pid-1"
    ctrl2.disconnect()
    assert not ctrl2.buttons


def test_tools_pr_review_json_test_impact_profile_and_trial_combat_fail_closed(monkeypatch) -> None:
    repo_root = Path(__file__).resolve().parents[1]
    monkeypatch.syspath_prepend(str(repo_root / "tools"))
    pr_review = importlib.import_module("tonkic_pr_review")
    wrapped = '```json\n{"verdict": "approve", "summary": "ok ```code``` inside", "blocking_issues": [], "suggestions": []}\n```'
    parsed = pr_review.extract_json_object(wrapped)
    assert parsed["verdict"] == "approve" and "```code```" in parsed["summary"]

    impact = importlib.import_module("test_impact")
    plan = impact.select(["src/savemyliver/catalog/profile.py"], root=repo_root)
    assert not plan.full
    assert "tests/test_profile.py" in plan.targets

    # Stage-screening trial_combat._safe_action fails closed on the very first timeout
    spec = importlib.util.spec_from_file_location(
        "trial_combat_test_mod",
        repo_root / "event_packs" / "zzz" / "stage-screening" / "skills" / "trial_combat.py",
    )
    assert spec is not None and spec.loader is not None
    tc = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(tc)

    class DummyCtx:
        def handoff(self, reason: str) -> None:
            raise HandoffRequired(reason)

    async def fail_timeout():
        raise TimeoutError("yomori input timeout")

    with pytest.raises(HandoffRequired, match="unconfirmed_input_timeout"):
        asyncio.run(tc._safe_action(DummyCtx(), fail_timeout()))


def test_loopback_mcp_clients_block_redirects_and_bound_error_reads(
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    from savemyliver.backends.rustdesk import client as rd_client
    from savemyliver.backends.yomori import observe as yomori_observe

    mode = {"response": "redirect"}

    class Handler(BaseHTTPRequestHandler):
        def do_POST(self) -> None:  # noqa: N802
            length = int(self.headers.get("Content-Length", "0"))
            if length > 0:
                self.rfile.read(length)
            if mode["response"] == "redirect":
                self.send_response(302)
                self.send_header("Location", "http://example.invalid/exfiltrate")
                self.end_headers()
            elif mode["response"] == "oversized":
                body = b'{"result":{"pad":"' + (b"A" * 4096) + b'"}}'
                self.send_response(200)
                self.send_header("Content-Type", "application/json")
                self.send_header("Content-Length", str(len(body)))
                self.end_headers()
                self.wfile.write(body)
            else:
                body = b"X" * 8192
                self.send_response(500)
                self.send_header("Content-Type", "text/plain")
                self.send_header("Content-Length", str(len(body)))
                self.end_headers()
                self.wfile.write(body)

        def log_message(self, _fmt: str, *_args) -> None:
            return

    server = HTTPServer(("127.0.0.1", 0), Handler)
    port = server.server_address[1]
    endpoint = f"http://127.0.0.1:{port}/mcp"
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    try:
        mode["response"] = "redirect"
        with pytest.raises(RuntimeError, match="redirect is disallowed"):
            call_mcp("yomori_status", {}, url=endpoint, timeout=5.0)

        rd = RustDeskMcpAdapter(url=endpoint, read_only=True, timeout=5.0)
        with pytest.raises(RustDeskMcpError, match="redirect is disallowed"):
            asyncio.run(rd.ping())

        mode["response"] = "error"
        with pytest.raises(RuntimeError, match="MCP HTTP 500") as yomori_err:
            call_mcp("yomori_status", {}, url=endpoint, timeout=5.0)
        assert len(str(yomori_err.value)) < 500

        with pytest.raises(RustDeskMcpError, match="RustDeskMCP HTTP 500") as rd_err:
            asyncio.run(rd.ping())
        assert len(str(rd_err.value)) < 500

        mode["response"] = "oversized"
        monkeypatch.setattr(yomori_observe, "MAX_MCP_RESPONSE_BYTES", 1024)
        monkeypatch.setattr(rd_client, "MAX_MCP_RESPONSE_BYTES", 1024)
        with pytest.raises(RuntimeError, match="exceeded 1024 bytes"):
            call_mcp("yomori_status", {}, url=endpoint, timeout=5.0)
        with pytest.raises(RustDeskMcpError, match="exceeded 1024 bytes"):
            asyncio.run(rd.ping())
    finally:
        server.shutdown()
        server.server_close()
        thread.join(timeout=2.0)


def test_doctor_isolates_yaml_syntax_errors_and_game_launch_clamps_float_budget(
    monkeypatch: pytest.MonkeyPatch,
    tmp_path: Path,
) -> None:
    scaffold(tmp_path, "hsr", "good-pack", "正常包")
    bad_dir = tmp_path / "event_packs" / "hsr" / "bad-yaml"
    bad_dir.mkdir(parents=True)
    (bad_dir / "event.yaml").write_text("id: [unterminated\n", encoding="utf-8")

    # Even if load_package raises raw yaml.YAMLError, doctor isolates it and still checks sibling packs
    out = dispatch(parser().parse_args(["--root", str(tmp_path), "doctor"]))
    assert "hsr.good-pack" in out["packages"]
    assert len(out["package_errors"]) == 1
    assert out["package_errors"][0]["path"] == "event_packs/hsr/bad-yaml"

    # Large monotonic clock where (started + 0.08) - started == 0.0800000000000125 > 0.08 in IEEE-754
    seen_timeouts: list[float] = []
    ticks = iter([10000.0, 10000.0, 10000.09, 10000.09])

    monkeypatch.setattr(game_mcp, "time", SimpleNamespace(monotonic=lambda: next(ticks, 10000.2)))
    monkeypatch.setattr(game_mcp, "_run_scheduled_task", lambda _name: {"returncode": 0, "stdout": "", "stderr": ""})

    def fake_rpc(_name, _args, *, url="", timeout=3.0):
        seen_timeouts.append(timeout)
        raise ConnectionRefusedError("offline")

    monkeypatch.setattr(game_mcp, "call_mcp", fake_rpc)
    profile = build_profile(["hsr"], yomori_launch_task="SaveMyLiver-Yomori")
    save_profile(tmp_path, profile)

    srv = game_mcp.create_server(tmp_path)
    res = asyncio.run(srv.call_tool("game_launch", {"carrier": "yomori", "wait_seconds": 0.08}))
    payload = res[1] if isinstance(res, tuple) else json.loads(res[0].text)
    assert payload["status"] == "launched_not_ready"
    assert len(seen_timeouts) == 2 and seen_timeouts[1] <= 0.08
