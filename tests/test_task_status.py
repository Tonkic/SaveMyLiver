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

        async def dispatch(target, size, action, **kwargs):
            assert target == "claimed"
            return await session.dispatch(blocking_input)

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
