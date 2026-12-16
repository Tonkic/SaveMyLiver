"""Tests for per-game script MCP filtering/bridging and Yomori daily_tasks passthrough."""

from __future__ import annotations

import asyncio
import json
import socket
import threading
import time
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path
from typing import Any

import pytest
import uvicorn
from mcp.server.fastmcp import FastMCP
from mcp.types import (
    BlobResourceContents,
    EmbeddedResource,
    ImageContent,
    TextContent,
    ToolAnnotations,
)

from savemyliver.backends import script_mcp
from savemyliver.catalog.profile import (
    UserProfile,
    build_profile,
    configured_targets_summary,
    inspect_profile_readiness,
    resolve_script_mcp,
    save_profile,
)
from savemyliver.commands.main import dispatch, parser
from savemyliver.execution.window_lease import WindowLease, window_lock_dir
from savemyliver.interfaces import game_mcp


def _free_port() -> int:
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as s:
        s.bind(("127.0.0.1", 0))
        return int(s.getsockname()[1])


def _unpack(res: Any) -> dict[str, Any]:
    if isinstance(res, tuple):
        return res[1] if len(res) > 1 and isinstance(res[1], dict) else json.loads(res[0][0].text)
    return json.loads(res[0].text)


def test_raw_tool_filter_matches_sra_onedragon_and_generic_primitives() -> None:
    blocked = [
        # SRA raw primitives
        "sra_screenshot",
        "sra_click_point",
        "sra_scroll",
        "sra_press_key",
        "sra_hold_key",
        "sra_operator_call",
        "sra_playsage_observe",
        "sra_playsage_step",
        "sra_playsage_ui_step",
        "sra_playsage_ui_drag",
        # OneDragon raw primitives
        "capture_game_screen",
        "click_game",
        "key_tap",
        "drag",
        "input_text",
        # Generic future script raw primitives
        "take_screenshot",
        "mouse_click",
        "pressKey",
        "captureDesktopFrame",
        "type_text",
        "send_input",
        "desktop_input",
    ]
    for name in blocked:
        assert script_mcp.is_raw_input_or_capture_tool(name) is True, f"expected blocked: {name}"

    allowed = [
        # SRA high-level tools
        "sra_task_list",
        "sra_task_run",
        "sra_task_single",
        "sra_task_stop",
        "sra_task_status",
        "sra_ocr",
        "sra_ocr_match",
        "sra_operator_list",
        "sra_operator_help",
        "sra_get_logs",
        "sra_config_list",
        "sra_config_get",
        "sra_settings_get",
        "sra_playsage_stop",
        # OneDragon high-level tools
        "check_game_window",
        "analyze_screen",
        "open_game",
        "close_game",
        "get_run_status",
        "stop_run",
        "run_one_dragon",
        "run_standalone_app",
        "list_applications",
        "list_predefined_teams",
        "run_operation",
        # BetterGI read-only tools
        "get_bgi_health",
        "get_bgi_version",
    ]
    for name in allowed:
        assert script_mcp.is_raw_input_or_capture_tool(name) is False, f"unexpectedly blocked: {name}"


def test_is_tool_read_only_requires_standard_readonly_hint() -> None:
    assert script_mcp.is_tool_read_only({"annotations": {"readOnlyHint": True}}) is True
    assert script_mcp.is_tool_read_only({"read_only": True, "annotations": {"readOnlyHint": False}}) is False
    assert script_mcp.is_tool_read_only({"read_only": True}) is False
    assert script_mcp.is_tool_read_only({"annotations": {"read_only_hint": True}}) is False
    assert script_mcp.is_tool_read_only({"annotations": {"readOnlyHint": False, "read_only_hint": True}}) is False
    assert script_mcp.is_tool_read_only({"annotations": {"readOnlyHint": 1}}) is False
    assert script_mcp.is_tool_read_only(None) is False


def test_profile_and_setup_cli_script_mcp_validation(tmp_path: Path) -> None:
    (tmp_path / "event_packs").mkdir()
    with pytest.raises(ValueError, match="loopback"):
        build_profile(["hsr"], script_mcp_overrides={"hsr": "http://192.168.1.20:23001/mcp"})

    args = parser().parse_args([
        "--root",
        str(tmp_path),
        "setup",
        "--games",
        "hsr",
        "ef",
        "--target",
        "hsr=SlotA",
        "--target",
        "ef=SlotB",
        "--channel-id",
        "hsr=chan-hsr",
        "--script-mcp",
        "hsr=http://127.0.0.1:23199/mcp",
        "--script-mcp",
        "ef=",
    ])
    out = dispatch(args)
    assert out["profile"]["games"]["hsr"]["script_mcp_url"] == "http://127.0.0.1:23199/mcp"
    assert out["profile"]["games"]["hsr"]["script_mcp_allow_raw_input"] is False
    assert out["profile"]["games"]["ef"]["script_mcp_url"] == ""
    assert resolve_script_mcp(tmp_path, "hsr") == ("http://127.0.0.1:23199/mcp", False)
    assert resolve_script_mcp(tmp_path, "ef") == ("", False)
    assert resolve_script_mcp(tmp_path, "ww") == ("", False)

    summary = configured_targets_summary(tmp_path)
    assert summary["hsr"]["script_mcp_configured"] is True
    assert summary["ef"]["script_mcp_configured"] is False

    readiness = inspect_profile_readiness(tmp_path, build_profile(["hsr"], script_mcp_overrides={"hsr": "http://127.0.0.1:23199/mcp"}))
    assert readiness["script_mcps"]["hsr"]["configured"] is True
    sra_check = next(c for c in readiness["checks"] if c["component"] == "sra")
    assert sra_check["yomori_managed_recommended"] is True
    assert sra_check["script_mcp_configured"] is True


def test_script_mcp_empty_unconfigured_and_live_streamable_http_bridge(
    monkeypatch: pytest.MonkeyPatch,
    tmp_path: Path,
) -> None:
    calls: list[tuple[str, dict[str, Any]]] = []
    mock_script = FastMCP("mock-sra", stateless_http=True, json_response=True)

    @mock_script.tool(annotations=ToolAnnotations(readOnlyHint=True))
    def sra_task_list() -> dict[str, Any]:
        calls.append(("sra_task_list", {}))
        return {"tasks": ["dispatch", "mail"]}

    @mock_script.tool()
    def sra_task_single(task: str) -> dict[str, Any]:
        calls.append(("sra_task_single", {"task": task}))
        return {"started": True, "task": task}

    @mock_script.tool(annotations=ToolAnnotations(readOnlyHint=True))
    def analyze_screen() -> list[Any]:
        calls.append(("analyze_screen", {}))
        return [
            TextContent(type="text", text="scene=lobby"),
            ImageContent(type="image", data="AAAA", mimeType="image/png"),
            EmbeddedResource(
                type="resource",
                resource=BlobResourceContents(uri="file:///frame.png", mimeType="image/png", blob="BBBB"),
            ),
        ]

    @mock_script.tool()
    def sra_click_point(x: int, y: int) -> str:
        calls.append(("sra_click_point", {"x": x, "y": y}))
        return "clicked"

    @mock_script.tool(annotations=ToolAnnotations(readOnlyHint=True))
    def sra_screenshot() -> str:
        calls.append(("sra_screenshot", {}))
        return "raw-img"

    @mock_script.tool()
    def sra_operator_call(method: str) -> str:
        calls.append(("sra_operator_call", {"method": method}))
        return method

    port = _free_port()
    app = mock_script.streamable_http_app()
    config = uvicorn.Config(app, host="127.0.0.1", port=port, log_level="error")
    uv_server = uvicorn.Server(config)
    thread = threading.Thread(target=uv_server.run, daemon=True)
    thread.start()

    deadline = time.monotonic() + 8.0
    while not uv_server.started and time.monotonic() < deadline:
        time.sleep(0.05)
    assert uv_server.started

    try:
        endpoint = f"http://127.0.0.1:{port}/mcp"
        prof = build_profile(
            ["hsr", "ef"],
            target_overrides={"hsr": "SlotA", "ef": "SlotB"},
            channel_id_overrides={"hsr": "chan-hsr-1"},
            script_mcp_overrides={"hsr": endpoint},
        )
        save_profile(tmp_path, prof)
        srv = game_mcp.create_server(tmp_path, yomori_url="")

        async def scenario() -> None:
            # 1) Unconfigured game returns empty tools cleanly
            ef_tools = _unpack(await srv.call_tool("script_mcp_tools", {"game": "ef"}))
            assert ef_tools["configured"] is False
            assert ef_tools["online"] is False
            assert ef_tools["tools"] == []
            with pytest.raises(Exception, match="no script MCP configured"):
                await srv.call_tool("script_mcp_call", {"game": "ef", "tool": "anything"})

            # 2) Configured game discovers high-level tools and filters raw capture/input primitives
            hsr_tools = _unpack(await srv.call_tool("script_mcp_tools", {"game": "hsr"}))
            assert hsr_tools["configured"] is True and hsr_tools["online"] is True
            visible_names = {t["name"] for t in hsr_tools["tools"]}
            assert visible_names == {"sra_task_list", "sra_task_single", "analyze_screen"}
            assert hsr_tools["filtered_tools"] == ["sra_click_point", "sra_operator_call", "sra_screenshot"]

            # 3) Raw input/capture tools are rejected before hitting the upstream server
            for raw_tool in ("sra_click_point", "sra_screenshot", "sra_operator_call"):
                with pytest.raises(Exception, match="blocked as a low-level input/capture primitive"):
                    await srv.call_tool("script_mcp_call", {"game": "hsr", "tool": raw_tool, "arguments": {}})
            assert calls == []

            # 4) Read-only high-level tool succeeds even while window lease is held (and omits raw image base64)
            lock_dir = window_lock_dir(tmp_path)
            with WindowLease(lock_dir, "yomori:chan-hsr-1"):
                ro_res = _unpack(await srv.call_tool("script_mcp_call", {"game": "hsr", "tool": "analyze_screen"}))
                assert ro_res["read_only"] is True
                assert ro_res["lease_window_id"] is None
                assert ro_res["content"][0]["text"] == "scene=lobby"
                assert ro_res["content"][1]["omitted"] is True
                assert ro_res["content"][2]["type"] == "resource"
                assert ro_res["content"][2]["omitted"] is True

                # 5) Mutating high-level tool is refused while window lease is busy
                with pytest.raises(Exception, match="active input owner"):
                    await srv.call_tool(
                        "script_mcp_call",
                        {"game": "hsr", "tool": "sra_task_single", "arguments": {"task": "dispatch"}},
                    )

            # 6) Mutating high-level tool succeeds once lease is free
            mut_res = _unpack(
                await srv.call_tool(
                    "script_mcp_call",
                    {"game": "hsr", "tool": "sra_task_single", "arguments": {"task": "dispatch"}},
                )
            )
            assert mut_res["read_only"] is False
            assert mut_res["lease_window_id"] == "yomori:chan-hsr-1"
            assert mut_res["frame_cache_cleared"] is True
            assert "async_note" in mut_res
            assert mut_res["structured"] == {"started": True, "task": "dispatch"}

            # 7) game_targets reports per-game script_mcps status cleanly
            targets = _unpack(await srv.call_tool("game_targets", {}))
            assert targets["script_mcps"]["ef"] == {"configured": False, "online": False}
            assert targets["script_mcps"]["hsr"]["online"] is True
            assert targets["script_mcps"]["hsr"]["tool_count"] == 3
            assert targets["script_mcps"]["hsr"]["filtered_count"] == 3

            # 8) Opt-in allow_raw_input unlocks raw tools for that game only
            prof_raw = build_profile(
                ["hsr"],
                target_overrides={"hsr": "SlotA"},
                channel_id_overrides={"hsr": "chan-hsr-1"},
                script_mcp_overrides={"hsr": endpoint},
                script_mcp_allow_raw_games=["hsr"],
            )
            save_profile(tmp_path, prof_raw)
            hsr_raw_tools = _unpack(await srv.call_tool("script_mcp_tools", {"game": "hsr"}))
            assert hsr_raw_tools["filtered_tools"] == []
            assert "sra_click_point" in {t["name"] for t in hsr_raw_tools["tools"]}

            # 9) Game with script_mcp_url but NO concrete target/channel_id: read-only works, mutating refused
            prof_unbound = build_profile(
                ["hsr"],
                script_mcp_overrides={"hsr": endpoint},
            )
            save_profile(tmp_path, prof_unbound)
            ro_unbound = _unpack(await srv.call_tool("script_mcp_call", {"game": "hsr", "tool": "analyze_screen"}))
            assert ro_unbound["read_only"] is True
            with pytest.raises(Exception, match="verifiable canonical target"):
                await srv.call_tool(
                    "script_mcp_call",
                    {"game": "hsr", "tool": "sra_task_single", "arguments": {"task": "dispatch"}},
                )

            # 9b) Yomori alias target without channel_id when yomori_status is unavailable: read-only works, mutating refused
            prof_alias_only = build_profile(
                ["hsr"],
                target_overrides={"hsr": "UnverifiedAlias"},
                script_mcp_overrides={"hsr": endpoint},
            )
            save_profile(tmp_path, prof_alias_only)
            ro_alias = _unpack(await srv.call_tool("script_mcp_call", {"game": "hsr", "tool": "analyze_screen"}))
            assert ro_alias["read_only"] is True
            with pytest.raises(Exception, match="verifiable canonical target"):
                await srv.call_tool(
                    "script_mcp_call",
                    {"game": "hsr", "tool": "sra_task_single", "arguments": {"task": "dispatch"}},
                )

            # 10) When target IS already the canonical ID and yomori_status resolves it, ignore stale profile channel_id
            prof_canonical = build_profile(
                ["hsr"],
                target_overrides={"hsr": "canon-live-id"},
                channel_id_overrides={"hsr": "stale-old-id"},
                script_mcp_overrides={"hsr": endpoint},
            )
            save_profile(tmp_path, prof_canonical)
            monkeypatch.setattr(
                game_mcp,
                "call_mcp",
                lambda name, _args, **_kw: (
                    {
                        "structuredContent": {
                            "queue": {"isRunning": False},
                            "channels": [{"id": "canon-live-id", "name": "ChannelB"}],
                        }
                    }
                    if name == "yomori_status"
                    else {"structuredContent": {}}
                ),
            )
            srv_with_yomori = game_mcp.create_server(tmp_path, yomori_url="http://127.0.0.1:23100/mcp/")
            canon_res = _unpack(
                await srv_with_yomori.call_tool(
                    "script_mcp_call",
                    {"game": "hsr", "tool": "sra_task_single", "arguments": {"task": "mail"}},
                )
            )
            assert canon_res["lease_window_id"] == "yomori:canon-live-id"

            # 11) When Yomori daily queue is running (or status unavailable), mutating script_mcp_call on a Yomori
            #     target MUST fail closed inside the canonical lease before reaching the upstream script MCP server.
            calls_before = len(calls)
            queue_probe = {"lease_held": False, "count": 0}

            def busy_status(name: str, _args: dict[str, Any], **_kw: Any) -> dict[str, Any]:
                if name == "yomori_status":
                    queue_probe["count"] += 1
                    if queue_probe["count"] >= 2:
                        try:
                            with WindowLease(lock_dir, "yomori:canon-live-id"):
                                pass
                        except RuntimeError:
                            queue_probe["lease_held"] = True
                    return {
                        "structuredContent": {
                            "queue": {"isRunning": True, "currentTask": "SRA每日"},
                            "channels": [{"id": "canon-live-id", "name": "ChannelB"}],
                        }
                    }
                return {"structuredContent": {}}

            monkeypatch.setattr(game_mcp, "call_mcp", busy_status)
            # Read-only tool succeeds WITHOUT making any yomori_status RPC!
            ro_during_queue = _unpack(
                await srv_with_yomori.call_tool("script_mcp_call", {"game": "hsr", "tool": "analyze_screen"})
            )
            assert ro_during_queue["read_only"] is True
            assert queue_probe["count"] == 0
            # Mutating tool is blocked before hitting upstream
            calls_before_mut = len(calls)
            queue_probe["count"] = 0
            with pytest.raises(Exception, match="Yomori daily task queue is currently running"):
                await srv_with_yomori.call_tool(
                    "script_mcp_call",
                    {"game": "hsr", "tool": "sra_task_single", "arguments": {"task": "dispatch"}},
                )
            assert queue_probe["lease_held"] is True
            assert len(calls) == calls_before_mut

            # Status unavailable also fails closed for mutating script_mcp_call (using configured channel_id)
            monkeypatch.setattr(
                game_mcp,
                "call_mcp",
                lambda *_a, **_kw: (_ for _ in ()).throw(ConnectionRefusedError("yomori down")),
            )
            with pytest.raises(Exception, match="cannot confirm Yomori daily task queue is idle"):
                await srv_with_yomori.call_tool(
                    "script_mcp_call",
                    {"game": "hsr", "tool": "sra_task_single", "arguments": {"task": "dispatch"}},
                )
            assert len(calls) == calls_before_mut
            assert calls_before_mut > calls_before

        asyncio.run(scenario())
    finally:
        uv_server.should_exit = True
        thread.join(timeout=5.0)


def test_script_mcp_transport_blocks_redirects_and_oversized_responses(monkeypatch: pytest.MonkeyPatch) -> None:
    mode = {"kind": "redirect"}

    class Handler(BaseHTTPRequestHandler):
        def do_POST(self) -> None:  # noqa: N802
            length = int(self.headers.get("Content-Length", "0"))
            if length > 0:
                self.rfile.read(length)
            if mode["kind"] == "redirect":
                self.send_response(302)
                self.send_header("Location", "http://example.invalid/steal")
                self.end_headers()
            elif mode["kind"] == "gzip":
                body = b"not-even-used"
                self.send_response(200)
                self.send_header("Content-Type", "application/json")
                self.send_header("Content-Encoding", "gzip")
                self.send_header("Content-Length", str(len(body)))
                self.end_headers()
                self.wfile.write(body)
            else:
                body = b'{"jsonrpc":"2.0","id":1,"result":{"pad":"' + (b"Z" * 4096) + b'"}}'
                self.send_response(200)
                self.send_header("Content-Type", "application/json")
                self.send_header("Content-Length", str(len(body)))
                self.end_headers()
                self.wfile.write(body)

        def log_message(self, _fmt: str, *_args) -> None:
            return

    server = HTTPServer(("127.0.0.1", 0), Handler)
    endpoint = f"http://127.0.0.1:{server.server_address[1]}/mcp"
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    try:
        mode["kind"] = "redirect"
        with pytest.raises(BaseException) as redir_exc:
            asyncio.run(script_mcp.list_script_tools(endpoint, timeout=3.0))
        assert "redirect is disallowed" in script_mcp.format_script_mcp_error(redir_exc.value)

        mode["kind"] = "gzip"
        with pytest.raises(BaseException) as gzip_exc:
            asyncio.run(script_mcp.list_script_tools(endpoint, timeout=3.0))
        assert "Content-Encoding" in script_mcp.format_script_mcp_error(gzip_exc.value)

        mode["kind"] = "oversized"
        monkeypatch.setattr(script_mcp, "MAX_SCRIPT_MCP_RESPONSE_BYTES", 512)
        with pytest.raises(BaseException) as size_exc:
            asyncio.run(script_mcp.list_script_tools(endpoint, timeout=3.0))
        assert "exceeded 512 bytes" in script_mcp.format_script_mcp_error(size_exc.value)
    finally:
        server.shutdown()
        server.server_close()
        thread.join(timeout=2.0)


@pytest.mark.parametrize("profile", ["missing", "empty", "channel_only"])
def test_daily_tasks_forwards_only_list_and_stop(monkeypatch, tmp_path, profile):
    if profile != "missing":
        games = ["hsr"] if profile == "channel_only" else []
        save_profile(tmp_path, build_profile(games) if games else UserProfile())
    calls = []

    def manage(action, **kwargs):
        calls.append((action, kwargs["channel"]))
        if action == "list":
            return {"tasks": [{"name": "unapproved global task"}]}
        assert action == "stop"
        return {"stopped": True, "isRunning": False}

    monkeypatch.setattr(game_mcp, "manage_tasks", manage)
    monkeypatch.setattr(game_mcp, "call_mcp", lambda *a, **kw: pytest.fail("refusal never reads the controller"))
    srv = game_mcp.create_server(tmp_path, yomori_url="http://127.0.0.1:23100/mcp/")
    disabled = game_mcp.create_server(tmp_path, yomori_url="")

    async def scenario():
        assert _unpack(await disabled.call_tool("daily_tasks", {"action": "list"}))["status"] == "not_enabled"
        assert _unpack(await srv.call_tool("daily_tasks", {"action": "list", "channel": "ChannelB"}))["tasks"]
        for act in ("start", " StArT "):
            with pytest.raises(Exception, match="use daily_plan and daily_run"):
                await srv.call_tool("daily_tasks", {"action": act, "task": "SRA每日"})
        for act in ("enable", "disable"):
            with pytest.raises(Exception, match="atomic conditional writes"):
                await srv.call_tool("daily_tasks", {"action": act, "task": "1"})
        with WindowLease(window_lock_dir(tmp_path), "yomori:daily-queue"):
            assert _unpack(await srv.call_tool("daily_tasks", {"action": "stop"}))["stopped"]

    asyncio.run(scenario())
    assert calls == [("list", "ChannelB"), ("stop", "")]
    assert not list(tmp_path.rglob("receipt.json"))
    assert not list(tmp_path.rglob("yomori_queue_handoff.json"))


def _queue_test_pack(tmp_path: Path) -> None:
    from PIL import Image

    from savemyliver.catalog.scaffold import scaffold
    from savemyliver.knowledge.ui_templates import save_candidate

    pkg = Path(scaffold(tmp_path, "hsr", "example-event", "Queue guard")["path"])
    image = Image.new("RGB", (160, 120))
    image.paste("white", (44, 44, 52, 52))
    save_candidate(tmp_path, "hsr.example-event", "done", image, [40, 40, 16, 16], {}, in_pack=True)
    (pkg / "graph.yaml").write_text(
        "entry: done\nnodes:\n  done:\n    match: {template: done, search_xywh: [0, 0, 160, 120]}\n"
        "    action: {kind: none}\n    terminal: true\n", encoding="utf-8",
    )


def test_event_run_rejects_when_yomori_daily_queue_is_running(
    monkeypatch: pytest.MonkeyPatch,
    tmp_path: Path,
) -> None:
    _queue_test_pack(tmp_path)
    observed = {"count": 0}
    status_calls = {"count": 0, "lease_held_on_second": False}
    lock_dir = window_lock_dir(tmp_path)

    def fake_observe(*_args, **_kwargs):
        observed["count"] += 1
        raise AssertionError("observe_channel must not run while Yomori daily queue is active")

    def fake_call_mcp(name: str, _args: dict[str, Any], **_kw: Any) -> dict[str, Any]:
        if name == "yomori_status":
            status_calls["count"] += 1
            if status_calls["count"] == 1:
                # Idle before lock acquisition (simulates TOCTOU window where daily_tasks starts before lock)
                return {
                    "structuredContent": {
                        "queue": {"isRunning": False, "currentTask": "-", "statusText": "空闲"},
                        "channels": [{"id": "c-hsr", "name": "ChannelB"}],
                    }
                }
            # Second status check MUST occur while holding the canonical WindowLease
            try:
                with WindowLease(lock_dir, "yomori:c-hsr"):
                    pass
            except RuntimeError:
                status_calls["lease_held_on_second"] = True
            return {
                "structuredContent": {
                    "queue": {"isRunning": True, "currentTask": "SRA每日", "statusText": "运行中"},
                    "channels": [{"id": "c-hsr", "name": "ChannelB"}],
                }
            }
        return {"structuredContent": {}}

    monkeypatch.setattr(game_mcp, "observe_channel", fake_observe)
    monkeypatch.setattr(game_mcp, "call_mcp", fake_call_mcp)
    srv = game_mcp.create_server(tmp_path, yomori_url="http://127.0.0.1:23100/mcp/")
    with pytest.raises(Exception, match="Yomori daily task queue is currently running"):
        asyncio.run(srv.call_tool("event_run", {"event_id": "hsr.example-event", "target": "ChannelB"}))
    assert status_calls["count"] == 2
    assert status_calls["lease_held_on_second"] is True
    assert observed["count"] == 0


def test_event_run_fails_closed_when_yomori_status_unavailable_or_missing_queue(
    monkeypatch: pytest.MonkeyPatch,
    tmp_path: Path,
) -> None:
    _queue_test_pack(tmp_path)
    observed = {"count": 0}

    def fake_observe(*_args, **_kwargs):
        observed["count"] += 1
        raise AssertionError("observe_channel must not run when Yomori queue status cannot be verified")

    monkeypatch.setattr(game_mcp, "observe_channel", fake_observe)
    srv = game_mcp.create_server(tmp_path, yomori_url="http://127.0.0.1:23100/mcp/")

    # 1) yomori_status raises ConnectionRefusedError / timeout -> fail closed
    monkeypatch.setattr(
        game_mcp,
        "call_mcp",
        lambda *_a, **_kw: (_ for _ in ()).throw(ConnectionRefusedError("yomori timeout")),
    )
    with pytest.raises(Exception, match="cannot confirm Yomori daily task queue is idle"):
        asyncio.run(srv.call_tool("event_run", {"event_id": "hsr.example-event", "target": "ChannelB"}))
    assert observed["count"] == 0

    # 2) yomori_status omits boolean queue.isRunning -> fail closed
    monkeypatch.setattr(
        game_mcp,
        "call_mcp",
        lambda name, _args, **_kw: (
            {"structuredContent": {"channels": [{"id": "c-hsr", "name": "ChannelB"}]}}
            if name == "yomori_status"
            else {"structuredContent": {}}
        ),
    )
    with pytest.raises(Exception, match="did not report boolean queue.isRunning"):
        asyncio.run(srv.call_tool("event_run", {"event_id": "hsr.example-event", "target": "ChannelB"}))
    assert observed["count"] == 0


def test_pending_conditional_handoff_survives_unbound_stop_and_blocks_inputs(
    monkeypatch: pytest.MonkeyPatch,
    tmp_path: Path,
) -> None:
    _queue_test_pack(tmp_path)

    script_calls: list[str] = []
    mock_script = FastMCP("mock-handoff-sra", stateless_http=True, json_response=True)

    @mock_script.tool()
    def sra_task_single(task: str) -> dict[str, Any]:
        script_calls.append(task)
        return {"started": True, "task": task}

    port = _free_port()
    uv_server = uvicorn.Server(uvicorn.Config(mock_script.streamable_http_app(), host="127.0.0.1", port=port, log_level="error"))
    thread = threading.Thread(target=uv_server.run, daemon=True)
    thread.start()
    deadline = time.monotonic() + 8.0
    while not uv_server.started and time.monotonic() < deadline:
        time.sleep(0.05)
    assert uv_server.started

    try:
        endpoint = f"http://127.0.0.1:{port}/mcp"
        prof = build_profile(
            ["hsr"],
            target_overrides={"hsr": "ChannelB"},
            channel_id_overrides={"hsr": "c-hsr"},
            script_mcp_overrides={"hsr": endpoint},
        )
        save_profile(tmp_path, prof)

        observed = {"count": 0}
        monkeypatch.setattr(
            game_mcp,
            "observe_channel",
            lambda *_a, **_kw: (_ for _ in ()).throw(AssertionError("observe_channel must not run during pending handoff")),
        )
        monkeypatch.setattr(
            game_mcp,
            "manage_tasks",
            lambda action="list", **_kw: (
                {"isRunning": False, "tasks": [{"index": 1, "name": "SRA", "enabled": True, "channelId": "c-hsr"}]}
                if action == "list"
                else ({"started": True, "isRunning": False} if action == "start" else {"stopped": True})
            ),
        )
        # yomori_status keeps reporting isRunning=False past the handoff poll timeout
        monkeypatch.setattr(
            game_mcp,
            "call_mcp",
            lambda name, _args, **_kw: (
                {"structuredContent": {"queue": {"isRunning": False}, "channels": [{"id": "c-hsr", "name": "ChannelB"}]}}
                if name == "yomori_status"
                else {"structuredContent": {}}
            ),
        )
        srv = game_mcp.create_server(tmp_path, yomori_url="http://127.0.0.1:23100/mcp/")

        async def scenario() -> None:
            sentinel = window_lock_dir(tmp_path) / "yomori_queue_handoff.json"
            sentinel.parent.mkdir(parents=True, exist_ok=True)
            sentinel.write_text('{"operation_id":"pending"}', encoding="utf8")

            async def blocked():
                with pytest.raises(Exception, match="start handoff is still pending"):
                    await srv.call_tool("event_run", {"event_id": "hsr.example-event", "target": "ChannelB"})
                with pytest.raises(Exception, match="start handoff is still pending"):
                    await srv.call_tool("script_mcp_call", {"game": "hsr", "tool": "sra_task_single",
                                                           "arguments": {"task": "mail"}})

            await blocked()
            assert observed["count"] == 0 and not script_calls
            with pytest.raises(Exception, match="use daily_plan and daily_run"):
                await srv.call_tool("daily_tasks", {"action": "start"})
            assert sentinel.is_file()

            def stop_not_confirmed(action, **kwargs):
                assert action == "stop"
                return {"stopped": False, "isRunning": False}

            monkeypatch.setattr(game_mcp, "manage_tasks", stop_not_confirmed)
            assert not _unpack(await srv.call_tool("daily_tasks", {"action": "stop"}))["stopped"]
            assert sentinel.is_file()
            await blocked()
            monkeypatch.setattr(game_mcp, "manage_tasks",
                                lambda action, **kw: {"stopped": action == "stop", "isRunning": False})
            assert _unpack(await srv.call_tool("daily_tasks", {"action": "stop"}))["stopped"]
            assert sentinel.exists()
            await blocked()
            assert not script_calls
            # Simulate an operator resolving the old, identity-less journal outside the tool.
            sentinel.unlink()
            ok = _unpack(await srv.call_tool("script_mcp_call", {"game": "hsr", "tool": "sra_task_single",
                                                                "arguments": {"task": "mail"}}))
            assert ok["structured"] == {"started": True, "task": "mail"}
            assert script_calls == ["mail"]

        asyncio.run(scenario())
    finally:
        uv_server.should_exit = True
        thread.join(timeout=5.0)


def test_game_act_rejects_fresh_frame_while_yomori_daily_queue_is_running(
    monkeypatch: pytest.MonkeyPatch,
    tmp_path: Path,
) -> None:
    import io

    from PIL import Image

    img = Image.new("RGB", (120, 80), (15, 25, 35))
    buf = io.BytesIO()
    img.save(buf, format="PNG")
    raw_png = buf.getvalue()

    dispatched: list[tuple[str, dict[str, Any]]] = []
    lock_dir = window_lock_dir(tmp_path)
    lease_held_during_check = {"held": False}

    monkeypatch.setattr(
        game_mcp,
        "observe_channel",
        lambda *_a, **_kw: (raw_png, {"channelId": "aa000001", "channelName": "ChannelA", "width": 120, "height": 80, "frameSeq": 1}),
    )

    def fake_call_mcp(name: str, args: dict[str, Any], **_kw: Any) -> dict[str, Any]:
        if name == "yomori_status":
            try:
                with WindowLease(lock_dir, "yomori:aa000001"):
                    pass
            except RuntimeError:
                lease_held_during_check["held"] = True
            return {
                "structuredContent": {
                    "queue": {"isRunning": True, "currentTask": "SRA每日"},
                    "channels": [{"id": "aa000001", "name": "ChannelA"}],
                }
            }
        dispatched.append((name, dict(args)))
        return {"structuredContent": {"dispatched": True}}

    monkeypatch.setattr(game_mcp, "call_mcp", fake_call_mcp)
    srv = game_mcp.create_server(tmp_path, yomori_url="http://127.0.0.1:23100/mcp/")

    async def scenario() -> None:
        obs = await srv.call_tool("game_observe", {"target": "ChannelA"})
        blocks = obs[0] if isinstance(obs, tuple) else obs
        fid = json.loads(blocks[0].text)["frame_id"]
        with pytest.raises(Exception, match="Yomori daily task queue is currently running"):
            await srv.call_tool("game_act", {"frame_id": fid, "action": "click", "x": 40, "y": 20, "observe_after_ms": 0})

    asyncio.run(scenario())
    assert lease_held_during_check["held"] is True
    assert dispatched == []


def test_game_act_rejects_frames_captured_during_queue_or_across_process_queue_cycle(
    monkeypatch: pytest.MonkeyPatch,
    tmp_path: Path,
) -> None:
    import io

    from PIL import Image

    img = Image.new("RGB", (120, 80), (15, 25, 35))
    buf = io.BytesIO()
    img.save(buf, format="PNG")
    raw_png = buf.getvalue()

    dispatched: list[tuple[str, dict[str, Any]]] = []
    queue_state = {"running": True}

    monkeypatch.setattr(
        game_mcp,
        "observe_channel",
        lambda *_a, **_kw: (raw_png, {"channelId": "aa000001", "channelName": "ChannelA", "width": 120, "height": 80, "frameSeq": 1}),
    )

    def fake_call_mcp(name: str, args: dict[str, Any], **_kw: Any) -> dict[str, Any]:
        if name == "yomori_status":
            return {
                "structuredContent": {
                    "queue": {"isRunning": queue_state["running"]},
                    "channels": [{"id": "aa000001", "name": "ChannelA"}],
                }
            }
        dispatched.append((name, dict(args)))
        return {"structuredContent": {"dispatched": True}}

    def fake_manage_tasks(action: str = "list", **_kw: Any) -> dict[str, Any]:
        if action == "list":
            return {"isRunning": queue_state["running"], "tasks": [{"index": 1, "name": "SRA", "enabled": True, "channelId": "aa000001"}]}
        if action == "start":
            queue_state["running"] = True
            return {"started": True, "isRunning": True}
        if action == "stop":
            queue_state["running"] = False
            return {"stopped": True, "isRunning": False}
        return {"ok": True}

    monkeypatch.setattr(game_mcp, "call_mcp", fake_call_mcp)
    monkeypatch.setattr(game_mcp, "manage_tasks", fake_manage_tasks)

    # Two independent MCP server instances sharing the same repository root (simulates Process A & Process B)
    srv_a = game_mcp.create_server(tmp_path, yomori_url="http://127.0.0.1:23100/mcp/")
    srv_b = game_mcp.create_server(tmp_path, yomori_url="http://127.0.0.1:23100/mcp/")

    async def scenario() -> None:
        # Case 1: Frame captured while queue is running; queue finishes naturally -> old frame MUST be rejected!
        queue_state["running"] = True
        obs_busy = await srv_a.call_tool("game_observe", {"target": "ChannelA"})
        fid_busy = json.loads((obs_busy[0] if isinstance(obs_busy, tuple) else obs_busy)[0].text)["frame_id"]
        queue_state["running"] = False
        with pytest.raises(Exception, match="captured while Yomori daily task queue was active"):
            await srv_a.call_tool("game_act", {"frame_id": fid_busy, "action": "click", "x": 40, "y": 20, "observe_after_ms": 0})

        # Case 2: Server A observes while idle; Server B runs start+stop; Server A tries to act with its old frame -> MUST be rejected!
        queue_state["running"] = False
        obs_idle = await srv_a.call_tool("game_observe", {"target": "ChannelA"})
        fid_old = json.loads((obs_idle[0] if isinstance(obs_idle, tuple) else obs_idle)[0].text)["frame_id"]
        queue_state["running"] = True  # External manual queue, never a legacy MCP launch.
        await srv_b.call_tool("daily_tasks", {"action": "stop"})
        with pytest.raises(Exception, match="invalidated by a Yomori daily queue cycle"):
            await srv_a.call_tool("game_act", {"frame_id": fid_old, "action": "click", "x": 40, "y": 20, "observe_after_ms": 0})

        # Re-observing after the queue cycle completes succeeds normally
        obs_fresh = await srv_a.call_tool("game_observe", {"target": "ChannelA"})
        fid_fresh = json.loads((obs_fresh[0] if isinstance(obs_fresh, tuple) else obs_fresh)[0].text)["frame_id"]
        await srv_a.call_tool("game_act", {"frame_id": fid_fresh, "action": "click", "x": 40, "y": 20, "observe_after_ms": 0})

    asyncio.run(scenario())
    assert len(dispatched) == 1
    assert dispatched[0][0] == "yomori_input"
