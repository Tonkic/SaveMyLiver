import json
from importlib import import_module
from pathlib import Path
from types import SimpleNamespace
from zipfile import ZipFile

import pytest


@pytest.fixture
def native(monkeypatch):
    monkeypatch.syspath_prepend(str(Path(__file__).resolve().parents[1] / "tools"))
    return import_module("okww_dualpc_native")


def create_archives(native, tmp_path, monkeypatch, *, bad_path=None):
    environment = tmp_path / "environment.zip"
    update = tmp_path / "update.zip"
    with ZipFile(environment, "w") as archive:
        archive.writestr("OKWW-DualPC-full/workshop-engine/runtime/python.exe", b"runtime")
    with ZipFile(update, "w") as archive:
        for path in native.REQUIRED[:-1]:
            archive.writestr(f"OKWW-DualPC-full/{path}", b"application")
        if bad_path:
            archive.writestr(bad_path, b"bad")
    monkeypatch.setattr(native, "ARCHIVES", tuple((f.stat().st_size, native.sha256(f)) for f in (environment, update)))
    return environment, update


def test_stage_requires_two_verified_archives_and_new_directory(native, tmp_path, monkeypatch):
    environment, update = create_archives(native, tmp_path, monkeypatch)
    package = tmp_path / "isolated"
    assert native.stage(environment, update, package)["state"] == "staged_only"
    with pytest.raises(FileExistsError):
        native.stage(environment, update, package)
    update.write_bytes(update.read_bytes()[:-1])
    target = tmp_path / "invalid"
    with pytest.raises(RuntimeError, match="incomplete or mismatched"):
        native.stage(environment, update, target)
    assert not target.exists()
    assert (package / native.EXE).read_bytes() == b"application"


@pytest.mark.parametrize("path", ["OKWW-DualPC-full/../outside", "OKWW-DualPC-full/drive:stream"])
def test_stage_rejects_invalid_paths_and_removes_partial_output(native, tmp_path, monkeypatch, path):
    environment, update = create_archives(native, tmp_path, monkeypatch, bad_path=path)
    package = tmp_path / "isolated"
    with pytest.raises(ValueError, match="unexpected path"):
        native.stage(environment, update, package)
    assert not package.exists()
    assert not (tmp_path / "outside").exists()


@pytest.mark.parametrize(
    ("current", "console", "expected", "state", "protocol", "allowed"),
    [
        (1, 1, 1, 0, 0, True),
        (2, 1, 2, 0, 2, True),
        (2, 2, 2, 0, 0, True),
        (1, 1, 2, 0, 0, False),
        (0, 1, 0, 0, 0, False),
        (1, 1, 1, 4, 0, False),
        (2, 1, 2, 4, 2, False),
        (2, 1, 2, 0, 0, False),
    ],
)
def test_session_guard_requires_active_console_or_rdp(
    native, monkeypatch, current, console, expected, state, protocol, allowed,
):
    monkeypatch.setattr(native, "process_session", lambda pid: current)
    kernel = SimpleNamespace(WTSGetActiveConsoleSessionId=lambda: console)
    monkeypatch.setattr(native.ctypes, "windll", SimpleNamespace(kernel32=kernel), raising=False)
    monkeypatch.setattr(native, "query_session_value", lambda session, field, value_type: {8: state, 16: protocol}[field],
                        raising=False)
    if allowed:
        native.session_guard(expected)
    else:
        with pytest.raises(RuntimeError, match="session"):
            native.session_guard(expected)


@pytest.mark.parametrize("changed", [False, True])
def test_preview_pins_window_and_never_requests_input(native, tmp_path, monkeypatch, changed):
    environment, update = create_archives(native, tmp_path, monkeypatch)
    package = tmp_path / "isolated"
    native.stage(environment, update, package)
    client = tmp_path / "RustDesk.exe"
    client.touch()
    identity = {"kind": "window", "hwnd": "42", "pid": 11, "exe": str(client),
                "title": "Remote desktop", "class": "RustDeskWindow"}
    commands = []
    monkeypatch.setattr(native, "session_guard", lambda session: None)
    monkeypatch.setattr(native, "process_session", lambda pid: 2)

    def checker(package, report, *args):
        commands.append(args[0])
        if args[0] == "--desktop-targets":
            row = {**identity, "pid": 12} if changed and len(commands) == 3 else identity
            return {"targets": [row]}
        config = json.loads(Path(args[1]).read_text(encoding="utf-8"))
        assert config["capture"]["local_target"] == identity
        assert config["capture"]["recognition_mode"] == "remote"
        assert config["kmbox"]["dry_run"] is True
        (report.parent / "capture-frame.png").touch()
        return {"frames_observed": 1, "preview_valid": True}

    monkeypatch.setattr(native, "run_checker", checker)
    args = {"session": 2, "executable": client, "hwnd": "42", "title": "Remote desktop"}
    if changed:
        with pytest.raises(RuntimeError, match="window changed"):
            native.inspect(package, tmp_path / "preview", **args)
    else:
        result = native.inspect(package, tmp_path / "preview", **args)
        assert result["input_enabled"] is False
        assert result["game_frame_verified"] is False
    assert commands == ["--desktop-targets", "--capture-config", "--desktop-targets"]
