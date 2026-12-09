"""Preflight and elevated session-scoped launcher for SaveMyLiver's third_party/OK-EF."""

from __future__ import annotations

import argparse
import ast
import ctypes
import importlib.metadata
import importlib.util
import json
import os
import subprocess
import sys
from ctypes import wintypes
from pathlib import Path
from typing import Any

REQUIRED_PACKAGES = ("ok-script", "onnxocr-ppocrv5", "openvino", "PySide6-Essentials")
SUCCESS_EXIT_MARKER = "TaskExecutor:Successfully Executed Task, Exiting Game and App!"
POST_SUCCESS_ERROR_MARKERS = ("TaskExecutor:Exception", "Traceback (most recent call last):")
_ELEVATED_EXEC_MODULE: Any = None


def _log_size(log_file: Path) -> int:
    try:
        return log_file.stat().st_size if log_file.is_file() else 0
    except OSError:
        return 0


def _completed_before_teardown_crash(log_file: Path, start_offset: int) -> bool:
    if not log_file.is_file():
        return False
    try:
        with log_file.open("rb") as fh:
            size = fh.seek(0, os.SEEK_END)
            offset = start_offset if 0 <= start_offset <= size else max(0, size - 65536)
            fh.seek(offset)
            tail = fh.read().decode("utf-8", errors="replace")
    except OSError:
        return False
    pos = tail.rfind(SUCCESS_EXIT_MARKER)
    if pos < 0:
        return False
    after = tail[pos + len(SUCCESS_EXIT_MARKER) :]
    return not any(err in after for err in POST_SUCCESS_ERROR_MARKERS)


def _extract_onetime_task_classes(config_py: Path) -> list[str]:
    tree = ast.parse(config_py.read_text(encoding="utf-8"), filename=str(config_py))
    for node in ast.walk(tree):
        if not isinstance(node, ast.Dict):
            continue
        for key, val in zip(node.keys, node.values, strict=False):
            if isinstance(key, ast.Constant) and key.value == "onetime_tasks" and isinstance(val, (ast.List, ast.Tuple)):
                classes: list[str] = []
                for item in val.elts:
                    if (
                        isinstance(item, (ast.List, ast.Tuple))
                        and len(item.elts) >= 2
                        and isinstance(item.elts[1], ast.Constant)
                        and isinstance(item.elts[1].value, str)
                    ):
                        classes.append(item.elts[1].value)
                if classes:
                    return classes
    return []


def resolve_task_index(okef_root: Path, class_name: str) -> int:
    okef_root = okef_root.resolve(strict=True)
    config_py = okef_root / "src" / "config.py"
    if config_py.is_file():
        classes = _extract_onetime_task_classes(config_py)
        if class_name in classes:
            return classes.index(class_name) + 1
    okef_str = str(okef_root)
    if okef_str not in sys.path:
        sys.path.insert(0, okef_str)
    from src.config import config

    tasks = config.get("onetime_tasks", [])
    for idx, entry in enumerate(tasks, start=1):
        if isinstance(entry, (list, tuple)) and len(entry) >= 2 and entry[1] == class_name:
            return idx
    raise ValueError(f"OK-EF onetime_tasks does not contain {class_name!r}")


def inspect_okef(okef_root: Path) -> dict[str, object]:
    okef_root = okef_root.resolve(strict=True)
    main_py = okef_root / "main.py"
    if not main_py.is_file():
        raise ValueError(f"OK-EF main.py is missing: {main_py}")
    versions = {pkg: importlib.metadata.version(pkg) for pkg in REQUIRED_PACKAGES}
    daily_reward_idx = resolve_task_index(okef_root, "DailyRewardTask")
    daily_task_idx = resolve_task_index(okef_root, "DailyTask")
    return {
        "root": str(okef_root),
        "python": sys.executable,
        "packages": versions,
        "dailyTaskIndex": daily_task_idx,
        "dailyRewardTaskIndex": daily_reward_idx,
    }


def _load_elevated_exec() -> Any:
    global _ELEVATED_EXEC_MODULE
    if _ELEVATED_EXEC_MODULE is not None:
        return _ELEVATED_EXEC_MODULE
    helper_path = Path(__file__).resolve().with_name("yomori_elevated_exec.py")
    spec = importlib.util.spec_from_file_location("_savemyliver_yomori_elevated_exec", helper_path)
    if spec is None or spec.loader is None:
        raise RuntimeError(f"cannot load elevated helper: {helper_path}")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    _ELEVATED_EXEC_MODULE = module
    return module


def run_command_elevated(
    argv: list[str],
    *,
    cwd: Path,
    extra_env: dict[str, str] | None = None,
    timeout: float | None = None,
) -> int:
    """In-process bridge to yomori_elevated_exec.run_command_elevated (avoids spawning an extra Python layer)."""
    return int(_load_elevated_exec().run_command_elevated(argv, cwd=cwd, extra_env=extra_env, timeout=timeout))


def _is_admin() -> bool:
    return bool(_load_elevated_exec().is_admin())


def _current_windows_session_id() -> int | None:
    if os.name != "nt":
        return None
    kernel32 = ctypes.windll.kernel32
    kernel32.ProcessIdToSessionId.argtypes = [wintypes.DWORD, ctypes.POINTER(wintypes.DWORD)]
    kernel32.ProcessIdToSessionId.restype = wintypes.BOOL
    sid = wintypes.DWORD()
    if not kernel32.ProcessIdToSessionId(os.getpid(), ctypes.byref(sid)):
        return None
    return int(sid.value)


def _close_session_endfield(okef_root: Path, *, timeout: float = 30.0) -> None:
    if _is_admin() and os.name == "nt":
        sid = _current_windows_session_id()
        if sid is None:
            print(
                "[yomori_okef_runner] failed to resolve current Windows session id; skipping taskkill",
                file=sys.stderr,
            )
            return
        for img in ("Endfield.exe", "PlatformProcess.exe"):
            try:
                subprocess.run(
                    ["taskkill", "/F", "/FI", f"SESSION eq {sid}", "/IM", img],
                    capture_output=True,
                    check=False,
                    timeout=timeout,
                )
            except subprocess.TimeoutExpired:
                print(
                    f"[yomori_okef_runner] timed out after {timeout:.0f}s closing session {img}",
                    file=sys.stderr,
                )
        return

    cleanup_code = (
        "import ctypes, os, subprocess; "
        "from ctypes import wintypes; "
        "k = ctypes.windll.kernel32; "
        "k.ProcessIdToSessionId.argtypes = [wintypes.DWORD, ctypes.POINTER(wintypes.DWORD)]; "
        "k.ProcessIdToSessionId.restype = wintypes.BOOL; "
        "sid = wintypes.DWORD(); "
        "k.ProcessIdToSessionId(os.getpid(), ctypes.byref(sid)) and "
        "[subprocess.run(['taskkill', '/F', '/FI', f'SESSION eq {sid.value}', '/IM', img], capture_output=True) "
        "for img in ('Endfield.exe', 'PlatformProcess.exe')]"
    )
    try:
        run_command_elevated(
            [sys.executable, "-X", "utf8", "-c", cleanup_code],
            cwd=okef_root,
            timeout=timeout,
        )
    except (subprocess.TimeoutExpired, TimeoutError):
        print(f"[yomori_okef_runner] timed out after {timeout:.0f}s closing session Endfield processes", file=sys.stderr)


def main(argv: list[str] | None = None) -> int:
    raw = list(sys.argv[1:] if argv is None else argv)
    parser = argparse.ArgumentParser(description=__doc__, add_help=True)
    parser.add_argument("--okef-root", required=True, type=Path)
    parser.add_argument("--check", action="store_true")
    parser.add_argument("--close-game", action="store_true")
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--daily", action="store_true")
    mode.add_argument("--daily-reward", action="store_true")
    mode.add_argument("--task-class", default="")
    known, passthrough = parser.parse_known_args(raw)

    okef_root = known.okef_root.resolve(strict=True)
    info = inspect_okef(okef_root)
    if known.check:
        print(json.dumps(info, ensure_ascii=False))
        return 0

    target_args = list(passthrough)
    if known.daily or known.daily_reward or known.task_class:
        if known.task_class.strip():
            cls = known.task_class.strip()
        elif known.daily:
            cls = "DailyTask"
        else:
            cls = "DailyRewardTask"
        idx = resolve_task_index(okef_root, cls)
        target_args = ["-t", str(idx), "-e", *target_args]

    cmd = [
        sys.executable,
        "-X",
        "utf8",
        str(okef_root / "main.py"),
        *target_args,
    ]
    log_file = okef_root / "logs" / "ok-script.log"
    log_offset = _log_size(log_file)
    try:
        rc = int(run_command_elevated(cmd, cwd=okef_root))
    finally:
        if known.close_game:
            try:
                _close_session_endfield(okef_root)
            except Exception as exc:
                print(
                    f"[yomori_okef_runner] failed to close session Endfield processes: {exc}",
                    file=sys.stderr,
                )
    if rc not in (0, 130) and _completed_before_teardown_crash(log_file, log_offset):
        print(
            f"[yomori_okef_runner] OK-EF completed task and game exit cleanly before Qt/OpenVINO teardown (rc={rc}); normalizing exit code to 0.",
            file=sys.stderr,
        )
        return 0
    return rc


if __name__ == "__main__":
    raise SystemExit(main())
