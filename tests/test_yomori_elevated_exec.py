from __future__ import annotations

import importlib.util
import json
import os
import subprocess
import sys
from pathlib import Path

import pytest


def _load_elevated_exec():
    module_path = Path(__file__).resolve().parents[1] / "tools" / "yomori_elevated_exec.py"
    spec = importlib.util.spec_from_file_location("yomori_elevated_exec", module_path)
    assert spec is not None and spec.loader is not None
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def _load_okef_runner():
    module_path = Path(__file__).resolve().parents[1] / "tools" / "yomori_okef_runner.py"
    spec = importlib.util.spec_from_file_location("yomori_okef_runner", module_path)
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
            "PYTHONPATH=C:\\path\\to\\SaveMyLiver\\third_party\\OneDragon\\src",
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
    assert captured["env"] == {"PYTHONPATH": "C:\\path\\to\\SaveMyLiver\\third_party\\OneDragon\\src"}
    assert captured["argv"] == [sys.executable, "-X", "utf8", "main.py", "-t", "17", "-e", "-c"]


@pytest.mark.skipif(os.name != "nt", reason="Windows PEP 405 venvlauncher unwrap")
def test_resolve_direct_python_and_unwrap_venv_launcher_argv(tmp_path: Path) -> None:
    mod = _load_elevated_exec()
    base_dir = tmp_path / "base_py"
    base_dir.mkdir()
    base_py = base_dir / "python.exe"
    base_pyw = base_dir / "pythonw.exe"
    base_py.write_bytes(b"base-py")
    base_pyw.write_bytes(b"base-pyw")

    venv_dir = tmp_path / ".venv"
    scripts_dir = venv_dir / "Scripts"
    scripts_dir.mkdir(parents=True)
    venv_py = scripts_dir / "python.exe"
    venv_pyw = scripts_dir / "pythonw.exe"
    venv_py.write_bytes(b"venv-shim")
    venv_pyw.write_bytes(b"venv-shimw")
    (venv_dir / "pyvenv.cfg").write_text(f"home = {base_dir}\nversion = 3.12.13\n", encoding="utf-8")

    direct, env = mod.resolve_direct_python(venv_py)
    assert Path(direct).resolve() == base_py.resolve()
    assert env == {"__PYVENV_LAUNCHER__": str(venv_py.resolve())}

    direct_w, env_w = mod.resolve_direct_python(venv_pyw)
    assert Path(direct_w).resolve() == base_pyw.resolve()
    assert env_w == {"__PYVENV_LAUNCHER__": str(venv_pyw.resolve())}

    unwrapped_argv, unwrapped_env = mod.unwrap_venv_launcher_argv([str(venv_py), "-X", "utf8", "main.py"])
    assert Path(unwrapped_argv[0]).resolve() == base_py.resolve()
    assert unwrapped_argv[1:] == ["-X", "utf8", "main.py"]
    assert unwrapped_env == {"__PYVENV_LAUNCHER__": str(venv_py.resolve())}

    # Relative home path in pyvenv.cfg resolves against the venv directory.
    (venv_dir / "pyvenv.cfg").write_text("home = ..\\base_py\n", encoding="utf-8")
    rel_direct, rel_env = mod.resolve_direct_python(venv_py)
    assert Path(rel_direct).resolve() == base_py.resolve()
    assert rel_env == {"__PYVENV_LAUNCHER__": str(venv_py.resolve())}

    # Non-python executable, bare command, missing target, or missing pyvenv.cfg all fall back safely.
    assert mod.resolve_direct_python("taskkill.exe") == ("taskkill.exe", {})
    assert mod.resolve_direct_python("python.exe") == ("python.exe", {})
    (venv_dir / "pyvenv.cfg").write_text(f"home = {tmp_path / 'missing'}\n", encoding="utf-8")
    assert mod.resolve_direct_python(venv_py) == (str(venv_py), {})
    (venv_dir / "pyvenv.cfg").write_text(f"home = {scripts_dir}\n", encoding="utf-8")
    assert mod.resolve_direct_python(venv_py) == (str(venv_py), {})
    (venv_dir / "pyvenv.cfg").unlink()
    assert mod.resolve_direct_python(venv_py) == (str(venv_py), {})


@pytest.mark.skipif(os.name != "nt", reason="Windows PEP 405 venvlauncher unwrap")
def test_run_command_elevated_admin_unwraps_venv_launcher_and_merges_env(monkeypatch, tmp_path: Path) -> None:
    mod = _load_elevated_exec()
    base_dir = tmp_path / "base_py"
    base_dir.mkdir()
    base_py = base_dir / "python.exe"
    base_py.write_bytes(b"base-py")

    venv_dir = tmp_path / ".venv"
    scripts_dir = venv_dir / "Scripts"
    scripts_dir.mkdir(parents=True)
    venv_py = scripts_dir / "python.exe"
    venv_py.write_bytes(b"venv-shim")
    (venv_dir / "pyvenv.cfg").write_text(f"home = {base_dir}\n", encoding="utf-8")

    captured: dict[str, object] = {}

    class FakeCompleted:
        returncode = 0

    def fake_run(cmd, *, check=False, cwd=None, env=None, timeout=None):
        captured["cmd"] = list(cmd)
        captured["cwd"] = cwd
        captured["env"] = dict(env or {})
        captured["timeout"] = timeout
        return FakeCompleted()

    monkeypatch.setattr(mod, "is_admin", lambda: True)
    monkeypatch.setattr(mod.subprocess, "run", fake_run)

    rc = mod.run_command_elevated(
        [str(venv_py), "-X", "utf8", "main.py", "-t", "16"],
        cwd=tmp_path,
        extra_env={"PYTHONPATH": str(tmp_path / "src")},
        timeout=30.0,
    )
    assert rc == 0
    assert Path(captured["cmd"][0]).resolve() == base_py.resolve()
    assert captured["cmd"][1:] == ["-X", "utf8", "main.py", "-t", "16"]
    assert captured["env"]["__PYVENV_LAUNCHER__"] == str(venv_py.resolve())
    assert captured["env"]["PYTHONPATH"] == str(tmp_path / "src")
    assert captured["timeout"] == 30.0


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

    captured_cmd: list[str] = []

    def fake_teardown_crash(cmd, *, cwd, extra_env=None, timeout=None):
        captured_cmd[:] = list(cmd)
        assert cwd == tmp_path.resolve()
        with log_file.open("a", encoding="utf-8") as fh:
            fh.write("INFO TaskExecutor TaskExecutor:Successfully Executed Task, Exiting Game and App!\n")
            fh.write("INFO TaskExecutor TaskExecutor:Executor destroy\n")
        return -1

    monkeypatch.setattr(mod, "run_command_elevated", fake_teardown_crash)
    assert mod.main(["--okef-root", str(tmp_path), "--daily"]) == 0
    assert captured_cmd[0] == sys.executable
    assert not any("yomori_elevated_exec.py" in part for part in captured_cmd)
    assert captured_cmd[-3:] == ["-t", "1", "-e"]

    def fake_real_failure(cmd, *, cwd, extra_env=None, timeout=None):
        with log_file.open("a", encoding="utf-8") as fh:
            fh.write("ERROR TaskExecutor:Exception before completion\n")
        return -1

    monkeypatch.setattr(mod, "run_command_elevated", fake_real_failure)
    assert mod.main(["--okef-root", str(tmp_path), "--daily-reward"]) == -1


def test_okef_runner_close_game_uses_in_process_taskkill_when_admin(monkeypatch, tmp_path: Path) -> None:
    mod = _load_okef_runner()
    taskkill_calls: list[list[str]] = []
    elevated_calls: list[list[str]] = []

    class FakeCompleted:
        returncode = 0

    def fake_subproc(cmd, *, capture_output=False, check=False, timeout=None):
        taskkill_calls.append(list(cmd))
        return FakeCompleted()

    def fake_elevated(cmd, *, cwd, extra_env=None, timeout=None):
        elevated_calls.append(list(cmd))
        return 0

    monkeypatch.setattr(mod.subprocess, "run", fake_subproc)
    monkeypatch.setattr(mod, "run_command_elevated", fake_elevated)

    # Elevated Windows path: invokes taskkill directly without spawning a child Python process.
    monkeypatch.setattr(mod.os, "name", "nt")
    monkeypatch.setattr(mod, "_is_admin", lambda: True)
    monkeypatch.setattr(mod, "_current_windows_session_id", lambda: 2)
    mod._close_session_endfield(tmp_path)
    assert elevated_calls == []
    assert taskkill_calls == [
        ["taskkill", "/F", "/FI", "SESSION eq 2", "/IM", "Endfield.exe"],
        ["taskkill", "/F", "/FI", "SESSION eq 2", "/IM", "PlatformProcess.exe"],
    ]

    # Non-admin fallback: delegates cleanup via in-process run_command_elevated.
    taskkill_calls.clear()
    monkeypatch.setattr(mod, "_is_admin", lambda: False)
    mod._close_session_endfield(tmp_path)
    assert taskkill_calls == []
    assert len(elevated_calls) == 1
    assert elevated_calls[0][:3] == [sys.executable, "-X", "utf8"]


def test_okef_runner_close_game_runs_on_launch_error_and_preserves_original_exception(
    monkeypatch,
    tmp_path: Path,
    capsys: pytest.CaptureFixture[str],
) -> None:
    mod = _load_okef_runner()
    (tmp_path / "main.py").write_text("print('ok')\n", encoding="utf-8")
    monkeypatch.setattr(mod, "inspect_okef", lambda _root: {"ok": True})

    def fail_launch(cmd, *, cwd, extra_env=None, timeout=None):
        raise OSError("spawn denied")

    cleanup_roots: list[Path] = []

    def record_cleanup(okef_root: Path, *, timeout: float = 30.0) -> None:
        cleanup_roots.append(okef_root)

    monkeypatch.setattr(mod, "run_command_elevated", fail_launch)
    monkeypatch.setattr(mod, "_close_session_endfield", record_cleanup)

    with pytest.raises(OSError, match="spawn denied"):
        mod.main(["--okef-root", str(tmp_path), "--close-game"])
    assert cleanup_roots == [tmp_path.resolve()]

    # Cleanup errors must not mask the original launch exception.
    def fail_cleanup(okef_root: Path, *, timeout: float = 30.0) -> None:
        cleanup_roots.append(okef_root)
        raise RuntimeError("cleanup boom")

    monkeypatch.setattr(mod, "_close_session_endfield", fail_cleanup)
    with pytest.raises(OSError, match="spawn denied"):
        mod.main(["--okef-root", str(tmp_path), "--close-game"])
    assert len(cleanup_roots) == 2
    assert "cleanup boom" in capsys.readouterr().err


@pytest.mark.skipif(os.name != "nt", reason="Windows batch launcher integration test")
def test_resolve_venv_python_cmd_bypasses_venvlauncher_and_handles_edge_paths(tmp_path: Path) -> None:
    repo_root = Path(__file__).resolve().parents[1]
    resolver = repo_root / "tools" / "_resolve_venv_python.cmd"
    assert resolver.is_file()

    # 1. Verify against the active virtual environment: base CPython starts directly under cmd.exe
    #    with no intermediate venvlauncher.exe shim, while preserving sys.prefix and sys.executable.
    active_venv = Path(sys.prefix)
    cfg = active_venv / "pyvenv.cfg"
    if cfg.is_file() and (active_venv / "Scripts" / "python.exe").is_file():
        probe_py = tmp_path / "probe.py"
        probe_py.write_text(
            "import ctypes, json, os, sys\n"
            "from ctypes import wintypes\n"
            "ppid = os.getppid()\n"
            "k32 = ctypes.windll.kernel32\n"
            "k32.OpenProcess.argtypes = [wintypes.DWORD, wintypes.BOOL, wintypes.DWORD]\n"
            "k32.OpenProcess.restype = wintypes.HANDLE\n"
            "k32.QueryFullProcessImageNameW.argtypes = [wintypes.HANDLE, wintypes.DWORD, wintypes.LPWSTR, ctypes.POINTER(wintypes.DWORD)]\n"
            "k32.QueryFullProcessImageNameW.restype = wintypes.BOOL\n"
            "k32.CloseHandle.argtypes = [wintypes.HANDLE]\n"
            "k32.CloseHandle.restype = wintypes.BOOL\n"
            "h = k32.OpenProcess(0x1000, False, ppid)\n"
            "parent_exe = ''\n"
            "if h:\n"
            "    try:\n"
            "        size = wintypes.DWORD(1024)\n"
            "        buf = ctypes.create_unicode_buffer(size.value)\n"
            "        if k32.QueryFullProcessImageNameW(h, 0, buf, ctypes.byref(size)):\n"
            "            parent_exe = buf.value\n"
            "    finally:\n"
            "        k32.CloseHandle(h)\n"
            "print(json.dumps({\n"
            "    'prefix': sys.prefix,\n"
            "    'executable': sys.executable,\n"
            "    'base_prefix': sys.base_prefix,\n"
            "    'launcher_leaked': '__PYVENV_LAUNCHER__' in os.environ,\n"
            "    'parent_exe': parent_exe,\n"
            "}))\n",
            encoding="utf-8",
        )
        harness = tmp_path / "run_probe.cmd"
        harness.write_text(
            "@echo off\r\n"
            "setlocal\r\n"
            f'call "{resolver}" "{active_venv}"\r\n'
            'echo RESOLVED_PY=%PY_EXE%\r\n'
            'echo RESOLVED_VENV_PY=%VENV_PY%\r\n'
            'echo RESOLVED_LAUNCHER=%__PYVENV_LAUNCHER__%\r\n'
            f'"%PY_EXE%" -X utf8 "{probe_py}"\r\n'
            "exit /b %errorlevel%\r\n",
            encoding="utf-8",
        )
        proc = subprocess.run(
            ["cmd.exe", "/d", "/c", str(harness)],
            capture_output=True,
            text=True,
            check=True,
            timeout=30,
        )
        lines = [line.strip() for line in proc.stdout.splitlines() if line.strip()]
        kv = dict(line.split("=", 1) for line in lines[:3])
        info = json.loads(lines[-1])
        venv_py = active_venv / "Scripts" / "python.exe"
        assert Path(kv["RESOLVED_VENV_PY"]).resolve() == venv_py.resolve()
        assert Path(kv["RESOLVED_PY"]).resolve() != venv_py.resolve()
        assert Path(kv["RESOLVED_PY"]).is_file()
        assert Path(kv["RESOLVED_LAUNCHER"]).resolve() == venv_py.resolve()
        assert Path(info["prefix"]).resolve() == active_venv.resolve()
        assert Path(info["executable"]).resolve() == venv_py.resolve()
        assert info["launcher_leaked"] is False
        assert Path(info["parent_exe"]).name.lower() == "cmd.exe"

    # 2. Verify paths containing spaces and parentheses plus trailing backslash in pyvenv.cfg home.
    base_dir = tmp_path / "Python (x86) Base"
    base_dir.mkdir()
    base_py = base_dir / "python.exe"
    base_py.write_bytes(b"stub")
    weird_venv = tmp_path / "App (Test) Dir" / ".venv"
    (weird_venv / "Scripts").mkdir(parents=True)
    weird_venv_py = weird_venv / "Scripts" / "python.exe"
    weird_venv_py.write_bytes(b"shim")
    (weird_venv / "pyvenv.cfg").write_text(
        f"home_ignored = C:\\invalid\nhome = {base_dir}\\\n",
        encoding="utf-8",
    )
    edge_harness = tmp_path / "run_edge.cmd"
    edge_harness.write_text(
        "@echo off\r\n"
        "setlocal\r\n"
        f'call "{resolver}" "{weird_venv}"\r\n'
        'echo PY_EXE=%PY_EXE%\r\n'
        'echo VENV_PY=%VENV_PY%\r\n'
        'echo LAUNCHER=%__PYVENV_LAUNCHER__%\r\n',
        encoding="utf-8",
    )
    edge_proc = subprocess.run(
        ["cmd.exe", "/d", "/c", str(edge_harness)],
        capture_output=True,
        text=True,
        check=True,
        timeout=15,
    )
    edge_kv = dict(line.strip().split("=", 1) for line in edge_proc.stdout.splitlines() if "=" in line)
    assert Path(edge_kv["PY_EXE"]).resolve() == base_py.resolve()
    assert Path(edge_kv["VENV_PY"]).resolve() == weird_venv_py.resolve()
    assert Path(edge_kv["LAUNCHER"]).resolve() == weird_venv_py.resolve()

    # 3. Verify safe fallback when pyvenv.cfg is missing (clears stale __PYVENV_LAUNCHER__).
    (weird_venv / "pyvenv.cfg").unlink()
    env = os.environ.copy()
    env["__PYVENV_LAUNCHER__"] = "C:\\stale\\python.exe"
    fb_proc = subprocess.run(
        ["cmd.exe", "/d", "/c", str(edge_harness)],
        capture_output=True,
        text=True,
        check=True,
        env=env,
        timeout=15,
    )
    fb_kv = dict(line.strip().split("=", 1) for line in fb_proc.stdout.splitlines() if "=" in line)
    assert Path(fb_kv["PY_EXE"]).resolve() == weird_venv_py.resolve()
    assert fb_kv["LAUNCHER"] == ""


def test_gamer_cmd_wrappers_resolve_venv_and_skip_elevated_exec_when_admin() -> None:
    tools_dir = Path(__file__).resolve().parents[1] / "tools"
    assert (tools_dir / "_resolve_venv_python.cmd").is_file()

    for name in ("ok-ef-gamer.cmd", "sra-gamer.cmd", "onedragon-gamer.cmd", "cwagent-gamer.cmd"):
        content = (tools_dir / name).read_text(encoding="utf-8")
        assert "_resolve_venv_python.cmd" in content, name
        assert '"%PY_EXE%"' in content, name

    okef_cmd = (tools_dir / "ok-ef-gamer.cmd").read_text(encoding="utf-8")
    assert "yomori_okef_runner.py" in okef_cmd
    assert "yomori_elevated_exec.py" not in okef_cmd

    for name in ("sra-gamer.cmd", "onedragon-gamer.cmd", "cwagent-gamer.cmd"):
        content = (tools_dir / name).read_text(encoding="utf-8")
        assert "fltmc >nul 2>&1" in content, name
        assert "yomori_elevated_exec.py" in content, name
        assert "goto :" in content, name
