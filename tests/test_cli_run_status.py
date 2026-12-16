"""Exercise actual Linux/Windows process handoff; only simulated activity input."""

import json
import os
import shutil
import subprocess
import sys
import time
from pathlib import Path
from types import SimpleNamespace

import pytest

from savemyliver.orchestration.task_status import TaskRun

ROOT = Path(__file__).resolve().parents[1]
EXAMPLE = Path("event_packs/hsr/example-event")


def cli(root, *args, check=True):
    env = os.environ.copy()
    env.pop("SAVEMYLIVER_RESOURCE_ROOT", None)
    result = subprocess.run(
        [sys.executable, "-I", "-X", "utf8", "-m", "savemyliver", "--root", str(root), "runs", *args],
        check=check, capture_output=True, encoding="utf-8", timeout=15, env=env,
    )
    return result.returncode, json.loads(result.stdout)


def test_terminal_wait_uses_a_real_demo_process(tmp_path):
    home = tmp_path / "用户 数据"
    resources = tmp_path / "内置 资源"
    shutil.copytree(ROOT / EXAMPLE, resources / EXAMPLE)
    env = os.environ.copy()
    env.pop("SAVEMYLIVER_RESOURCE_ROOT", None)
    with subprocess.Popen(
        [sys.executable, "-I", "-X", "utf8", "-m", "savemyliver.commands.product",
         "--home", str(home), "--resources", str(resources), "demo", "--step-delay", "1"],
        stdout=subprocess.PIPE, stderr=subprocess.PIPE, encoding="utf-8", env=env,
    ) as demo:
        try:
            deadline = time.monotonic() + 8
            snapshots = []
            while not snapshots and time.monotonic() < deadline:
                snapshots = list((home / "runs/status").glob("*.json"))
                if not snapshots:
                    time.sleep(0.05)
            run_id, = (path.stem for path in snapshots)
            _, listing = cli(home, "list")
            assert listing["tasks"][0]["run_id"] == run_id
            _, completed = cli(home, "wait", run_id, "--timeout", "10")
            output, errors = demo.communicate(timeout=10)
            assert demo.returncode == 0, errors
        finally:
            if demo.poll() is None:
                demo.kill()
    demo_result = json.loads(output)
    assert completed["status"] == "succeeded" and completed["task"]["run_id"] == demo_result["run_id"]
    assert demo_result["mode"] == "simulation" and not demo_result["input_sent"]
    _, view = cli(home, "show", run_id)
    assert completed["task"] == view["task"]
    assert not list((home / "runs/status").glob("*.stop"))


def test_wait_timeout_is_read_only(tmp_path):
    run = TaskRun(tmp_path, "hsr.example-event")
    run.update("running")
    before = run.path.read_bytes()
    code, result = cli(tmp_path, "wait", run.run_id, "--timeout", "0.05", check=False)
    assert code == 1 and result["status"] == "wait_timed_out"
    assert run.path.read_bytes() == before and not run.stop_requested()
    code, result = cli(tmp_path, "show", "0" * 32, check=False)
    assert code == 1 and result["status"] == "not_found"


@pytest.mark.parametrize("delay", [1, 2])
def test_wait_rejects_success_at_or_after_deadline(tmp_path, monkeypatch, delay):
    from savemyliver.commands import runs
    from savemyliver.orchestration import task_status

    tick = 0

    def late_result(root, run_id):
        nonlocal tick
        tick += delay
        return {"status": "succeeded"}

    monkeypatch.setattr(runs, "time", SimpleNamespace(monotonic=lambda: tick))
    monkeypatch.setattr(task_status, "get_task", late_result)
    args = SimpleNamespace(runs_action="wait", timeout=1, run_id="a" * 32)
    assert runs.dispatch_runs(args, tmp_path) == {
        "status": "wait_timed_out", "run_id": args.run_id, "task": None, "success": False,
    }
    assert not list(tmp_path.iterdir())


def test_wait_does_not_start_a_read_after_sleep_overshoots(tmp_path, monkeypatch):
    from savemyliver.commands import runs
    from savemyliver.orchestration import task_status

    tick, reads = 0, 0
    snapshot = {"status": "running"}

    def oversleep(duration):
        nonlocal tick
        assert duration <= 0.25
        tick += 2

    def read(root, run_id):
        nonlocal reads
        reads += 1
        return snapshot

    monkeypatch.setattr(runs, "time", SimpleNamespace(monotonic=lambda: tick, sleep=oversleep))
    monkeypatch.setattr(task_status, "get_task", read)
    args = SimpleNamespace(runs_action="wait", timeout=1, run_id="a" * 32)
    result = runs.dispatch_runs(args, tmp_path)
    assert reads == 1 and result["status"] == "wait_timed_out" and result["task"] == snapshot
    assert not list(tmp_path.iterdir())


@pytest.mark.parametrize("status", ["failed", "cancelled", "waiting_user", "interrupted"])
def test_wait_non_success_terminal_exits_one(tmp_path, status):
    from savemyliver.orchestration.task_status import STALE_AFTER_MS, now_ms

    run = TaskRun(tmp_path, "hsr.example-event")
    if status == "interrupted":
        row = run.snapshot
        stamp = now_ms() - STALE_AFTER_MS - 2000
        run.path.write_text(json.dumps({**row, "started_at_ms": stamp, "updated_at_ms": stamp}), encoding="utf8")
    else:
        run.update(status)
    before = run.path.read_bytes()
    code, result = cli(tmp_path, "wait", run.run_id, "--timeout", "1", check=False)
    assert code == 1 and result["status"] == status and result["success"] is False
    assert before == run.path.read_bytes() and not run.stop_requested()


def test_cli_list_empty_is_successful_and_complete(tmp_path):
    code, result = cli(tmp_path, "list")
    assert code == 0
    assert result == {"tasks": [], "scan_truncated": False}


@pytest.mark.parametrize("directory_error", [True, False])
def test_cli_list_preserves_scan_failures_and_partial_results(tmp_path, directory_error):
    run = TaskRun(tmp_path, "hsr.example-event")
    script = """
import sys
from pathlib import Path
from savemyliver.commands.main import main
from savemyliver.orchestration import task_status

root, status = Path(sys.argv[1]), sys.argv[2]
if status == "directory":
    original = task_status.os.scandir

    def denied(path):
        if path == root / "runs/status":
            raise PermissionError("private path or diagnostic")
        return original(path)

    task_status.os.scandir = denied
else:
    original = Path.open

    def denied(path, *args, **kwargs):
        if path.parent == root / "runs/status" and path.suffix == ".json":
            raise PermissionError("private path or diagnostic")
        return original(path, *args, **kwargs)

    Path.open = denied
raise SystemExit(main(["--root", str(root), "runs", "list"]))
"""
    before = run.path.read_bytes()
    proc = subprocess.run(
        [sys.executable, "-I", "-X", "utf8", "-c", script, str(tmp_path),
         "directory" if directory_error else "record"],
        capture_output=True, encoding="utf-8", timeout=15, check=False,
    )
    value = json.loads(proc.stdout)
    assert value["tasks"] == [] and value["scan_truncated"] is True
    if directory_error:
        assert proc.returncode == 1 and value["scan_error"] == "status_directory_unreadable"
    else:
        assert proc.returncode == 0 and "scan_error" not in value
    assert "private path" not in proc.stdout + proc.stderr
    assert run.path.read_bytes() == before and not run.stop_requested()
