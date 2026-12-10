from __future__ import annotations

import importlib.util
import json
import subprocess
import sys
import threading
from pathlib import Path
from typing import Any

import pytest

ROOT = Path(__file__).resolve().parents[1]
_SPEC = importlib.util.spec_from_file_location("daily_runner", ROOT / "tools/daily_runner.py")
assert _SPEC is not None and _SPEC.loader is not None
daily_runner = importlib.util.module_from_spec(_SPEC)
sys.modules[_SPEC.name] = daily_runner
_SPEC.loader.exec_module(daily_runner)


class FakeHud(daily_runner.HudReporter):
    def __init__(self) -> None:
        self.updates: list[dict[str, Any]] = []
        self.clears: list[str] = []

        def _caller(_url: str, tool: str, args: dict[str, Any]) -> dict[str, Any]:
            if tool == "hud_update":
                self.updates.append(dict(args))
            elif tool == "hud_clear":
                self.clears.append(str(args.get("agent", "")))
            return {}

        super().__init__("http://127.0.0.1:23150/mcp/", enabled=True, caller=_caller)


def test_build_daily_plan_reads_local_profile_and_skips_placeholders(tmp_path: Path) -> None:
    local_dir = tmp_path / "local"
    local_dir.mkdir()
    (local_dir / "profile.yaml").write_text(
        """endpoints:
  yomori_url: http://127.0.0.1:23100/mcp/
  rustdesk_url: http://127.0.0.1:59940/mcp
games:
  hsr:
    enabled: true
    backend: yomori
    target: ChannelB
    channel_id: ch_b
  zzz:
    enabled: true
    backend: yomori
    target: yomori:<channel>
  ef:
    enabled: true
    backend: yomori
    target: yomori:ChannelA
    channel_id: ch_a
  ww:
    enabled: true
    backend: rustdesk
    target: rustdesk:987654321
""",
        encoding="utf-8",
    )

    plan = daily_runner.build_daily_plan(tmp_path)
    assert plan.yomori_games == ["hsr", "ef"]
    assert plan.yomori_channels == ["ch_b", "ch_a"]
    assert plan.ww_enabled is True
    assert plan.ww_peer_id == "987654321"
    assert plan.yomori_url == "http://127.0.0.1:23100/mcp/"
    assert plan.rustdesk_url == "http://127.0.0.1:59940/mcp"


def test_parse_progress_fraction_and_stuck_idle_detection() -> None:
    assert daily_runner.parse_progress_fraction("合计 2 / 3") == (2, 3)
    assert daily_runner.parse_progress_fraction("1 / 4") == (1, 4)
    assert daily_runner.parse_progress_fraction("invalid", fallback_total=3) == (0, 3)

    stuck_queue = {"isRunning": True, "currentTask": "－", "progress": "合计 2 / 3"}
    idle_tasks = [{"name": "Task 1", "enabled": True, "badge": "空闲"}]
    running_tasks = [{"name": "Task 1", "enabled": True, "badge": "执行中"}]

    assert daily_runner.is_stuck_idle_queue(stuck_queue, idle_tasks) is True
    assert daily_runner.is_stuck_idle_queue(stuck_queue, running_tasks) is False
    assert daily_runner.is_stuck_idle_queue({"isRunning": True, "currentTask": "Task 1"}, idle_tasks) is False
    assert daily_runner.is_stuck_idle_queue({"isRunning": False, "currentTask": "－"}, idle_tasks) is False


def test_run_yomori_daily_resets_stuck_queue_and_completes() -> None:
    plan = daily_runner.DailyPlan(
        yomori_url="http://127.0.0.1:23100/mcp/",
        rustdesk_url="http://127.0.0.1:59940/mcp",
        yomori_games=["ef", "hsr"],
        yomori_channels=["ch_a", "ch_b"],
    )
    hud = FakeHud()
    calls: list[tuple[str, dict[str, Any]]] = []
    state = {"phase": 0}
    clock = {"now": 0.0}

    def fake_sleep(dt: float) -> None:
        clock["now"] += dt

    def fake_mcp(_url: str, tool: str, args: dict[str, Any]) -> dict[str, Any]:
        calls.append((tool, dict(args)))
        if tool == "yomori_status":
            if state["phase"] == 0:
                return {
                    "controlAllowed": True,
                    "channels": [
                        {"id": "ch_a", "name": "A", "state": "Connected", "agentOnline": True},
                        {"id": "ch_b", "name": "B", "state": "Connected", "agentOnline": True},
                    ],
                    "queue": {
                        "isRunning": True,
                        "statusText": "执行中（1 块）",
                        "currentTask": "－",
                        "progress": "合计 2 / 3",
                        "elapsed": "01:54:55",
                    },
                }
            if state["phase"] == 1:
                return {
                    "controlAllowed": True,
                    "channels": [],
                    "queue": {"isRunning": False, "statusText": "已停止", "currentTask": "－", "progress": "0 / 2", "elapsed": "00:00"},
                }
            if state["phase"] == 2:
                state["phase"] = 3
                return {
                    "controlAllowed": True,
                    "channels": [],
                    "queue": {"isRunning": True, "statusText": "执行中（2 块）", "currentTask": "终末地每日", "progress": "合计 1 / 2", "elapsed": "02:15"},
                }
            return {
                "controlAllowed": True,
                "channels": [],
                "queue": {"isRunning": False, "statusText": "已完成", "currentTask": "－", "progress": "合计 2 / 2", "elapsed": "06:40"},
            }
        if tool == "yomori_tasks":
            act = args.get("action")
            if act == "list":
                if state["phase"] == 0:
                    return {
                        "isRunning": True,
                        "currentTask": "－",
                        "progress": "合计 2 / 3",
                        "tasks": [
                            {"index": 1, "name": "终末地每日", "enabled": True, "badge": "空闲"},
                            {"index": 2, "name": "崩铁每日", "enabled": True, "badge": "空闲"},
                        ],
                    }
                if state["phase"] == 3:
                    return {
                        "isRunning": True,
                        "currentTask": "终末地每日",
                        "progress": "合计 1 / 2",
                        "tasks": [
                            {"index": 1, "name": "终末地每日", "enabled": True, "badge": "执行中"},
                            {"index": 2, "name": "崩铁每日", "enabled": True, "badge": "空闲"},
                        ],
                    }
                return {
                    "isRunning": False,
                    "currentTask": "－",
                    "progress": "合计 2 / 2",
                    "tasks": [
                        {"index": 1, "name": "终末地每日", "enabled": True, "badge": "已完成"},
                        {"index": 2, "name": "崩铁每日", "enabled": True, "badge": "已完成"},
                    ],
                }
            if act == "stop":
                state["phase"] = 1
                return {"stopped": True, "isRunning": False}
            if act == "start":
                state["phase"] = 2
                return {"started": True, "isRunning": True, "statusText": "执行中"}
        raise AssertionError(f"Unexpected call: {tool} {args}")

    res = daily_runner.run_yomori_daily(
        plan,
        hud,
        poll_interval=1.0,
        mcp_call=fake_mcp,
        sleep_fn=fake_sleep,
        monotonic_fn=lambda: clock["now"],
    )

    assert res["status"] == "done"
    actions = [args.get("action") for tool, args in calls if tool == "yomori_tasks"]
    assert "stop" in actions and "start" in actions
    assert actions.index("stop") < actions.index("start")
    assert hud.updates[-1]["status"] == "done"
    assert hud.updates[-1]["progress"] == 100


def test_run_yomori_daily_reports_abnormal_failure() -> None:
    plan = daily_runner.DailyPlan(
        yomori_url="http://127.0.0.1:23100/mcp/",
        rustdesk_url="http://127.0.0.1:59940/mcp",
        yomori_games=["hsr"],
        yomori_channels=["ch_b"],
    )
    hud = FakeHud()
    clock = {"now": 0.0}
    step = {"i": 0}

    def fake_mcp(_url: str, tool: str, args: dict[str, Any]) -> dict[str, Any]:
        if tool == "yomori_status":
            if step["i"] == 0:
                return {
                    "channels": [{"id": "ch_b", "name": "B", "state": "Connected"}],
                    "queue": {"isRunning": False, "statusText": "空闲", "currentTask": "－", "progress": "0 / 1", "elapsed": "00:00"},
                }
            return {
                "channels": [],
                "queue": {"isRunning": False, "statusText": "已完成（有异常）", "currentTask": "－", "progress": "0 / 1", "elapsed": "01:10"},
            }
        if tool == "yomori_tasks":
            if args.get("action") == "start":
                step["i"] = 1
                return {"started": True, "isRunning": True}
            badge = "空闲" if step["i"] == 0 else "失败"
            return {"tasks": [{"index": 1, "name": "SRA 崩铁每日", "enabled": True, "badge": badge}]}
        raise AssertionError(tool)

    res = daily_runner.run_yomori_daily(
        plan,
        hud,
        poll_interval=4.0,
        mcp_call=fake_mcp,
        sleep_fn=lambda dt: clock.__setitem__("now", clock["now"] + dt),
        monotonic_fn=lambda: clock["now"],
    )
    assert res["status"] == "error"
    assert "SRA 崩铁每日" in res["error"]
    assert hud.updates[-1]["status"] == "error"


def test_run_ww_daily_skips_gracefully_when_remote_not_connected(tmp_path: Path) -> None:
    engine = tmp_path / "engine"
    (engine / "runtime").mkdir(parents=True)
    (engine / "runtime" / "python.exe").write_bytes(b"")

    plan = daily_runner.DailyPlan(
        yomori_url="http://127.0.0.1:23100/mcp/",
        rustdesk_url="http://127.0.0.1:59940/mcp",
        ww_enabled=True,
        ww_peer_id="123456789",
    )
    hud = FakeHud()
    yomori_done = threading.Event()
    yomori_done.set()
    clock = {"now": 0.0}

    res = daily_runner.run_ww_daily(
        plan,
        hud,
        root=tmp_path,
        ww_mode="execute",
        engine_dir=engine,
        post_yomori_grace=2.0,
        poll_interval=1.0,
        yomori_done_event=yomori_done,
        pid_finder=lambda _port: 4321,
        window_finder=lambda _pid, _peer: None,
        sleep_fn=lambda dt: clock.__setitem__("now", clock["now"] + dt),
        monotonic_fn=lambda: clock["now"],
    )
    assert res["status"] == "skipped"
    assert res["reason"] == "remote_not_connected"
    assert hud.updates[-1]["status"] == "idle"


def test_run_ww_daily_waits_for_background_then_executes(tmp_path: Path) -> None:
    engine = tmp_path / "engine"
    (engine / "runtime").mkdir(parents=True)
    (engine / "runtime" / "python.exe").write_bytes(b"")

    plan = daily_runner.DailyPlan(
        yomori_url="http://127.0.0.1:23100/mcp/",
        rustdesk_url="http://127.0.0.1:59940/mcp",
        ww_enabled=True,
        ww_peer_id="123456789",
    )
    hud = FakeHud()
    clock = {"now": 0.0}
    probes = [
        (100, "123456789@PC - Remote Desktop - RustDeskMCP", True),
        (100, "123456789@PC - Remote Desktop - RustDeskMCP", False),
    ]
    launched_cmds: list[list[str]] = []

    def fake_run(cmd: list[str], **_kwargs: Any) -> subprocess.CompletedProcess[str]:
        launched_cmds.append(list(cmd))
        payload = json.dumps({"outcome": "completed", "input_attempts": 42})
        return subprocess.CompletedProcess(cmd, 0, stdout=f"Evidence: tmp\n{payload}\n", stderr="")

    res = daily_runner.run_ww_daily(
        plan,
        hud,
        root=tmp_path,
        ww_mode="execute",
        engine_dir=engine,
        poll_interval=1.0,
        pid_finder=lambda _port: 9999,
        window_finder=lambda _pid, _peer: probes.pop(0),
        tools_lister=lambda _url: {"open_desktop_session", "desktop_input"},
        subprocess_runner=fake_run,
        sleep_fn=lambda dt: clock.__setitem__("now", clock["now"] + dt),
        monotonic_fn=lambda: clock["now"],
    )

    assert res["status"] == "done"
    assert len(launched_cmds) == 1
    assert "--execute-daily" in launched_cmds[0]
    assert "--window-title" in launched_cmds[0]
    assert "123456789@PC - Remote Desktop - RustDeskMCP" in launched_cmds[0]
    assert any(u["status"] == "waiting" and "后台" in u["title"] for u in hud.updates)
    assert hud.updates[-1]["status"] == "done"
    assert hud.updates[-1]["progress"] == 100


def test_run_yomori_daily_fails_fast_when_stuck_queue_ignores_stop() -> None:
    plan = daily_runner.DailyPlan(
        yomori_url="http://127.0.0.1:23100/mcp/",
        rustdesk_url="http://127.0.0.1:59940/mcp",
        yomori_games=["ef", "hsr"],
        yomori_channels=["ch_a"],
    )
    hud = FakeHud()
    clock = {"now": 0.0}

    def fake_mcp(_url: str, tool: str, args: dict[str, Any]) -> dict[str, Any]:
        if tool == "yomori_status":
            return {
                "channels": [{"id": "ch_a", "name": "A", "state": "Connected", "agentOnline": True}],
                "queue": {
                    "isRunning": True,
                    "statusText": "执行中（1 块）",
                    "currentTask": "－",
                    "progress": "合计 2 / 3",
                    "elapsed": "02:06:12",
                },
            }
        if tool == "yomori_tasks":
            if args.get("action") == "stop":
                return {"stopped": True, "isRunning": True}
            return {
                "isRunning": True,
                "currentTask": "－",
                "tasks": [{"index": 1, "name": "终末地每日", "enabled": True, "badge": "空闲"}],
            }
        raise AssertionError(f"Unexpected call: {tool} {args}")

    res = daily_runner.run_yomori_daily(
        plan,
        hud,
        poll_interval=1.0,
        mcp_call=fake_mcp,
        sleep_fn=lambda dt: clock.__setitem__("now", clock["now"] + dt),
        monotonic_fn=lambda: clock["now"],
    )
    assert res["status"] == "error"
    assert "僵尸挂起" in res["error"]
    assert hud.updates[-1]["status"] == "error"


def test_non_loopback_endpoint_is_rejected() -> None:
    with pytest.raises(ValueError, match="non-loopback"):
        daily_runner.call_jsonrpc("http://192.168.1.10:23100/mcp/", "tools/list")
    with pytest.raises(ValueError, match="non-loopback"):
        daily_runner.call_jsonrpc("http://user:pass@127.0.0.1:23100/mcp/", "tools/list")
    with pytest.raises(ValueError, match="non-loopback"):
        daily_runner.call_jsonrpc("http://127.0.0.1:23100/mcp/?token=1", "tools/list")
