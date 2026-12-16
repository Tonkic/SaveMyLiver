"""Desktop integration never starts a legacy queue or chooses a channel on startup."""

import asyncio
import hashlib
import importlib.util
import os
import shutil
import subprocess
from pathlib import Path
from types import SimpleNamespace
from zipfile import ZipFile

import pytest


def load_tool(name):
    path = Path(__file__).resolve().parents[1] / "tools/windows" / f"{name}.py"
    spec = importlib.util.spec_from_file_location(f"desktop_{name}", path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


build = load_tool("build")
configure = load_tool("configure")


def test_desktop_discovery_is_read_only(tmp_path, monkeypatch):
    channels = [{"id": "A", "name": "demo"}]

    def status(url, name, **kwargs):
        assert name == "yomori_status" and kwargs == {"log_lines": 0}
        return {"channels": channels, "queue": {"isRunning": False}, "controlAllowed": False}

    monkeypatch.setattr(configure.onboarding, "rpc", status)
    assert configure.settings(tmp_path, "test") == {"channels": {"A": "demo"}, "current": {}}
    channels.append({"id": "a"})
    with pytest.raises(ValueError):
        configure.settings(tmp_path, "test")
    assert not (tmp_path / "local/profile.yaml").exists()


@pytest.mark.parametrize("ready,approve,unknown", [(False, True, False), (True, False, False),
                                                  (True, True, True), (True, True, False)])
def test_desktop_review(tmp_path, monkeypatch, ready, approve, unknown):
    entry = SimpleNamespace(enabled=True, channel_id="ch", daily_task_ref="task")
    profile = SimpleNamespace(games={"hsr": entry, "ww": entry})
    monkeypatch.setattr(configure, "load_profile", lambda root: profile)
    calls, prompts = [], []

    def dialog(text, *, confirm=False):
        prompts.append(text)
        return confirm and approve

    async def tool(server, name, **kwargs):
        calls.append((name, kwargs))
        if name == "daily_plan":
            return {"ready": ready, "execution_supported": True, "plan_id": "once", "scope_channel": "ch",
                    "games": {"hsr": {"task": "SRA", "channel_id": "ch"}}, "phases": ["queue"],
                    "queue_order": ["hsr"], "finish_channel_ids": ["ch"],
                    "approved_scope": {"contract": "conditional-queue-v1", "scope_channel": "ch",
                                       "controller_id": "controller", "revision": "a" * 64,
                                       "finish_digest": "b" * 64,
                                       "tasks": [{"task_id": "abc", "channel_id": "ch",
                                                  "binding_digest": "c" * 64}]}}
        if unknown:
            raise TimeoutError()
        return {"state": "running"}

    monkeypatch.setattr(configure, "dialog", dialog)
    monkeypatch.setattr(configure, "call", tool)
    asyncio.run(configure.daily(tmp_path, None))
    assert calls[0] == ("daily_plan", {"games": ["hsr"], "scope_channel": "ch"})
    if ready and approve:
        assert calls[1:] == [("daily_run", {"plan_id": "once", "confirm_scope": True, "confirm_finish": True})]
        assert "Keep" in prompts[0] and "SRA" in prompts[0]
        assert "once" in prompts[-1] and ("unknown" if unknown else "running") in prompts[-1]
    else:
        assert len(calls) == 1


def test_installer_rejects_unreviewed_zip(tmp_path):
    archive = tmp_path / "runtime.zip"
    archive.write_bytes(b"bad")
    with pytest.raises(ValueError, match="SHA-256"):
        build.build(archive, "0" * 64, tmp_path / "ISCC.exe", tmp_path)


@pytest.mark.skipif(os.name != "nt" or not os.environ.get("SML_TEST_ISCC"),
                    reason="opt-in Inno Setup compiler required")
@pytest.mark.parametrize("script_status", [0, 19])
def test_inno_silent_exit_tracks_verified_install_script(tmp_path, script_status):
    # Package only an inert fixture. Do not install a product or launch the HUD.
    tools = tmp_path / "fixture tools"
    tools.mkdir()
    shutil.copy(Path(build.__file__).with_name("setup.iss"), tools)
    (tmp_path / "Install-SaveMyLiver.ps1").write_text(
        "param([string]$ZipPath, [string]$Sha256, [switch]$LaunchHud)\n"
        "$ErrorActionPreference = 'Stop'\n"
        "if ($LaunchHud -or (Get-FileHash -LiteralPath $ZipPath).Hash -ne $Sha256) { exit 11 }\n"
        "[IO.File]::WriteAllText($env:SML_TEST_MARKER, 'checked')\n"
        f"exit {script_status}\n", encoding="ascii")
    source = shutil.copy(Path(build.__file__), tools)
    spec = importlib.util.spec_from_file_location("fixture_builder", source)
    builder = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(builder)
    archive = tmp_path / "fixture.zip"
    with ZipFile(archive, "w") as z:
        z.writestr("bundle-manifest.json", '{"version":"0.1.0","product":"SaveMyLiver","platform":"windows-x64"}')
    digest = hashlib.sha256(archive.read_bytes()).hexdigest()
    exe = builder.build(archive, digest, Path(os.environ["SML_TEST_ISCC"]), tmp_path / "out")
    marker = tmp_path / "checked.txt"
    env = {**os.environ, "SML_TEST_MARKER": str(marker), "PSModulePath": str(tools),
           "LOCALAPPDATA": str(tmp_path / "Local"), "TEMP": str(tmp_path), "TMP": str(tmp_path)}
    result = subprocess.run([str(exe), "/VERYSILENT", "/NORESTART", "/SUPPRESSMSGBOXES", "/SP-"],
                            env=env, cwd=tmp_path, timeout=60, creationflags=subprocess.CREATE_NO_WINDOW)
    assert marker.read_text() == "checked"
    assert (result.returncode == 0) == (script_status == 0)


@pytest.mark.parametrize("receipt,readback,success", [
    ({"bound": ["hsr"], "queue_started": False}, "yomori:a", True),
    ({"bound": ["hsr"], "queue_started": False}, "yomori:b", False),
    ({"bound": ["ef"], "queue_started": False}, "yomori:a", False),
    ({"bound": ["hsr"]}, "yomori:a", False),
])
def test_desktop_confirms_saved_binding(tmp_path, monkeypatch, receipt, readback, success):
    async def call(server, name, **kwargs):
        assert name == "game_setup" and kwargs == {"action": "bind", "bindings": {"hsr": "a"}}
        return receipt

    current = {"current": {"hsr": readback}, "channels": {"a": "demo"}}
    monkeypatch.setattr(configure, "call", call)
    monkeypatch.setattr(configure, "settings", lambda *_: current)
    save = configure.save_binding(tmp_path, "url", None, {"hsr": "a"})
    if success:
        assert asyncio.run(save) == current
    else:
        with pytest.raises(ValueError):
            asyncio.run(save)
