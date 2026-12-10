"""Run a SaveMyLiver game assistant command elevated inside a Yomori secondary session, preserving exit code and stop propagation."""

from __future__ import annotations

import argparse
import ctypes
import json
import os
import shutil
import subprocess
import sys
import tempfile
import time
import uuid
from ctypes import wintypes
from pathlib import Path

PROCESS_QUERY_LIMITED_INFORMATION = 0x1000
STILL_ACTIVE = 259


def _configure_win32_apis() -> None:
    if os.name != "nt":
        return
    kernel32 = ctypes.windll.kernel32
    kernel32.OpenProcess.argtypes = [wintypes.DWORD, wintypes.BOOL, wintypes.DWORD]
    kernel32.OpenProcess.restype = wintypes.HANDLE
    kernel32.GetExitCodeProcess.argtypes = [wintypes.HANDLE, ctypes.POINTER(wintypes.DWORD)]
    kernel32.GetExitCodeProcess.restype = wintypes.BOOL
    kernel32.CloseHandle.argtypes = [wintypes.HANDLE]
    kernel32.CloseHandle.restype = wintypes.BOOL

    shell32 = ctypes.windll.shell32
    shell32.IsUserAnAdmin.argtypes = []
    shell32.IsUserAnAdmin.restype = wintypes.BOOL
    shell32.ShellExecuteW.argtypes = [
        wintypes.HWND,
        wintypes.LPCWSTR,
        wintypes.LPCWSTR,
        wintypes.LPCWSTR,
        wintypes.LPCWSTR,
        ctypes.c_int,
    ]
    shell32.ShellExecuteW.restype = wintypes.HINSTANCE


_configure_win32_apis()


def is_admin() -> bool:
    if os.name != "nt":
        return True
    return bool(ctypes.windll.shell32.IsUserAnAdmin())


def is_pid_alive(pid: int) -> bool:
    if pid <= 0 or os.name != "nt":
        return False
    handle = ctypes.windll.kernel32.OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, False, pid)
    if not handle:
        return False
    try:
        code = ctypes.c_ulong()
        if not ctypes.windll.kernel32.GetExitCodeProcess(handle, ctypes.byref(code)):
            return False
        return code.value == STILL_ACTIVE
    finally:
        ctypes.windll.kernel32.CloseHandle(handle)


def resolve_direct_python(python_exe: str | Path) -> tuple[str, dict[str, str]]:
    """Resolve a Windows venv python.exe shim to its real base interpreter via pyvenv.cfg.

    Returns ``(direct_executable, extra_env)`` where ``extra_env`` carries PEP 405
    ``__PYVENV_LAUNCHER__`` so CPython activates the exact virtual environment directly
    without spawning an intermediate ``venvlauncher.exe`` process. Falls back to the
    original executable with an empty env dict whenever resolution is inapplicable or unsafe.
    """
    raw = str(python_exe)
    if os.name != "nt" or not raw.strip():
        return raw, {}
    exe_path = Path(raw)
    exe_name = exe_path.name.lower()
    if exe_name not in {"python.exe", "pythonw.exe"} or exe_path.parent == Path("."):
        return raw, {}
    abs_exe = Path(os.path.abspath(raw))
    if abs_exe.parent.name.lower() not in {"scripts", "bin"} or not abs_exe.is_file():
        return raw, {}
    cfg_path = abs_exe.parent.parent / "pyvenv.cfg"
    if not cfg_path.is_file():
        return raw, {}
    try:
        cfg_lines = cfg_path.read_text(encoding="utf-8", errors="replace").splitlines()
    except OSError:
        return raw, {}
    home_dir = ""
    for line in cfg_lines:
        if "=" not in line:
            continue
        key, val = line.split("=", 1)
        if key.strip().lower() == "home":
            home_dir = val.strip().strip('"')
            break
    if not home_dir:
        return raw, {}
    home_path = Path(home_dir)
    if not home_path.is_absolute():
        home_path = cfg_path.parent / home_path
    candidate = home_path / abs_exe.name
    if not candidate.is_file():
        return raw, {}
    try:
        if candidate.resolve() == abs_exe.resolve():
            return raw, {}
    except OSError:
        return raw, {}
    return str(candidate.resolve()), {"__PYVENV_LAUNCHER__": str(abs_exe)}


def unwrap_venv_launcher_argv(argv: list[str]) -> tuple[list[str], dict[str, str]]:
    """Bypass a Windows venv python.exe shim in argv[0] while preserving venv activation."""
    if not argv:
        return [], {}
    direct_exe, launcher_env = resolve_direct_python(argv[0])
    if not launcher_env:
        return list(argv), {}
    return [direct_exe, *argv[1:]], launcher_env


def _atomic_write_json(target: Path, payload: dict[str, object]) -> None:
    tmp = target.with_suffix(".tmp")
    tmp.write_text(json.dumps(payload, ensure_ascii=False), encoding="utf-8")
    tmp.replace(target)


def _run_elevated_worker(work_dir: Path) -> int:
    req = json.loads((work_dir / "request.json").read_text(encoding="utf-8"))
    argv: list[str] = list(req["argv"])
    cwd = str(req["cwd"])
    parent_pid = int(req["parent_pid"])
    env = os.environ.copy()
    launch_argv, launcher_env = unwrap_venv_launcher_argv(argv)
    env.update(launcher_env)
    for key, val in dict(req.get("env", {})).items():
        env[str(key)] = str(val)

    _atomic_write_json(work_dir / "started.json", {"worker_pid": os.getpid()})
    stdout_log = work_dir / "stdout.log"
    stderr_log = work_dir / "stderr.log"
    with stdout_log.open("wb") as out_fh, stderr_log.open("wb") as err_fh:
        proc = subprocess.Popen(launch_argv, cwd=cwd, env=env, stdout=out_fh, stderr=err_fh)
        rc: int | None = None
        try:
            while True:
                rc = proc.poll()
                if rc is not None:
                    break
                if (work_dir / "stop.flag").exists() or not is_pid_alive(parent_pid):
                    subprocess.run(
                        ["taskkill", "/F", "/T", "/PID", str(proc.pid)],
                        check=False,
                        capture_output=True,
                    )
                    rc = proc.wait(timeout=10)
                    break
                time.sleep(0.5)
        finally:
            final_rc = 130 if rc is None else int(rc)
            _atomic_write_json(work_dir / "result.json", {"returncode": final_rc})
    return final_rc


def _replay_logs(work_dir: Path) -> None:
    for filename, stream in (("stdout.log", sys.stdout), ("stderr.log", sys.stderr)):
        log_path = work_dir / filename
        if not log_path.is_file():
            continue
        data = log_path.read_bytes()
        if not data:
            continue
        buf = getattr(stream, "buffer", None)
        if buf is not None:
            buf.write(data)
            buf.flush()
        else:
            stream.write(data.decode("utf-8", errors="replace"))
            stream.flush()


def run_command_elevated(
    argv: list[str],
    *,
    cwd: Path,
    extra_env: dict[str, str] | None = None,
    timeout: float | None = None,
) -> int:
    if not argv:
        raise ValueError("argv must not be empty")
    if is_admin():
        launch_argv, launcher_env = unwrap_venv_launcher_argv(list(argv))
        launch_env = os.environ.copy()
        launch_env.update(launcher_env)
        if extra_env:
            launch_env.update(extra_env)
        return subprocess.run(launch_argv, check=False, cwd=str(cwd), env=launch_env, timeout=timeout).returncode

    work_dir = Path(tempfile.gettempdir()) / f"savemyliver-elev-{uuid.uuid4().hex[:12]}"
    work_dir.mkdir(parents=True, exist_ok=True)
    subprocess.run(
        ["icacls", str(work_dir), "/grant", "*S-1-5-11:(OI)(CI)(M)"],
        check=True,
        capture_output=True,
    )
    try:
        req = {
            "argv": argv,
            "cwd": str(cwd),
            "parent_pid": os.getpid(),
            "env": extra_env or {},
        }
        _atomic_write_json(work_dir / "request.json", req)

        params = subprocess.list2cmdline([str(Path(__file__).resolve()), "--elevated-worker", str(work_dir)])
        ret_ptr = ctypes.windll.shell32.ShellExecuteW(
            None,
            "runas",
            sys.executable,
            params,
            str(cwd),
            0,  # SW_HIDE for helper wrapper; GUI/child windows create their own windows normally
        )
        ret = int(ret_ptr or 0)
        if ret <= 32:
            raise RuntimeError(f"ShellExecuteW(runas) failed with code {ret}")

        started_deadline = time.monotonic() + 20.0
        run_deadline = (time.monotonic() + timeout) if timeout is not None else None
        started_file = work_dir / "started.json"
        result_file = work_dir / "result.json"
        while not started_file.is_file() and not result_file.is_file():
            if time.monotonic() > started_deadline:
                raise RuntimeError("Timed out waiting for elevated worker startup")
            time.sleep(0.2)

        worker_pid = 0
        if started_file.is_file():
            try:
                worker_pid = int(json.loads(started_file.read_text(encoding="utf-8")).get("worker_pid", 0))
            except (OSError, ValueError, json.JSONDecodeError):
                worker_pid = 0

        while not result_file.is_file():
            if run_deadline is not None and time.monotonic() > run_deadline:
                (work_dir / "stop.flag").write_text("timeout", encoding="utf-8")
                time.sleep(1.0)
                raise TimeoutError(f"Elevated command timed out after {timeout}s")
            if worker_pid > 0 and not is_pid_alive(worker_pid):
                # Re-check once after exit in case result.json landed right before process termination.
                time.sleep(0.2)
                if result_file.is_file():
                    break
                raise RuntimeError(f"Elevated worker (pid={worker_pid}) terminated without writing result.json")
            time.sleep(0.5)

        _replay_logs(work_dir)
        result = json.loads(result_file.read_text(encoding="utf-8"))
        return int(result["returncode"])
    except KeyboardInterrupt:
        (work_dir / "stop.flag").write_text("stop", encoding="utf-8")
        time.sleep(1.0)
        return 130
    finally:
        shutil.rmtree(work_dir, ignore_errors=True)


def main(argv: list[str] | None = None) -> int:
    raw = list(sys.argv[1:] if argv is None else argv)
    cmd: list[str] = []
    if "--" in raw:
        idx = raw.index("--")
        cmd = raw[idx + 1 :]
        raw = raw[:idx]

    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--elevated-worker", type=Path, default=None)
    parser.add_argument("--cwd", type=Path, default=None)
    parser.add_argument("--env", action="append", default=[], metavar="KEY=VALUE")
    parser.add_argument("--timeout", type=float, default=None, help="Optional timeout in seconds for the elevated command")
    if not cmd:
        parser.add_argument("cmd", nargs=argparse.REMAINDER)
    args = parser.parse_args(raw)

    if args.elevated_worker is not None:
        return _run_elevated_worker(args.elevated_worker.resolve())

    if not cmd:
        cmd = list(getattr(args, "cmd", []))
    if not cmd:
        parser.error("missing target command after --")

    extra_env: dict[str, str] = {}
    for item in args.env:
        if "=" not in item:
            parser.error(f"expected KEY=VALUE for --env, got: {item!r}")
        k, v = item.split("=", 1)
        extra_env[k] = v

    cwd = (args.cwd or Path.cwd()).resolve()
    kwargs: dict[str, object] = {"cwd": cwd, "extra_env": extra_env}
    if args.timeout is not None:
        kwargs["timeout"] = args.timeout
    return run_command_elevated(cmd, **kwargs)


if __name__ == "__main__":
    raise SystemExit(main())
