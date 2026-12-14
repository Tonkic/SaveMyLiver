import json
from pathlib import Path

import pytest

from savemyliver.commands.product import SKILLS, configure_pi, doctor


def fixture(tmp_path, *, package=None):
    root = package or tmp_path / "带空 格 程序"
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


def _write(path, value):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(value, ensure_ascii=False), encoding="utf-8")


def test_remove_all_profiles_including_mcp_only_and_old_versions(tmp_path, monkeypatch, capsys):
    from savemyliver.commands.product import main, remove_pi_profiles

    package_dir = tmp_path / "program" / "packages"
    old = package_dir / ("package-" + "a" * 16)
    new = package_dir / ("package-" + "b" * 16)
    pi, old_exe, old_resources, home = fixture(tmp_path, package=old)
    _, new_exe, new_resources, _ = fixture(tmp_path, package=new)
    other = tmp_path / "其他 配置"
    untracked = tmp_path / "未登记"
    _write(untracked / "mcp.json", {"mcpServers": {"manual": {"command": "own"}}})
    monkeypatch.setenv("PI_CODING_AGENT_DIR", str(untracked))
    before = (untracked / "mcp.json").read_bytes()
    _write(pi / "mcp.json", {"mcpServers": {"other": {"command": "untouched"}}, "custom": 2})
    _write(pi / "settings.json", {"theme": "dark", "skills": ["keep"]})
    configure_pi(pi, old_exe, old_resources, home, apply=True, remove=False)
    # First preview used the same owner and installation path without interpreter flags.
    legacy = _read(pi / "mcp.json")
    legacy["mcpServers"]["savemyliver"]["args"] = ["-m", "savemyliver", "mcp"]
    _write(pi / "mcp.json", legacy)

    # The user provided every desired skill; our only addition here is the MCP entry.
    preexisting = {"skills": [str(new_resources / "skills" / name) for name in SKILLS], "sidebar": False}
    _write(other / "settings.json", preexisting)
    configure_pi(other, new_exe, new_resources, home, apply=True, remove=False)
    ledger = home / "local/pi-skills.json"
    assert _read(ledger)["profiles"][str(other)] == []
    preview = remove_pi_profiles(new_exe, new_resources, home, apply=False)
    assert preview["profile_count"] == 2 and len(preview["config_files"]) == 3
    assert "savemyliver" in _read(pi / "mcp.json")["mcpServers"]
    args = ["--home", str(home), "--resources", str(new_resources), "pi", "--remove-all", "--apply"]
    assert main(args) == 0
    assert len(json.loads(capsys.readouterr().out)["config_files"]) == 3
    assert _read(pi / "mcp.json") == {"mcpServers": {"other": {"command": "untouched"}}, "custom": 2}
    assert _read(pi / "settings.json") == {"theme": "dark", "skills": ["keep"]}
    assert _read(other / "settings.json") == preexisting
    assert _read(other / "mcp.json") == {"mcpServers": {}}
    assert _read(ledger)["profiles"] == {}
    assert main(args) == 0
    assert json.loads(capsys.readouterr().out)["config_files"] == []
    assert (untracked / "mcp.json").read_bytes() == before


def test_remove_scope_preserves_other_install_and_manual_mcp(tmp_path):
    from savemyliver.commands.product import remove_pi_profiles

    pi, exe, resources, home = fixture(tmp_path)
    foreign, other_exe, other_resources, _ = fixture(tmp_path / "another-install")
    configure_pi(pi, exe, resources, home, apply=True, remove=False)
    configure_pi(foreign, other_exe, other_resources, home, apply=True, remove=False)
    original = {p.name: p.read_bytes() for p in foreign.glob("*.json")}
    changed = _read(pi / "mcp.json")
    changed["mcpServers"]["savemyliver"]["command"] = "user-owned.exe"
    _write(pi / "mcp.json", changed)
    before = (pi / "mcp.json").read_bytes()
    prefs = _read(pi / "settings.json")
    duplicate = prefs["skills"][0]
    prefs["skills"].extend([duplicate, "user-owned"])
    _write(pi / "settings.json", prefs)
    remove_pi_profiles(exe, resources, home, apply=True)
    assert (pi / "mcp.json").read_bytes() == before
    assert _read(pi / "settings.json")["skills"] == [duplicate, "user-owned"]
    assert {p.name: p.read_bytes() for p in foreign.glob("*.json")} == original
    assert set(_read(home / "local/pi-skills.json")["profiles"]) == {str(foreign)}


def test_remove_all_preflight_then_recover_partial_write(tmp_path, monkeypatch):
    from savemyliver.commands import product

    pi, exe, resources, home = fixture(tmp_path)
    second = tmp_path / "ZZ"
    for agent in (pi, second):
        configure_pi(agent, exe, resources, home, apply=True, remove=False)
    path = second / "settings.json"
    raw = path.read_bytes()
    path.write_bytes(b"{invalid")
    with pytest.raises(ValueError, match="ZZ"):
        product.remove_pi_profiles(exe, resources, home, apply=True)
    assert "savemyliver" in _read(pi / "mcp.json")["mcpServers"]
    path.write_bytes(raw)
    original = product._json_replace

    def interrupted(target, old, doc):
        if target == path:
            raise OSError("locked Pi settings")
        original(target, old, doc)

    monkeypatch.setattr(product, "_json_replace", interrupted)
    with pytest.raises(ValueError, match="locked Pi settings"):
        product.remove_pi_profiles(exe, resources, home, apply=True)
    assert set(_read(home / "local/pi-skills.json")["profiles"]) == {str(second)}
    assert "savemyliver" not in _read(second / "mcp.json")["mcpServers"]
    assert path.read_bytes() == raw
    monkeypatch.setattr(product, "_json_replace", original)
    product.remove_pi_profiles(exe, resources, home, apply=True)
    assert _read(path)["skills"] == []
    assert _read(home / "local/pi-skills.json")["profiles"] == {}


def test_remove_rejects_unscoped_or_redirected_records(tmp_path):
    from savemyliver.commands.product import remove_pi_profiles

    pi, exe, resources, home = fixture(tmp_path)
    _write(pi / "settings.json", {"skills": ["other"]})
    configure_pi(pi, exe, resources, home, apply=True, remove=False)
    ledger = home / "local/pi-skills.json"
    original = ledger.read_bytes()
    before = (pi / "settings.json").read_bytes()
    for invalid in ({"profiles": {str(pi): ["other"]}}, {"profiles": {"relative": []}}, {}):
        _write(ledger, invalid)
        with pytest.raises(ValueError):
            remove_pi_profiles(exe, resources, home, apply=True)
        assert (pi / "settings.json").read_bytes() == before
    ledger.write_bytes(original)
    moved = tmp_path / "personal-profile"
    pi.rename(moved)
    try:
        pi.symlink_to(moved, target_is_directory=True)
    except OSError:
        pytest.skip("directory symlinks not available")
    with pytest.raises(ValueError, match="重定向"):
        remove_pi_profiles(exe, resources, home, apply=True)
    assert (moved / "settings.json").read_bytes() == before
