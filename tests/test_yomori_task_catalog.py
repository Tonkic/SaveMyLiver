from __future__ import annotations

import importlib.util
import json
from pathlib import Path

import pytest


def _load_tool_module(name: str):
    module_path = Path(__file__).resolve().parents[1] / "tools" / f"{name}.py"
    spec = importlib.util.spec_from_file_location(name, module_path)
    assert spec is not None and spec.loader is not None
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def test_savemyliver_dual_channel_catalog_assigns_two_channels_and_cleanup(tmp_path: Path) -> None:
    mod = _load_tool_module("yomori_task_catalog")
    output = tmp_path / "dual-catalog.json"
    rc = mod.main(
        [
            "--channel-id",
            "20a1dbbf",
            "--secondary-channel-id",
            "1acafc0f",
            "--savemyliver-wrappers",
            "--output",
            str(output),
        ]
    )
    assert rc == 0
    payload = json.loads(output.read_text(encoding="utf-8"))
    tasks = payload["tasks"]
    assert len(tasks) == 4
    assert all(task["enabled"] is False for task in tasks)
    assert [task["channel_id"] for task in tasks] == ["20a1dbbf", "20a1dbbf", "1acafc0f", "1acafc0f"]
    assert tasks[0]["script_path"].endswith("ok-ef-gamer.cmd")
    assert tasks[0]["args"] == "--close-game --daily"
    assert "Endfield.exe" in tasks[0]["game_process"]
    assert tasks[1]["script_path"].endswith("onedragon-gamer.cmd")
    assert tasks[1]["args"] == "-c"
    assert "ZenlessZoneZero.exe" in tasks[1]["game_process"]
    assert tasks[2]["task_kind"] == "wait"
    assert tasks[2]["wait_timing"] == "before_connect"
    assert tasks[3]["script_path"].endswith("sra-gamer.cmd")
    assert "--run-config SaveMyLiverDaily" in tasks[3]["args"]
    assert "StarRail.exe" in tasks[3]["game_process"]


def test_savemyliver_dual_channel_explicit_okef_index_and_rejects_okww(tmp_path: Path) -> None:
    mod = _load_tool_module("yomori_task_catalog")
    output = tmp_path / "explicit-idx.json"
    rc = mod.main(
        [
            "--channel-id",
            "20a1dbbf",
            "--savemyliver-wrappers",
            "--okef-task-index",
            "16",
            "--output",
            str(output),
        ]
    )
    assert rc == 0
    tasks = json.loads(output.read_text(encoding="utf-8"))["tasks"]
    assert tasks[0]["args"] == "--close-game -t 16 -e"

    with pytest.raises(SystemExit):
        mod.main(["--channel-id", "20a1dbbf", "--okww", str(output), "--output", str(tmp_path / "bad.json")])


def test_savemyliver_dual_channel_preflight_only_emits_readonly_checks(tmp_path: Path) -> None:
    mod = _load_tool_module("yomori_task_catalog")
    output = tmp_path / "preflight-catalog.json"
    rc = mod.main(
        [
            "--channel-id",
            "20a1dbbf",
            "--secondary-channel-id",
            "1acafc0f",
            "--savemyliver-wrappers",
            "--preflight-only",
            "--output",
            str(output),
        ]
    )
    assert rc == 0
    tasks = json.loads(output.read_text(encoding="utf-8"))["tasks"]
    assert len(tasks) == 3
    assert [task["args"] for task in tasks] == [
        "--check",
        "--check",
        "--check --bootstrap-safe-defaults",
    ]
    assert [task["channel_id"] for task in tasks] == ["20a1dbbf", "20a1dbbf", "1acafc0f"]


def test_okef_runner_resolves_task_index_from_ast(tmp_path: Path) -> None:
    runner = _load_tool_module("yomori_okef_runner")
    fake_root = tmp_path / "okef"
    (fake_root / "src").mkdir(parents=True)
    (fake_root / "main.py").write_text("print('ok')\n", encoding="utf-8")
    (fake_root / "src" / "config.py").write_text(
        'config = {"onetime_tasks": [\n'
        '    ["src.tasks.onetime.DailyTask", "DailyTask"],\n'
        '    ["src.tasks.onetime.DailyRewardTask", "DailyRewardTask"],\n'
        "]}\n",
        encoding="utf-8",
    )
    assert runner.resolve_task_index(fake_root, "DailyTask") == 1
    assert runner.resolve_task_index(fake_root, "DailyRewardTask") == 2


def test_cwagent_gamer_wrapper_uses_elevated_exec_and_supports_check() -> None:
    repo_root = Path(__file__).resolve().parents[1]
    wrapper = repo_root / "tools" / "cwagent-gamer.cmd"
    assert wrapper.is_file()
    content = wrapper.read_text(encoding="utf-8")
    assert '"%~1"=="--check"' in content
    assert "cwagent knowledge stats" in content
    assert "yomori_elevated_exec.py" in content
    assert "-m cwagent serve" in content

