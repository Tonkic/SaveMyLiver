"""Exercise actual Linux/Windows process handoff; only simulated activity input."""

import json
import os
import shutil
import subprocess
import sys
import time
from pathlib import Path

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
