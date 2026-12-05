"""Verify a local OKWW executor against RustDeskMCP, without live input."""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import shutil
import sys
import tempfile
import uuid
from pathlib import Path

from okww_safety import require_no_safety_stop
from rustdesk_dualpc import ROOT, RUNS, SIZE

from savemyliver.backends.okww.remote_device import OkwwRemoteDevice
from savemyliver.backends.rustdesk.client import RustDeskMcpAdapter, RustDeskMcpControl

VERSION = "v3.8.14"
PROFILE = ROOT / "adapters/okww/diagnostic-v3.8.14.json"


def verify_runtime_profile(working: Path, profile_path: Path, expected_version: str) -> dict[str, object]:
    profile = json.loads(profile_path.read_text(encoding="utf-8"))
    digests = profile["sha256"]
    if profile["version"] != expected_version or "config.py" not in digests:
        raise RuntimeError("invalid stock OKWW compatibility profile")
    root = working.resolve(strict=True)
    for relative, digest in digests.items():
        path = root / relative
        if not path.resolve().is_relative_to(root) or not path.is_file():
            raise RuntimeError(f"stock OKWW file unavailable: {relative}")
        if hashlib.sha256(path.read_bytes()).hexdigest() != digest:
            raise RuntimeError(f"stock OKWW fingerprint mismatch: {relative}")
    for relative in profile["must_not_exist"]:
        try:
            (root / relative).lstat()
        except FileNotFoundError:
            continue
        raise RuntimeError(f"unexpected patch artifact in stock OKWW: {relative}")
    return {"state": "stock_compatible", "okww": expected_version, "files_checked": len(digests)}


def load_runtime(working: Path, directory: Path, *, expected_version: str = VERSION, load_tasks: bool = True):
    """Use the installed Python and native task code without changing installed config."""
    working = working.resolve(strict=True)
    sys.path.insert(0, str(working))
    os.chdir(working)
    from config import config, version
    from ok import OK

    if version != expected_version:
        raise RuntimeError(f"expected OKWW {expected_version}; found {version}")
    settings = dict(config)
    for name in ("windows", "adb", "browser", "gui", "blur_area"):
        settings.pop(name, None)
    configs = directory / "configs"
    configs.mkdir()
    task_configs = (
        "DailyTask", "TacetTask", "ForgeryTask", "SimulationTask", "CultivationTask",
        "NightmareNestTask", "GardenTask", "FarmEchoTask", "Game Hotkey", "Character Config",
    )
    for name in task_configs:
        source = working / "configs" / f"{name}.json"
        if source.is_file():
            shutil.copyfile(source, configs / source.name)
    settings.update(
        use_gui=False,
        check_mutex=False,
        trigger_tasks=[],
        config_folder=str(configs),
        debug=False,
        disable_file_log=True,
        mcp={"enabled": False},
        screenshots_folder=str(directory),
    )
    if not load_tasks:
        settings.update(onetime_tasks=[], custom_tasks=False, task_folder=None)
    sys.argv[:] = [sys.argv[0]]
    return OK(settings)


def run_job(runtime, device, fn, timeout: float, *, name: str = "SaveMyLiver OKWW RustDesk"):
    executor = runtime.task_executor
    if (
        executor.device_manager.interaction is not None
        or executor.device_manager.capture_method is not None
        or executor.trigger_tasks
    ):
        raise RuntimeError("native fallback device or background tasks are enabled")
    job = executor.submit(fn, name=name, capture=device, interaction=device)
    try:
        return job.future.result(timeout=timeout)
    finally:
        if not job.future.done():
            device.stop("OKWW task cancelled or timed out; no retry")
            job.cancel()
        device.on_destroy()
        runtime.exit_event.set()
        if executor.thread is not None:
            executor.thread.join(timeout=5)


def selftest(working: Path, directory: Path, *, expected_version: str = VERSION) -> dict[str, object]:
    """Exercise the exact installed executor API without connecting or running DailyTask."""
    from PIL import Image

    class MockRemote:
        connected = True
        remote_size = SIZE

        def __init__(self):
            self.events = []
            self.frame_generation = 0

        def wait_for_new_frame(self, after_generation, timeout=5.0):
            self.frame_generation = max(self.frame_generation + 1, (after_generation or -1) + 1)
            return True

        def send_key(self, **event):
            self.events.append(event)
            return 0.0

        def capture_image(self):
            return Image.new("RGB", SIZE, (11, 22, 33)), 0.0

    device = OkwwRemoteDevice(MockRemote(), lambda: None, SIZE)
    runtime = load_runtime(working, directory, expected_version=expected_version)

    def smoke():
        if runtime.task_executor.method is not device or runtime.task_executor.interaction is not device:
            raise RuntimeError("the installed executor did not apply both device overrides")
        frame = runtime.task_executor.method.get_frame()
        if frame.shape != (1080, 1920, 3) or frame[0, 0].tolist() != [33, 22, 11]:
            raise RuntimeError("incorrect OKWW frame shape or color channel order")
        from src.task.DailyTask import DailyTask

        daily = runtime.task_executor.get_task_by_class(DailyTask)
        if daily is None:
            raise RuntimeError("native DailyTask was not registered")
        daily.send_key("f2", after_sleep=0, down_time=0)
        if [event["down"] for event in device.rdp.events] != [True, False]:
            raise RuntimeError("the installed task did not use the input override")
        return {"state": "offline_ok", "okww": expected_version, "pixels": "BGR"}

    try:
        return run_job(runtime, device, smoke, timeout=45)
    finally:
        runtime.quit()


def inspect(working, directory, peer_id, url):
    stop_file = directory / "STOP"
    with RustDeskMcpControl(RustDeskMcpAdapter(url, read_only=True), size=SIZE) as control:
        def permit():
            if stop_file.exists():
                raise RuntimeError("operator requested STOP")
            require_no_safety_stop(ROOT)
            if not control.connected or control.peer_id != peer_id:
                raise RuntimeError("RustDesk peer is disconnected or identity changed")

        require_no_safety_stop(ROOT)
        control.connect(peer_id)
        permit()
        runtime = load_runtime(working, directory, expected_version=VERSION, load_tasks=False)
        try:
            device = OkwwRemoteDevice(control, permit, SIZE, timeout=30, frame_timeout=10)

            def capture():
                executor = runtime.task_executor
                if executor.method is not device or executor.interaction is not device:
                    raise RuntimeError("OKWW device overrides were not applied")
                frame = executor.method.get_frame()
                if frame.shape != (SIZE[1], SIZE[0], 3) or frame.dtype.name != "uint8":
                    raise RuntimeError("invalid OKWW frame layout")
                from PIL import Image

                path = directory / "okww-frame.png"
                Image.fromarray(frame[:, :, ::-1]).save(path)
                return {
                    "state": "okww_observation_only", "okww": VERSION, "transport": "rustdesk-mcp",
                    "peer_id": peer_id, "size": list(SIZE), "pixels": "BGR",
                    "frame": str(path), "input_enabled": False, "game_identity_verified": False,
                }

            return run_job(runtime, device, capture, 30, name="SaveMyLiver OKWW RustDesk Inspect")
        finally:
            runtime.quit()


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("mode", choices=("selftest", "inspect"))
    parser.add_argument("--working-dir", type=Path, required=True)
    parser.add_argument("--peer-id")
    parser.add_argument("--url", default="http://127.0.0.1:59940/mcp")
    args = parser.parse_args(argv)
    if (args.mode == "inspect") != bool(args.peer_id):
        parser.error("--peer-id is required for inspect and not allowed for selftest")
    verify_runtime_profile(args.working_dir, PROFILE, VERSION)
    if args.mode == "selftest":
        with tempfile.TemporaryDirectory(dir=os.environ.get("PI_SCRATCH_DIR")) as directory:
            result = selftest(args.working_dir, Path(directory), expected_version=VERSION)
    else:
        directory = RUNS / uuid.uuid4().hex
        directory.mkdir(parents=True)
        result = inspect(args.working_dir, directory, args.peer_id, args.url)
        (directory / "okww-summary.json").write_text(json.dumps(result, indent=2), encoding="utf-8")
    print(json.dumps(result))


if __name__ == "__main__":
    main()
