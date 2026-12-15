import asyncio
import json
import threading
from pathlib import Path
from types import SimpleNamespace

import pytest
from PIL import Image

from savemyliver.execution.frame_session import FrameSession
from savemyliver.execution.window_lease import WindowLease, window_lock_dir
from savemyliver.orchestration import live_events, task_status


def test_snapshot_with_spaces_and_unicode_and_interrupted_state(tmp_path: Path, monkeypatch):
    root = tmp_path / "用户 data"
    stamp = 1_000_000
    monkeypatch.setattr(task_status, "now_ms", lambda: stamp)
    run = task_status.TaskRun(root, "zzz.example")
    control = task_status.TaskRun(root, "hsr.example")
    assert run.path.name == f"{run.run_id}.json"
    assert task_status.get_task(root, run.run_id)["status"] == "preparing"
    run.update("running", step="准备\x00窗口", progress=None)
    stored = json.loads(run.path.read_text("utf-8"))
    assert stored["step"] == "准备窗口"
    assert stored["progress"] is None
    assert stored["schema_version"] == 1

    run.update("waiting_user", reason="查看当前画面")
    assert task_status.get_task(root, run.run_id)["needs_user"]
    assert task_status.request_stop(root, run.run_id)["status"] == "not_active"
    with pytest.raises(ValueError, match="invalid task transition"):
        run.update("running")
    assert task_status.request_stop(root, control.run_id)["status"] == "stop_requested"
    assert task_status.request_stop(root, control.run_id)["status"] == "stop_requested"
    assert control.stop_requested()
    control.update("stopping")
    control.update("cancelled")
    assert not control.path.with_suffix(".stop").exists()

    abandoned = task_status.TaskRun(root, "zzz.abandoned")
    stamp += task_status.STALE_AFTER_MS + 1
    assert task_status.get_task(root, abandoned.run_id)["status"] == "interrupted"
    assert not task_status.list_tasks(root, active_only=True)
    assert task_status.request_stop(root, abandoned.run_id)["status"] == "not_active"


def test_heartbeat_deduplicates_and_keeps_latest_step(tmp_path: Path, monkeypatch):
    tick = 100.0
    stamp = 44_000
    monkeypatch.setattr(task_status, "now_ms", lambda: stamp)
    monkeypatch.setattr(task_status.time, "monotonic", lambda: tick)
    run = task_status.TaskRun(tmp_path, "hsr.example")
    run.update("running", step="Entry")
    first = run.path.read_bytes()
    run.update("running", step="Entry")
    assert run.path.read_bytes() == first
    run.update("running", step="Next")
    assert run.path.read_bytes() == first
    tick += 1
    stamp += 1000
    run.heartbeat()
    assert task_status.get_task(tmp_path, run.run_id)["step"] == "Next"
    assert task_status.get_task(tmp_path, run.run_id)["updated_at_ms"] == 45_000
    with pytest.raises(ValueError, match="progress"):
        run.update("running", progress=200)
    with pytest.raises(ValueError, match="run_id"):
        task_status.request_stop(tmp_path, "../not-a-run")


@pytest.mark.parametrize("release_succeeds", [True, False])
def test_run_stop_drains_before_targeted_release_and_keeps_window_lease(tmp_path, monkeypatch, release_succeeds):
    async def exercise():
        session = FrameSession()
        active = task_status.TaskRun(tmp_path, "hsr.target")
        different = task_status.TaskRun(tmp_path, "zzz.other")
        different.update("running", step="Other window")
        entered = threading.Event()
        allow_finish = threading.Event()
        remote_done = threading.Event()
        calls = []

        def blocking_input():
            entered.set()
            allow_finish.wait(3)
            remote_done.set()
            return {"ok": True}

        async def dispatch(target, size, action, *, before_input, **kwargs):
            assert target == "claimed"

            def send():
                before_input()
                return blocking_input()

            return await session.dispatch(send)

        async def capture(target, rect):
            assert target == "claimed" and rect is None
            return Image.new("RGB", (4, 4)), b"", {"channel_id": "claimed"}, None, (4, 4), "yomori:claimed"

        async def release(target):
            assert remote_done.is_set(), "release must wait until in-flight input drains"
            with pytest.raises(RuntimeError, match="active input owner"):
                with WindowLease(window_lock_dir(tmp_path), "yomori:claimed"):
                    pytest.fail("window lease was dropped before release")
            calls.append(target)
            return {"stopped": release_succeeds}

        async def graph(_, event_id, take, act, *, on_step, **kwargs):
            await take()
            on_step("Step 1")
            await act("key", key="Enter")
            pytest.fail("a cancelled graph must not reach its next action")

        async def check_idle(action):
            assert action == "event_run"

        manifest = SimpleNamespace(id="hsr.target", status="draft", compatibility=SimpleNamespace(resolution=(4, 4)),
                                   limits=SimpleNamespace(max_actions=5, timeout_seconds=5))
        monkeypatch.setattr(live_events, "run_event_graph", graph)
        job = asyncio.create_task(live_events.run_live(
            tmp_path, manifest, object(), "claimed", start_node="", max_steps=0, session=session, epoch=0,
            capture=capture, dispatch=dispatch, check_idle=check_idle, read_epoch=lambda: 1,
            task=active, release_input=release,
        ))
        try:
            assert await asyncio.to_thread(entered.wait, 1)
            assert task_status.request_stop(tmp_path, active.run_id)["status"] == "stop_requested"
            for _ in range(50):
                if task_status.get_task(tmp_path, active.run_id)["status"] == "stopping":
                    break
                await asyncio.sleep(0.02)
            assert task_status.get_task(tmp_path, active.run_id)["status"] == "stopping"
            assert not calls and not job.done()
        finally:
            allow_finish.set()
        with pytest.raises(live_events.TaskStopped) as stopped:
            await asyncio.wait_for(job, timeout=2)
        assert stopped.value.release_failed is not release_succeeds
        assert calls == ["claimed"]
        assert session.stop_epoch == 0
        assert task_status.get_task(tmp_path, different.run_id)["status"] == "running"
        assert not different.stop_requested()
        with WindowLease(window_lock_dir(tmp_path), "yomori:claimed"):
            pass

    asyncio.run(exercise())


@pytest.mark.parametrize("request_at", ["matching", "before_dispatch", "worker_admission"])
def test_stop_marker_gates_input_even_without_watcher_tick(tmp_path, monkeypatch, request_at):
    async def exercise():
        session = FrameSession()
        task = task_status.TaskRun(tmp_path, "hsr.target")
        calls = []

        def request():
            assert task_status.request_stop(tmp_path, task.run_id)["status"] == "stop_requested"

        async def capture(target, rect):
            return Image.new("RGB", (4, 4)), b"", {"channel_id": "claimed"}, None, (4, 4), "yomori:claimed"

        async def graph(_, event_id, take, act, *, on_step, **kwargs):
            await take()
            if request_at == "matching":
                # The matcher finished after another local client requested stop.
                request()
            on_step("Matched node")
            if request_at == "before_dispatch":
                request()
            await act("key", key="Enter")
            pytest.fail("a confirmed stop must prevent the next command")

        async def dispatch(target, size, action, *, before_input, **kwargs):
            assert request_at == "worker_admission"

            def send():
                # The command was queued but the HTTP worker had not admitted it.
                request()
                before_input()
                calls.append(("sent", target))

            return await session.dispatch(send)

        async def release(target):
            calls.append(("release", target))
            return {"stopped": True}

        async def check_idle(action):
            assert action == "event_run"

        manifest = SimpleNamespace(id="hsr.target", status="draft", compatibility=SimpleNamespace(resolution=(4, 4)),
                                   limits=SimpleNamespace(max_actions=5, timeout_seconds=5))
        monkeypatch.setattr(live_events, "run_event_graph", graph)
        with pytest.raises(live_events.TaskStopped) as stopped:
            await live_events.run_live(
                tmp_path, manifest, object(), "claimed", start_node="", max_steps=0, session=session, epoch=0,
                capture=capture, dispatch=dispatch, check_idle=check_idle, read_epoch=lambda: 1,
                task=task, release_input=release,
            )
        assert not stopped.value.release_failed
        assert calls == []
        with WindowLease(window_lock_dir(tmp_path), "yomori:claimed"):
            pass

    asyncio.run(exercise())


def test_wall_clock_rollback_rebases_live_heartbeat_without_losing_elapsed_time(tmp_path, monkeypatch):
    wall, tick = 100_000, 10.0
    monkeypatch.setattr(task_status, "now_ms", lambda: wall)
    monkeypatch.setattr(task_status.time, "monotonic", lambda: tick)
    run = task_status.TaskRun(tmp_path, "hsr.target")
    run.update("running")
    wall, tick = 70_000, 15.0
    # Before another heartbeat, an old timestamp far in the future is stale.
    assert task_status.get_task(tmp_path, run.run_id)["status"] == "interrupted"
    run.heartbeat()
    observed = task_status.get_task(tmp_path, run.run_id)
    assert observed["status"] == "running"
    assert (observed["started_at_ms"], observed["updated_at_ms"]) == (65_000, 70_000)
    run.update("cancelled")
    assert task_status.get_task(tmp_path, run.run_id)["finished_at_ms"] == 70_000


def test_active_filter_is_not_hidden_by_recent_completed_runs(tmp_path, monkeypatch):
    import os

    from savemyliver.interfaces.game_mcp import create_server

    run = task_status.TaskRun(tmp_path, "hsr.active")
    run.update("running")
    os.utime(run.path, (1, 1))
    for _ in range(12):
        done = task_status.TaskRun(tmp_path, "zzz.finished")
        done.update("succeeded")
    assert task_status.list_tasks(tmp_path, limit=1)[0]["status"] == "succeeded"
    assert task_status.list_tasks(tmp_path, active_only=True, limit=1)[0]["run_id"] == run.run_id

    server = create_server(tmp_path)
    reply = asyncio.run(server.call_tool("task_status", {"active_only": True, "limit": 1}))
    payload = reply[1] if isinstance(reply, tuple) else json.loads(reply[0].text)
    assert payload["tasks"][0]["run_id"] == run.run_id
    assert payload["scan_truncated"] is False

    monkeypatch.setattr(task_status, "_ACTIVE_SCAN_LIMIT", 4)
    reply = asyncio.run(server.call_tool("task_status", {"active_only": True, "limit": 1}))
    payload = reply[1] if isinstance(reply, tuple) else json.loads(reply[0].text)
    assert payload == {"tasks": [], "scan_truncated": True}


@pytest.mark.parametrize("directory_exists", [False, True])
def test_active_scan_empty_is_not_an_error(tmp_path, directory_exists):
    if directory_exists:
        (tmp_path / "runs/status").mkdir(parents=True)
    assert task_status.scan_tasks(tmp_path, active_only=True) == {"tasks": [], "scan_truncated": False}


@pytest.mark.parametrize("active_only", [True, False])
def test_mcp_reports_directory_permission_failure(tmp_path, monkeypatch, active_only):
    from savemyliver.interfaces.game_mcp import create_server

    directory = tmp_path / "runs/status"
    directory.mkdir(parents=True)
    original = task_status.os.scandir
    server = create_server(tmp_path)

    def denied(path):
        if path == directory:
            raise PermissionError("private directory name")
        return original(path)

    monkeypatch.setattr(task_status.os, "scandir", denied)
    reply = asyncio.run(server.call_tool("task_status", {"active_only": active_only}))
    payload = reply[1] if isinstance(reply, tuple) else json.loads(reply[0].text)
    assert payload == {"tasks": [], "scan_truncated": True, "scan_error": "status_directory_unreadable"}


@pytest.mark.parametrize("failure", ["stat", "read"])
def test_active_scan_reports_incomplete_entries(tmp_path, monkeypatch, failure):
    broken = task_status.TaskRun(tmp_path, "zzz.broken")
    healthy = task_status.TaskRun(tmp_path, "hsr.healthy")
    if failure == "stat":
        original = task_status.os.scandir

        class BrokenEntry:
            name = broken.path.name

            def is_file(self, **kwargs):
                return True

            def stat(self, **kwargs):
                raise PermissionError

        class Scan:
            def __enter__(self):
                with original(broken.path.parent) as entries:
                    return iter([BrokenEntry(), *(e for e in entries if e.name == healthy.path.name)])

            def __exit__(self, *args):
                pass

        monkeypatch.setattr(task_status.os, "scandir", lambda path: Scan())
    else:
        original_open = Path.open

        def denied(path, *args, **kwargs):
            if path == broken.path:
                raise PermissionError
            return original_open(path, *args, **kwargs)

        monkeypatch.setattr(Path, "open", denied)
    result = task_status.scan_tasks(tmp_path, active_only=True)
    assert [row["run_id"] for row in result["tasks"]] == [healthy.run_id]
    assert result["scan_truncated"] and "scan_error" not in result
