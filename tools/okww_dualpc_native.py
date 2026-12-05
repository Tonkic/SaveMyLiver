"""Stage a pinned OKWW-DualPC preview and run its read-only RustDesk window check."""

import argparse
import ctypes
import hashlib
import json
import ntpath
import os
import shutil
import subprocess
from pathlib import Path, PureWindowsPath
from zipfile import BadZipFile, ZipFile


def _is_windows_reserved(part: str) -> bool:
    if hasattr(ntpath, "isreserved"):
        return ntpath.isreserved(part)
    return PureWindowsPath(part).is_reserved()


def process_session(pid: int) -> int:
    session = ctypes.c_uint32()
    if not ctypes.windll.kernel32.ProcessIdToSessionId(pid, ctypes.byref(session)):
        raise RuntimeError(f"cannot resolve Windows session for PID {pid}")
    return session.value

VERSION = "v0.2.0-beta.127"
ARCHIVES = (
    (655225270, "da8af8ccef0ae99c36ffdc1325b90f8fb3cf4a4157d54e99f927956d985413ca"),
    (22544940, "0e28dc08bc9cd36f057bed8a09f6d7c7f87443bb6f228f3c86bcb9f6ce3a2307"),
)
EXE = "native_runtime_check.exe"
REQUIRED = (
    EXE, "OKWW-DualPC-Native-Dev.exe", "native/resources/catalog.json",
    "assets/coco_annotations.json", "workshop-engine/runtime/python.exe",
)
STAMP = "savemyliver-native-preview.json"


def sha256(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def extract(archive, output):
    seen = set()
    with ZipFile(archive) as zipped:
        for member in zipped.infolist():
            parts = member.filename.rstrip("/").split("/")
            if (parts[0] != "OKWW-DualPC-full" or any(
                not p or p in {".", ".."} or p.rstrip(" .") != p or "\\" in p or ":" in p
                or _is_windows_reserved(p) for p in parts
            )):
                raise ValueError("unexpected path in upstream archive")
            if member.is_dir():
                continue
            relative = "/".join(parts[1:]).casefold()
            if not relative or relative in seen or relative == STAMP:
                raise ValueError("duplicate or reserved path in upstream archive")
            seen.add(relative)
            path = output.joinpath(*parts[1:])
            path.parent.mkdir(parents=True, exist_ok=True)
            with zipped.open(member) as source, path.open("wb") as target:
                shutil.copyfileobj(source, target)


def stage(environment, update, output):
    archives = (environment, update)
    for path, (size, digest) in zip(archives, ARCHIVES, strict=True):
        if path.stat().st_size != size or sha256(path) != digest:
            raise RuntimeError(f"incomplete or mismatched {VERSION} archive: {path.name}")
    output = output.absolute()
    # Reserve a new directory; never overlay an existing installation.
    output.mkdir()
    try:
        for path in archives:
            extract(path, output)
        if not all((output / relative).is_file() for relative in REQUIRED):
            raise RuntimeError("staged DualPC package is missing required native files")
        row = {"version": VERSION, "checker_sha256": sha256(output / EXE)}
        (output / STAMP).write_text(json.dumps(row), encoding="utf-8")
    except (OSError, RuntimeError, ValueError, BadZipFile):
        shutil.rmtree(output)
        raise
    return {"state": "staged_only", "version": VERSION, "package": str(output)}


def query_session_value(session, field, value_type):
    api = ctypes.windll.wtsapi32
    buffer, size = ctypes.c_void_p(), ctypes.c_uint32()
    if not api.WTSQuerySessionInformationW(0, session, field, ctypes.byref(buffer), ctypes.byref(size)):
        raise RuntimeError("cannot verify the Windows session status")
    try:
        if size.value < ctypes.sizeof(value_type):
            raise RuntimeError("incomplete Windows session status")
        return value_type.from_address(buffer.value).value
    finally:
        api.WTSFreeMemory(buffer)


def session_guard(expected_session):
    current = process_session(os.getpid())
    if current <= 0 or current != expected_session:
        raise RuntimeError("run the preview inside the specified interactive Windows session")
    if query_session_value(current, 8, ctypes.c_uint32) != 0:  # WTSConnectState: WTSActive
        raise RuntimeError("the Windows session must be active")
    protocol = query_session_value(current, 16, ctypes.c_uint16)  # WTSClientProtocolType
    console = ctypes.windll.kernel32.WTSGetActiveConsoleSessionId()
    if not ((protocol == 0 and current == console) or (protocol == 2 and current != console)):
        raise RuntimeError("expected the active Windows console or an active RDP session")


def is_rustdesk(row, executable):
    path = row.get("exe")
    return isinstance(path, str) and PureWindowsPath(path) == PureWindowsPath(executable)


def select_window(rows, hwnd, title, executable, session):
    matches = [row for row in rows if row.get("kind") == "window" and row.get("hwnd") == hwnd]
    if len(matches) != 1:
        raise RuntimeError("the requested RustDesk window is missing or ambiguous")
    row = matches[0]
    pid = row.get("pid")
    if (row.get("title") != title or not is_rustdesk(row, executable)
            or type(pid) is not int or pid <= 0 or process_session(pid) != session):
        raise RuntimeError("RustDesk window identity changed or belongs to another session")
    return row


def run_checker(package, report, *args):
    cmd = [str(package / EXE), "--root", str(package), "--report", str(report), *args]
    result = subprocess.run(cmd, cwd=package, capture_output=True, timeout=20, check=False)
    if not report.is_file():
        raise RuntimeError(f"native checker did not produce a report (exit {result.returncode})")
    row = json.loads(report.read_text(encoding="utf-8"))
    if result.returncode or row.get("ok") is not True or row.get("hardware_input_sent") is not False:
        raise RuntimeError(f"native checker failed; see {report}")
    return row


def inspect(package, output, *, session, executable, hwnd=None, title=None):
    session_guard(session)
    package = package.resolve(strict=True)
    executable = executable.resolve(strict=True)
    if executable.name.casefold() not in {"rustdesk.exe", "rustdeskmcp.exe"}:
        raise ValueError("expected a RustDesk client executable")
    stamp = json.loads((package / STAMP).read_text(encoding="utf-8"))
    if stamp != {"version": VERSION, "checker_sha256": sha256(package / EXE)}:
        raise RuntimeError("staged native checker version or fingerprint changed")
    output = output.absolute()
    output.mkdir()

    def list_targets(name):
        listing = run_checker(package, output / name, "--desktop-targets")
        return listing["targets"]

    targets = list_targets("targets.json")
    if hwnd is None:
        windows = [row for row in targets if row.get("kind") == "window" and is_rustdesk(row, executable)]
        return {"state": "windows_listed", "windows": windows, "input_enabled": False}
    pinned = select_window(targets, hwnd, title, executable, session)
    config = {
        "capture": {"source": "desktop", "local_backend": "DXGI", "recognition_mode": "remote",
                    "local_target": pinned, "dxgi_follow_refresh": False, "local_fps": 30},
        "kmbox": {"dry_run": True, "target_enabled": False},
    }
    path = output / "dualpc.json"
    path.write_text(json.dumps(config), encoding="utf-8")
    session_guard(session)
    report_path = output / "capture-report.json"
    report = run_checker(package, report_path, "--capture-config", str(path), "--capture-seconds", "3")
    after = select_window(list_targets("targets-after.json"), hwnd, title, executable, session)
    session_guard(session)
    if after["pid"] != pinned["pid"] or after["class"] != pinned["class"]:
        raise RuntimeError("the RustDesk window changed while sampling")
    if (report.get("frames_observed", 0) < 1 or report.get("preview_valid") is not True
            or not (output / "capture-frame.png").is_file()):
        raise RuntimeError(f"no valid preview frame; see {report_path}")
    return {"state": "native_capture_only", "report": str(report_path),
            "input_enabled": False, "game_frame_verified": False}


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="mode", required=True)
    prepare = commands.add_parser("stage", help="verify and extract both official archives")
    prepare.add_argument("--environment", required=True, type=Path)
    prepare.add_argument("--update", required=True, type=Path)
    preview = commands.add_parser("inspect", help="list or sample a RustDesk window in the current Windows session")
    preview.add_argument("--package", required=True, type=Path)
    preview.add_argument("--session-id", required=True, type=int)
    preview.add_argument("--rustdesk-exe", required=True, type=Path)
    preview.add_argument("--hwnd", type=lambda value: str(int(value, 0)))
    preview.add_argument("--title")
    for command in (prepare, preview):
        command.add_argument("--out", required=True, type=Path, help="new directory, not an existing install")
    args = parser.parse_args(argv)
    if args.mode == "stage":
        row = stage(args.environment, args.update, args.out)
    else:
        if bool(args.hwnd) != bool(args.title):
            parser.error("--hwnd and --title must be provided together")
        row = inspect(args.package, args.out, session=args.session_id, executable=args.rustdesk_exe,
                      hwnd=args.hwnd, title=args.title)
    print(json.dumps(row, ensure_ascii=True))


if __name__ == "__main__":
    main()
