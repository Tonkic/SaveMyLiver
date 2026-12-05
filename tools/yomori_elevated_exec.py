"""Run a SaveMyLiver game assistant command elevated inside a Gamer session, preserving exit code and stop propagation."""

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
from pathlib import Path

PROCESS_QUERY_LIMITED_INFORMATION = 0x1000
STILL_ACTIVE = 259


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
    for key, val in dict(req.get("env", {})).items():
        env[str(key)] = str(val)

    _atomic_write_json(work_dir / "started.json", {"worker_pid": os.getpid()})
    proc = subprocess.Popen(argv, cwd=cwd, env=env)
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


def run_command_elevated(
    argv: list[str],
    *,
    cwd: Path,
    extra_env: dict[str, str] | None = None,
) -> int:
    if not argv:
        raise ValueError("argv must not be empty")
    env = os.environ.copy()
    if extra_env:
        env.update(extra_env)

    if is_admin():
        return subprocess.run(argv, check=False, cwd=str(cwd), env=env).returncode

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
        ret = ctypes.windll.shell32.ShellExecuteW(
            None,
            "runas",
            sys.executable,
            params,
            str(cwd),
            0,  # SW_HIDE for helper wrapper; GUI/child windows create their own windows normally
        )
        if ret <= 32:
            raise RuntimeError(f"ShellExecuteW(runas) failed with code {ret}")

        started_deadline = time.monotonic() + 20.0
        started_file = work_dir / "started.json"
        result_file = work_dir / "result.json"
        while not started_file.is_file() and not result_file.is_file():
            if time.monotonic() > started_deadline:
                raise RuntimeError("Timed out waiting for elevated worker startup")
            time.sleep(0.2)

        while not result_file.is_file():
            time.sleep(0.5)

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
    return run_command_elevated(cmd, cwd=cwd, extra_env=extra_env)


if __name__ == "__main__":
    raise SystemExit(main())
