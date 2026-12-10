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
            "aa000001",
            "--secondary-channel-id",
            "bb000002",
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
    assert [task["channel_id"] for task in tasks] == ["aa000001", "aa000001", "bb000002", "bb000002"]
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
            "aa000001",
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
        mod.main(["--channel-id", "aa000001", "--okww", str(output), "--output", str(tmp_path / "bad.json")])


def test_savemyliver_dual_channel_preflight_only_emits_readonly_checks(tmp_path: Path) -> None:
    mod = _load_tool_module("yomori_task_catalog")
    output = tmp_path / "preflight-catalog.json"
    rc = mod.main(
        [
            "--channel-id",
            "aa000001",
            "--secondary-channel-id",
            "bb000002",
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
    assert [task["channel_id"] for task in tasks] == ["aa000001", "aa000001", "bb000002"]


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


def test_sra_runner_exports_and_merges_only_non_credential_task_sections(tmp_path: Path) -> None:
    runner = _load_tool_module("yomori_sra_runner")
    src = tmp_path / "default.json"
    src.write_text(
        json.dumps(
            {
                "name": "default",
                "startGame": {"autologin": True, "account": "secret-account", "password": "secret"},
                "trailblazePower": {"enabled": True, "tasklist": [{"id": "caver_of_corrosion", "count": 6}]},
                "receiveRewards": {"enabled": True, "rewards.dailyTraining": True},
                "cosmicStrife": {"enabled": False},
                "missionAccomplished": {"enabled": False, "exitGame": False},
            }
        ),
        encoding="utf-8",
    )
    overlay = tmp_path / "daily_tasks.json"
    exported = runner.export_safe_task_overlay(src, overlay)
    assert exported["sections"] == ["cosmicStrife", "receiveRewards", "trailblazePower"]

    overlay_data = json.loads(overlay.read_text(encoding="utf-8"))
    assert "startGame" not in overlay_data
    assert "missionAccomplished" not in overlay_data

    # Inject disallowed section into overlay to confirm merge_safe_task_overlay ignores it.
    overlay_data["startGame"] = {"autologin": True}
    overlay_data["missionAccomplished"] = {"exitGame": False}
    overlay.write_text(json.dumps(overlay_data), encoding="utf-8")

    base = {
        "name": "SaveMyLiverDaily",
        "startGame": {"enabled": True, "autologin": False, "relogin": False},
        "trailblazePower": {"enabled": False, "tasklist": []},
        "receiveRewards": {"enabled": True},
        "cosmicStrife": {"enabled": False},
        "missionAccomplished": {"enabled": True, "exitGame": True},
    }
    merged, changed = runner.merge_safe_task_overlay(base, overlay)
    assert changed is True
    assert merged["trailblazePower"]["enabled"] is True
    assert merged["trailblazePower"]["tasklist"][0]["count"] == 6
    assert merged["startGame"]["autologin"] is False
    assert merged["missionAccomplished"]["exitGame"] is True
    _, changed_again = runner.merge_safe_task_overlay(merged, overlay)
    assert changed_again is False


def test_okef_direct_cli_path_uses_full_daily_instead_of_daily_reward(tmp_path: Path) -> None:
    mod = _load_tool_module("yomori_task_catalog")
    fake_okef = tmp_path / "ok-ef.cmd"
    fake_okef.write_text("@echo off\n", encoding="utf-8")
    output = tmp_path / "okef-direct.json"
    rc = mod.main(["--channel-id", "aa000001", "--okef", str(fake_okef), "--output", str(output)])
    assert rc == 0
    tasks = json.loads(output.read_text(encoding="utf-8"))["tasks"]
    assert len(tasks) == 1
    assert tasks[0]["args"] == "--close-game --daily"
    assert "--daily-reward" not in tasks[0]["args"]

