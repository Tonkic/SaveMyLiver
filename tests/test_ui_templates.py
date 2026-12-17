"""Exercise the unified SaveMyLiver stdio MCP (game_observe / game_act / template_save / template_check)."""

import asyncio
import base64
import io
import json
import random
import sys

import pytest
from mcp import ClientSession, StdioServerParameters
from mcp.client.stdio import stdio_client
from PIL import Image

from savemyliver.execution.window_lease import WindowLease, window_lock_dir
from savemyliver.interfaces.game_mcp import create_server
from savemyliver.knowledge.evidence import EvidenceStore
from savemyliver.knowledge.ui_templates import find_template, save_candidate, template_path

EVENT = "hsr.example-event"
NAME = "confirm"
SIZE = (96, 64)
ROI = [11, 8, 10, 9]
SEARCH = [28, 15, 60, 45]
TARGET = [58, 32, 10, 9]


def frame(*positions, size=SIZE):
    image = Image.new("RGB", size)
    patch = Image.frombytes("RGB", (10, 9), random.Random(42).randbytes(270))
    for point in positions:
        image.paste(patch, point)
    return image


def archive(root, name, image):
    directory = root / "runs" / "observations" / name
    directory.mkdir(parents=True)
    image.save(directory / "frame.png")
    source = directory / "record.json"
    source.write_text(json.dumps({"backend": "onedragon", "screenshot": "frame.png"}))
    record, = EvidenceStore(root).import_observation(source, context={"event_id": EVENT})
    return record["ref"]


@pytest.mark.parametrize("roi,reason", [([-1, 0, 20, 20], "positive"),
                                      ([91, 60, 8, 8], "outside"),
                                      ([0, 0, 3, 4], "dimensions"),
                                      ([1, 1, 4, 4], "contrast")])
def test_reject_bad_template(tmp_path, roi, reason):
    with pytest.raises(ValueError, match=reason):
        save_candidate(tmp_path, EVENT, NAME, frame(), roi, {})
    assert not template_path(tmp_path, EVENT, NAME).exists()


def test_stdio_unified_mcp_and_script_reuse(tmp_path):
    a = frame(tuple(ROI[:2]))
    b = frame(tuple(TARGET[:2]))
    ref_a = archive(tmp_path, "first", a)
    ref_b = archive(tmp_path, "second", b)
    params = StdioServerParameters(command=sys.executable, args=[
        "-m", "savemyliver.interfaces.game_mcp", "--root", str(tmp_path),
    ])

    async def scenario():
        async with stdio_client(params) as (reader, writer), ClientSession(reader, writer) as client:
            await client.initialize()
            assert {t.name for t in (await client.list_tools()).tools} == {
                "game_targets", "game_launch", "game_observe", "game_act", "game_stop",
                "template_save", "template_check", "event_run", "event_context", "event_reflect",
                "daily_tasks", "script_mcp_tools", "script_mcp_call", "task_status",
                "game_setup", "daily_plan", "daily_run", "daily_scope", "daily_report", "event_journey",
            }

            async def observe(ref, area):
                reply = await client.call_tool("game_observe", {"evidence_ref": ref, "xywh": area})
                assert not reply.isError, reply.content
                receipt, png = reply.content
                assert png.mimeType == "image/png"
                with Image.open(io.BytesIO(base64.b64decode(png.data))) as img:
                    assert img.size == tuple(area[2:])
                    pixels = img.convert("RGB").tobytes()
                parsed = json.loads(receipt.text)
                assert parsed["action_authorized"] is False
                return parsed["frame_id"], pixels

            async def reject(tool, args, reason):
                reply = await client.call_tool(tool, args)
                assert reply.isError and reason in reply.content[0].text

            first, pixels = await observe(ref_a, ROI)
            assert pixels == a.crop((11, 8, 21, 17)).tobytes()
            await reject("game_act", {"frame_id": first, "action": "click", "x": 12, "y": 10}, "archived evidence")

            first, _ = await observe(ref_a, ROI)
            save = {"frame_id": first, "event": EVENT, "name": NAME, "xywh": ROI}
            await reject("template_save", {**save, "xywh": [10, 8, 10, 9]}, "outside")
            await reject("template_save", {**save, "event": "hsr.other"}, "another event")
            saved = await client.call_tool("template_save", save)
            assert not saved.isError, saved.content
            meta = json.loads(saved.content[0].text)
            assert meta["source"]["evidence_ref"] == ref_a and meta["status"] == "candidate"
            await reject("template_save", save, "already exists")
            second, _ = await observe(ref_b, SEARCH)
            await reject("template_save", save, "expired")
            args = {"frame_id": second, "event": EVENT, "name": NAME, "search_xywh": SEARCH}
            await reject("template_check", {**args, "event": "hsr.other"}, "another event")
            found = await client.call_tool("template_check", args)
            assert not found.isError, found.content
            result = json.loads(found.content[0].text)
            assert (result["status"], result["xywh"], result["frame_id"]) == ("unique", TARGET, second)

            check = {"event": EVENT, "name": NAME, "search_xywh": SEARCH}
            cases = [(ref_b, "unique"), (ref_a, "not_found"),
                     (archive(tmp_path, "two", frame((30, 16), (58, 32))), "ambiguous"),
                     (archive(tmp_path, "other-size", frame(size=(120, 80))), "incompatible_resolution")]
            for ref, status in cases:
                reply = await client.call_tool("template_check", {**check, "evidence_ref": ref})
                assert not reply.isError and [c.type for c in reply.content] == ["text"]
                assert len(reply.model_dump_json().encode()) < 1024
                hit = json.loads(reply.content[0].text)
                assert hit["status"] == status and "frame_id" not in hit
                assert ("score" in hit) == (status != "incompatible_resolution")
                assert hit.get("xywh") == (TARGET if status == "unique" else None)
            await reject("template_check", args, "expired")
            await reject("template_check", check, "choose exactly one")
            await reject("template_check", {**check, "evidence_ref": ref_b, "event": "hsr.other"},
                         "another event")
            noise = Image.frombytes("RGB", (300, 300), random.Random(1).randbytes(270000))
            ref = archive(tmp_path, "large-preview", noise)
            large = await client.call_tool("game_observe", {"evidence_ref": ref, "xywh": [0, 0, 300, 300]})
            assert large.isError and [c.type for c in large.content] == ["text"]
            assert "smaller ROI" in large.content[0].text
            await observe(ref, [0, 0, 32, 32])

    asyncio.run(scenario())
    assert find_template(tmp_path, EVENT, NAME, b, SEARCH)["xywh"] == TARGET
    for image, status in [(frame(), "not_found"), (frame((30, 16), (58, 32)), "ambiguous"),
                          (frame(size=(120, 80)), "incompatible_resolution")]:
        result = find_template(tmp_path, EVENT, NAME, image, SEARCH)
        assert result["status"] == status and "xywh" not in result


def test_game_act_consumes_frame_acquires_window_lease_and_reobserves(monkeypatch, tmp_path):
    from savemyliver.interfaces import game_mcp

    seq = {"n": 0}
    dispatched: list[tuple[str, dict]] = []

    def fake_observe_channel(channel="", *, xywh=None, url=""):
        seq["n"] += 1
        img = Image.new("RGB", SIZE, (seq["n"] * 20, 40, 60))
        buf = io.BytesIO()
        img.save(buf, format="PNG")
        meta = {"channelId": "aa000001", "channelName": "ChannelA", "width": SIZE[0], "height": SIZE[1], "frameSeq": seq["n"], "capturedAt": "2026-12-05T00:00:00Z"}
        return buf.getvalue(), meta

    def fake_call_mcp(name, arguments, *, url="", **_kw):
        if name == "yomori_status":
            return {"structuredContent": {"queue": {"isRunning": False}, "channels": [{"id": "aa000001", "name": "ChannelA"}]}}
        dispatched.append((name, dict(arguments)))
        return {"structuredContent": {"channelId": "aa000001", "dispatched": True}}

    monkeypatch.setattr(game_mcp, "observe_channel", fake_observe_channel)
    monkeypatch.setattr(game_mcp, "call_mcp", fake_call_mcp)
    srv = create_server(tmp_path)

    async def run():
        obs_blocks = await srv.call_tool("game_observe", {"target": "ChannelA"})
        receipt = json.loads(obs_blocks[0].text)
        fid = receipt["frame_id"]
        assert receipt["action_authorized"] is True and receipt["window_id"] == "yomori:aa000001"

        # Active WindowLease from another owner blocks input and consumes the frame_id.
        with WindowLease(window_lock_dir(tmp_path), "yomori:aa000001"), pytest.raises(Exception, match="active input owner"):
            await srv.call_tool("game_act", {"frame_id": fid, "action": "key", "key": "Esc", "observe_after_ms": 10})

        # Consumed frame_id cannot be replayed.
        with pytest.raises(Exception, match="already-consumed"):
            await srv.call_tool("game_act", {"frame_id": fid, "action": "key", "key": "Esc", "observe_after_ms": 0})

        # Fresh observation -> guarded click -> automatic post-action observation returns after_frame_id.
        obs_blocks2 = await srv.call_tool("game_observe", {"target": "ChannelA"})
        assert len(obs_blocks2) == 2 and obs_blocks2[1].mimeType in {"image/png", "image/jpeg"}
        fid2 = json.loads(obs_blocks2[0].text)["frame_id"]
        act_blocks = await srv.call_tool("game_act", {"frame_id": fid2, "action": "click", "x": 40, "y": 20, "observe_after_ms": 10})
        assert len(act_blocks) == 2 and act_blocks[1].mimeType in {"image/png", "image/jpeg"}
        summary = json.loads(act_blocks[0].text)
        assert summary["consumed_frame_id"] == fid2 and summary["after_frame_id"] != fid2
        assert summary["after_frame"]["preview_mime"] == act_blocks[1].mimeType
        assert dispatched == [("yomori_input", {"channel": "aa000001", "action": "click", "button": "left", "x": 40, "y": 20})]

    asyncio.run(run())


def test_full_frame_uses_high_quality_jpeg_while_preserving_lossless_templates(monkeypatch, tmp_path):
    from savemyliver.interfaces import game_mcp

    # Textured 640x360 frame (realistic photo/game entropy) so PNG >> high-quality 4:4:4 JPEG.
    rng = random.Random(123)
    src = Image.frombytes("RGB", (640, 360), rng.randbytes(640 * 360 * 3))
    tpl_patch = Image.frombytes("RGB", (24, 18), random.Random(7).randbytes(24 * 18 * 3))
    src.paste(tpl_patch, (120, 80))

    raw_buf = io.BytesIO()
    src.save(raw_buf, format="PNG")
    raw_png = raw_buf.getvalue()

    def fake_observe_channel(channel="", *, xywh=None, url=""):
        return raw_png, {"channelId": "c1", "channelName": "Chan", "width": 640, "height": 360, "frameSeq": 1, "capturedAt": "2026-12-09T00:00:00Z"}

    monkeypatch.setattr(game_mcp, "observe_channel", fake_observe_channel)
    srv = create_server(tmp_path)

    async def run():
        # Default full-frame observe returns native-resolution JPEG smaller than source PNG.
        blocks = await srv.call_tool("game_observe", {"target": "Chan"})
        receipt = json.loads(blocks[0].text)
        assert blocks[1].mimeType == "image/jpeg"
        assert receipt["preview_mime"] == "image/jpeg"
        jpeg_bytes = base64.b64decode(blocks[1].data)
        assert len(jpeg_bytes) < len(raw_png)
        with Image.open(io.BytesIO(jpeg_bytes)) as decoded:
            assert decoded.format == "JPEG" and decoded.size == (640, 360)

        # template_save from that frame_id STILL crops exact lossless pixels from memory, not JPEG!
        saved = await srv.call_tool(
            "template_save",
            {"frame_id": receipt["frame_id"], "event": EVENT, "name": "lossless_check", "xywh": [120, 80, 24, 18]},
        )
        saved_meta = saved[1] if isinstance(saved, tuple) else json.loads(saved[0].text)
        assert saved_meta["name"] == "lossless_check"
        with Image.open(template_path(tmp_path, EVENT, "lossless_check")) as saved_tpl:
            assert saved_tpl.convert("RGB").tobytes() == tpl_patch.tobytes()

        # Explicit lossless=True returns full-frame PNG on demand.
        png_blocks = await srv.call_tool("game_observe", {"target": "Chan", "lossless": True})
        assert png_blocks[1].mimeType == "image/png"
        assert json.loads(png_blocks[0].text)["preview_mime"] == "image/png"

    asyncio.run(run())


def test_flat_frame_keeps_smaller_png_instead_of_bloating_with_jpeg(tmp_path):
    from savemyliver.interfaces.game_mcp import encode_model_preview

    flat = Image.new("RGB", (640, 360), (20, 20, 24))
    buf = io.BytesIO()
    flat.save(buf, format="PNG")
    raw_png = buf.getvalue()
    encoded, mime = encode_model_preview(flat, raw_png, is_roi=False)
    assert mime == "image/png" and encoded == raw_png

    # MCP tool-level check: full-frame archived evidence also falls back to PNG when smaller.
    ref = archive(tmp_path, "flat-evidence", flat)
    srv = create_server(tmp_path)

    async def run():
        blocks = await srv.call_tool("game_observe", {"evidence_ref": ref})
        receipt = json.loads(blocks[0].text)
        assert blocks[1].mimeType == "image/png"
        assert receipt["preview_mime"] == "image/png"

    asyncio.run(run())


def test_create_server_rejects_invalid_jpeg_quality(tmp_path):
    with pytest.raises(ValueError, match="preview_jpeg_quality"):
        create_server(tmp_path, preview_jpeg_quality=50)
    with pytest.raises(ValueError, match="preview_jpeg_quality"):
        create_server(tmp_path, preview_jpeg_quality=True)


def test_game_launch_tool_for_yomori(monkeypatch, tmp_path):
    from savemyliver.catalog.profile import build_profile, save_profile
    from savemyliver.interfaces import game_mcp

    def _unpack(res):
        return res[1] if isinstance(res, tuple) else json.loads(res[0].text)

    state = {"yomori_up": False}
    launched: list[str] = []

    def fake_call_mcp(name, arguments, *, url="", timeout=20.0):
        if not state["yomori_up"]:
            raise ConnectionRefusedError("yomori offline")
        return {"structuredContent": {"channels": []}}

    def fake_run_task(task_name):
        launched.append(task_name)
        if task_name == "SaveMyLiver-Launch-Yomori":
            state["yomori_up"] = True
            return {"task_name": task_name, "returncode": 0, "stdout": "SUCCESS", "stderr": ""}
        return {"task_name": task_name, "returncode": 1, "stdout": "", "stderr": "ERROR: task not found"}

    monkeypatch.setattr(game_mcp, "call_mcp", fake_call_mcp)
    monkeypatch.setattr(game_mcp, "_run_scheduled_task", fake_run_task)
    srv = create_server(tmp_path)

    async def run():
        # 1) Unconfigured profile returns not_configured without executing anything.
        unconf = _unpack(await srv.call_tool("game_launch", {"carrier": "yomori", "wait_seconds": 1.0}))
        assert unconf["status"] == "not_configured" and unconf["online"] is False
        assert launched == []

        prof = build_profile(
            ["hsr", "ww"],
            target_overrides={"hsr": "ChanA", "ww": "yomori:ChanW"},
            yomori_launch_task="SaveMyLiver-Launch-Yomori",
        )
        save_profile(tmp_path, prof)
        both = _unpack(await srv.call_tool("game_launch", {"carrier": "all", "wait_seconds": 2.0}))
        assert both["carriers"]["yomori"]["status"] == "started"
        assert launched == ["SaveMyLiver-Launch-Yomori"]

        # 3) Idempotent: calling again while online returns already_online and does NOT re-trigger task.
        again = _unpack(await srv.call_tool("game_launch", {"carrier": "yomori", "wait_seconds": 1.0}))
        assert again["status"] == "already_online" and len(launched) == 1

        # 4) Failed schtasks call surfaces returncode & stderr cleanly.
        state["yomori_up"] = False
        prof_bad = build_profile(["hsr"], target_overrides={"hsr": "ChanA"}, yomori_launch_task="Missing-Task")
        save_profile(tmp_path, prof_bad)
        failed = _unpack(await srv.call_tool("game_launch", {"carrier": "yomori", "wait_seconds": 1.0}))
        assert failed["status"] == "launch_failed" and failed["returncode"] == 1

        # 5) Invalid carrier and wait_seconds rejected.
        with pytest.raises(Exception, match="carrier"):
            await srv.call_tool("game_launch", {"carrier": "invalid"})
        with pytest.raises(Exception, match="wait_seconds"):
            await srv.call_tool("game_launch", {"carrier": "yomori", "wait_seconds": 120.0})

    asyncio.run(run())

    # 6) Shell metacharacters / traversal in launch task name are rejected by profile validation.
    with pytest.raises(ValueError, match="Invalid scheduled task name"):
        build_profile(["hsr"], target_overrides={"hsr": "ChanA"}, yomori_launch_task="foo & calc.exe")


def test_game_launch_honors_zero_and_strict_wait_seconds_budget(monkeypatch, tmp_path):
    from savemyliver.catalog.profile import build_profile, save_profile
    from savemyliver.interfaces import game_mcp

    def _unpack(res):
        return res[1] if isinstance(res, tuple) else json.loads(res[0].text)

    probe_calls: list[float] = []
    launched_once = {"flag": False}

    def fake_call_mcp(name, arguments, *, url="", timeout=20.0):
        probe_calls.append(timeout)
        if not launched_once["flag"]:
            raise ConnectionRefusedError("offline before launch")
        # Simulate a slow probe that exceeds a tiny wait_seconds budget
        import time as _time

        _time.sleep(0.25)
        return {"structuredContent": {"channels": []}}

    def fake_run_task(task_name):
        launched_once["flag"] = True
        return {"task_name": task_name, "returncode": 0, "stdout": "SUCCESS", "stderr": ""}

    prof = build_profile(
        ["hsr"],
        target_overrides={"hsr": "ChanA"},
        yomori_launch_task="SaveMyLiver-Launch-Yomori",
    )
    save_profile(tmp_path, prof)

    monkeypatch.setattr(game_mcp, "call_mcp", fake_call_mcp)
    monkeypatch.setattr(game_mcp, "_run_scheduled_task", fake_run_task)
    srv = create_server(tmp_path)

    async def run():
        # wait_seconds=0 triggers task and returns launched_not_ready without any post-launch probe
        probe_calls.clear()
        launched_once["flag"] = False
        res0 = _unpack(await srv.call_tool("game_launch", {"carrier": "yomori", "wait_seconds": 0.0}))
        assert res0["status"] == "launched_not_ready" and res0["online"] is False
        assert len(probe_calls) == 1  # only the pre-launch check ran

        # Slow probe exceeding wait_seconds budget is cut off and never returns started after deadline
        probe_calls.clear()
        launched_once["flag"] = False
        res_slow = _unpack(await srv.call_tool("game_launch", {"carrier": "yomori", "wait_seconds": 0.08}))
        assert res_slow["status"] == "launched_not_ready" and res_slow["online"] is False
        assert len(probe_calls) == 2 and probe_calls[1] <= 0.08

    asyncio.run(run())


def test_numpy_template_matcher_handles_fft_small_flat_and_cv2_fallback(monkeypatch, tmp_path):
    import builtins

    import numpy as np

    from savemyliver.knowledge.ui_templates import (
        _match_template_numpy,
        load_matcher,
        template_matching_backend,
    )

    # 1) Small grid (<=64 positions) and large FFT grid (>64 positions) both locate exact match.
    src = frame(tuple(ROI[:2]))
    save_candidate(tmp_path, EVENT, NAME, src, ROI, {})
    tpl_arr = np.asarray(src.crop((ROI[0], ROI[1], ROI[0] + ROI[2], ROI[1] + ROI[3])))

    target_img = frame(tuple(TARGET[:2]))
    search_arr = np.asarray(
        target_img.crop((SEARCH[0], SEARCH[1], SEARCH[0] + SEARCH[2], SEARCH[1] + SEARCH[3]))
    )
    scores_fft = _match_template_numpy(search_arr, tpl_arr)
    assert scores_fft.dtype == np.float32
    y_fft, x_fft = divmod(int(np.argmax(scores_fft)), scores_fft.shape[1])
    assert (SEARCH[0] + x_fft, SEARCH[1] + y_fft) == tuple(TARGET[:2])
    assert float(scores_fft[y_fft, x_fft]) >= 0.999

    tight_arr = np.asarray(
        target_img.crop((TARGET[0] - 2, TARGET[1] - 2, TARGET[0] + TARGET[2] + 2, TARGET[1] + TARGET[3] + 2))
    )
    scores_small = _match_template_numpy(tight_arr, tpl_arr)
    y_s, x_s = divmod(int(np.argmax(scores_small)), scores_small.shape[1])
    assert (x_s, y_s) == (2, 2) and float(scores_small[y_s, x_s]) >= 0.999

    # 2) Solid black / solid white adversarial flat patches produce exact 0.0 (never NaN or false hit).
    for fill in (0, 255):
        flat = np.full((64, 64, 3), fill, dtype=np.uint8)
        flat_scores = _match_template_numpy(flat, tpl_arr)
        assert not np.isnan(flat_scores).any()
        assert float(flat_scores.max()) == 0.0

    # 3) If OpenCV happens to be installed, verify parity against cv2.matchTemplate on non-degenerate templates.
    try:
        import cv2
    except ImportError:
        cv2 = None
    if cv2 is not None:
        cv_scores = cv2.matchTemplate(search_arr, tpl_arr, cv2.TM_CCOEFF_NORMED)
        assert np.allclose(scores_fft, cv_scores, atol=1e-4)

    # 4) Degenerate constant template returns exact 0.0 (never NaN or false hit).
    const_tpl = np.full((8, 8, 3), 128, dtype=np.uint8)
    const_scores = _match_template_numpy(search_arr, const_tpl)
    assert not np.isnan(const_scores).any()
    assert float(const_scores.max()) == 0.0

    # 5) Force ImportError on cv2 to verify load_matcher & template_matching_backend fallback end-to-end.
    real_import = builtins.__import__

    def block_cv2(name, globals=None, locals=None, fromlist=(), level=0):
        if name == "cv2" or name.startswith("cv2."):
            raise ImportError("cv2 intentionally hidden for fallback test")
        return real_import(name, globals, locals, fromlist, level)

    monkeypatch.setattr(builtins, "__import__", block_cv2)
    assert template_matching_backend() == "numpy"
    matcher = load_matcher(tmp_path, EVENT, NAME)
    assert matcher(target_img, SEARCH)["status"] == "unique"
    assert matcher(target_img, SEARCH)["xywh"] == TARGET
    assert matcher(frame((35, 22), tuple(TARGET[:2])), SEARCH)["status"] == "ambiguous"
    assert matcher(Image.new("RGB", SIZE, (255, 255, 255)), SEARCH)["status"] == "not_found"


@pytest.mark.parametrize("entry_kind", ["module", "console"])
def test_savemyliver_mcp_cli_stdio_handshake(tmp_path, entry_kind):
    import sysconfig
    from pathlib import Path

    if entry_kind == "module":
        command = sys.executable
        args = ["-m", "savemyliver", "mcp", "--root", str(tmp_path)]
    else:
        suffix = ".exe" if sys.platform == "win32" else ""
        script = Path(sysconfig.get_path("scripts")) / ("savemyliver" + suffix)
        assert script.is_file(), "Run uv sync --locked to install the savemyliver console script"
        command = str(script)
        args = ["mcp", "--root", str(tmp_path)]

    params = StdioServerParameters(command=command, args=args)

    async def scenario():
        async with stdio_client(params) as (reader, writer), ClientSession(reader, writer) as client:
            init = await client.initialize()
            assert init.serverInfo.name == "savemyliver"
            tools = {t.name for t in (await client.list_tools()).tools}
            assert tools == {
                "game_targets", "game_launch", "game_observe", "game_act", "game_stop",
                "template_save", "template_check", "event_run", "event_context", "event_reflect",
                "daily_tasks", "script_mcp_tools", "script_mcp_call", "task_status",
                "game_setup", "daily_plan", "daily_run", "daily_scope", "daily_report", "event_journey",
            }

    asyncio.run(scenario())


def test_thumbnail_revocation_stop_and_cancellation(tmp_path, monkeypatch):
    import threading

    from savemyliver.execution.window_lease import WindowLease, window_lock_dir
    from savemyliver.interfaces import game_mcp

    raw = io.BytesIO()
    Image.new("RGB", (160, 120)).save(raw, format="PNG")
    started, release = threading.Event(), threading.Event()
    encode = game_mcp.encode_model_preview

    def slow(*a, **kw):
        started.set()
        assert release.wait(5)
        return encode(*a, **kw)

    def rpc(name, args, **kw):
        if name == "yomori_input":
            started.set()
            assert release.wait(5)
        return {"structuredContent": {"queue": {"isRunning": False}, "stopped": True}}

    monkeypatch.setattr(game_mcp, "call_mcp", rpc)
    monkeypatch.setattr(game_mcp, "observe_channel", lambda *a, **kw: (raw.getvalue(), {"channelId": "Demo"}))
    srv = create_server(tmp_path)

    async def observe(**kw):
        blocks = await srv.call_tool("game_observe", {"target": "Demo", **kw})
        return json.loads(blocks[0].text)

    async def run():
        first = await observe()
        small = await observe(max_side=80)
        assert small["preview_size"] == [80, 60] and not small["action_authorized"] and "frame_id" not in small
        args = {"frame_id": first["frame_id"], "action": "key", "key": "Esc"}
        with pytest.raises(Exception, match="consumed"):
            await srv.call_tool("game_act", args)
        with pytest.raises(Exception, match="max_side"):
            await observe(max_side=80, lossless=True)
        monkeypatch.setattr(game_mcp, "encode_model_preview", slow)
        preview = asyncio.create_task(observe())
        assert await asyncio.to_thread(started.wait, 3)
        await srv.call_tool("game_stop", {})
        release.set()
        with pytest.raises(Exception, match="stopped"):
            await preview
        monkeypatch.setattr(game_mcp, "encode_model_preview", encode)
        args["frame_id"] = (await observe())["frame_id"]
        started.clear()
        release.clear()
        dispatch = asyncio.create_task(srv.call_tool("game_act", args))
        assert await asyncio.to_thread(started.wait, 3)
        dispatch.cancel()
        await asyncio.sleep(0)
        try:
            with pytest.raises(RuntimeError), WindowLease(window_lock_dir(tmp_path), "yomori:demo"):
                pytest.fail("lease released during dispatch")
        finally:
            release.set()
        with pytest.raises(asyncio.CancelledError):
            await dispatch

    asyncio.run(run())
