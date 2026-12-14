import json
from pathlib import Path

import pytest

from savemyliver.commands.product import SKILLS, configure_pi, doctor


def fixture(tmp_path):
    root = tmp_path / "带空 格 程序"
    python = root / "runtime/python.exe"
    python.parent.mkdir(parents=True)
    python.touch()
    resources = root / "resources"
    for name in SKILLS:
        skill = resources / "skills" / name / "SKILL.md"
        skill.parent.mkdir(parents=True)
        skill.write_text("---\nname: test\n---\n", encoding="utf-8")
    return tmp_path / "Pi agent", python, resources, tmp_path / "独立 Data"


def _read(path: Path):
    return json.loads(path.read_text(encoding="utf-8"))


def test_registration_preview_apply_idempotent_and_uninstall(tmp_path):
    pi, exe, resources, home = fixture(tmp_path)
    pi.mkdir()
    (pi / "mcp.json").write_text('{"mcpServers":{"other":{"command":"elsewhere","env":{"SECRET":"do-not-echo"}}}}')
    (pi / "settings.json").write_text('{"theme":"dark","skills":["existing"]}')
    preview = configure_pi(pi, exe, resources, home, apply=False, remove=False)
    assert preview["status"] == "preview"
    assert len(preview["config_files"]) == 2
    assert "do-not-echo" not in repr(preview)
    assert "savemyliver" not in _read(pi / "mcp.json")["mcpServers"]
    configure_pi(pi, exe, resources, home, apply=True, remove=False)
    servers = _read(pi / "mcp.json")["mcpServers"]
    assert servers["other"]["env"]["SECRET"] == "do-not-echo"
    assert servers["savemyliver"]["env"]["SAVEMYLIVER_HOME"] == str(home)
    assert servers["savemyliver"]["args"] == ["-X", "utf8", "-B", "-m", "savemyliver", "mcp"]
    assert _read(pi / "settings.json")["skills"][0] == "existing"
    again = configure_pi(pi, exe, resources, home, apply=True, remove=False)
    assert not again["config_files"]
    configure_pi(pi, exe, resources, home, apply=True, remove=True)
    assert set(_read(pi / "mcp.json")["mcpServers"]) == {"other"}
    assert _read(pi / "settings.json") == {"theme": "dark", "skills": ["existing"]}


def test_does_not_replace_unowned_same_name_or_invalid_json(tmp_path):
    pi, exe, resources, home = fixture(tmp_path)
    pi.mkdir()
    path = pi / "mcp.json"
    for raw in ('{"mcpServers":{"savemyliver":{"command":"my-own"}}}', '{"mcpServers":{},"mcpServers":{}}'):
        path.write_text(raw, encoding="utf-8")
        with pytest.raises(ValueError):
            configure_pi(pi, exe, resources, home, apply=True, remove=False)
        assert path.read_text(encoding="utf-8") == raw
    assert not (pi / "settings.json").exists()
    assert not home.exists()


def test_doctor_uses_read_only_status_and_does_not_leak_channels(tmp_path, monkeypatch):
    pi, _, resources, home = fixture(tmp_path)

    def call(name, args, **opts):
        assert name == "yomori_status"
        assert args == {"log_lines": 0}
        assert opts["timeout"] <= 2
        return {"structuredContent": {"controlAllowed": True, "channels": [{"agentOnline": True, "user": "not-for-output"}]}}

    monkeypatch.setattr("savemyliver.commands.product.call_mcp", call)
    monkeypatch.setattr("savemyliver.commands.product.describe_endpoint",
                        lambda *_a, **_kw: {"version": "test", "tools": ["yomori_screenshot"]})
    result = doctor(home, resources, pi, "http://127.0.0.1:23100/mcp/")
    assert result["yomori"]["online"] == 1
    assert result["yomori"]["control_allowed"]
    assert "not-for-output" not in repr(result)
    assert result["yomori"]["version"] == "test"
    assert not result["yomori"]["activity_input_tools_ready"]


def test_installed_demo_produces_real_simulation_and_hud_snapshot(tmp_path, monkeypatch):
    from savemyliver.commands.product import demo

    source = Path(__file__).resolve().parents[1]
    monkeypatch.setenv("SAVEMYLIVER_RESOURCE_ROOT", str(source))
    home = tmp_path / "模拟运行"
    result = demo(home, 0)
    assert result["status"] == "succeeded"
    assert not result["input_sent"] and result["simulation_run_id"]
    snapshot = _read(home / "runs" / "status" / f"{result['run_id']}.json")
    assert snapshot["status"] == "succeeded"
    assert snapshot["progress"] is None
