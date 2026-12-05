from __future__ import annotations

import importlib.util
import sys
from pathlib import Path


def _load_elevated_exec():
    module_path = Path(__file__).resolve().parents[1] / "tools" / "yomori_elevated_exec.py"
    spec = importlib.util.spec_from_file_location("yomori_elevated_exec", module_path)
    assert spec is not None and spec.loader is not None
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def test_main_splits_double_dash_and_preserves_child_flags(monkeypatch, tmp_path: Path) -> None:
    mod = _load_elevated_exec()
    captured: dict[str, object] = {}

    def fake_run(argv: list[str], *, cwd: Path, extra_env: dict[str, str] | None = None) -> int:
        captured["argv"] = argv
        captured["cwd"] = cwd
        captured["env"] = extra_env
        return 0

    monkeypatch.setattr(mod, "run_command_elevated", fake_run)
    rc = mod.main(
        [
            "--cwd",
            str(tmp_path),
            "--env",
            "PYTHONPATH=D:\\SaveMyLiver\\third_party\\OneDragon\\src",
            "--",
            sys.executable,
            "-X",
            "utf8",
            "main.py",
            "-t",
            "17",
            "-e",
            "-c",
        ]
    )
    assert rc == 0
    assert captured["cwd"] == tmp_path.resolve()
    assert captured["env"] == {"PYTHONPATH": "D:\\SaveMyLiver\\third_party\\OneDragon\\src"}
    assert captured["argv"] == [sys.executable, "-X", "utf8", "main.py", "-t", "17", "-e", "-c"]


def _load_okef_runner():
    module_path = Path(__file__).resolve().parents[1] / "tools" / "yomori_okef_runner.py"
    spec = importlib.util.spec_from_file_location("yomori_okef_runner", module_path)
    assert spec is not None and spec.loader is not None
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def test_okef_runner_normalizes_teardown_crash_only_after_success_marker(monkeypatch, tmp_path: Path) -> None:
    mod = _load_okef_runner()
    (tmp_path / "main.py").write_text("print('ok')\n", encoding="utf-8")
    src_dir = tmp_path / "src"
    src_dir.mkdir()
    (src_dir / "config.py").write_text(
        "config = {'onetime_tasks': [['Daily', 'DailyTask'], ['Reward', 'DailyRewardTask']]}\n",
        encoding="utf-8",
    )
    logs_dir = tmp_path / "logs"
    logs_dir.mkdir()
    log_file = logs_dir / "ok-script.log"
    log_file.write_text("old-run-prefix\n", encoding="utf-8")

    monkeypatch.setattr(mod, "inspect_okef", lambda _root: {"ok": True})

    class FakeResult:
        def __init__(self, returncode: int) -> None:
            self.returncode = returncode

    captured_cmd: list[str] = []

    def fake_teardown_crash(cmd, cwd=None, check=False):
        captured_cmd[:] = list(cmd)
        with log_file.open("a", encoding="utf-8") as fh:
            fh.write("INFO TaskExecutor TaskExecutor:Successfully Executed Task, Exiting Game and App!\n")
            fh.write("INFO TaskExecutor TaskExecutor:Executor destroy\n")
        return FakeResult(-1)

    monkeypatch.setattr(mod.subprocess, "run", fake_teardown_crash)
    assert mod.main(["--okef-root", str(tmp_path), "--daily"]) == 0
    assert captured_cmd[-2:] == ["-t", "1"] or captured_cmd[-3:] == ["-t", "1", "-e"]

    def fake_real_failure(cmd, cwd=None, check=False):
        with log_file.open("a", encoding="utf-8") as fh:
            fh.write("ERROR TaskExecutor:Exception before completion\n")
        return FakeResult(-1)

    monkeypatch.setattr(mod.subprocess, "run", fake_real_failure)
    assert mod.main(["--okef-root", str(tmp_path), "--daily-reward"]) == -1
