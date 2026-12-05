"""Supervised DualPC observation and one-step input through RustDeskMCP."""

from __future__ import annotations

import argparse
import contextlib
import hashlib
import io
import json
import sys
import time
import uuid
from pathlib import Path

from okww_safety import require_no_safety_stop
from PIL import Image, ImageChops, ImageStat

from savemyliver.backends.rustdesk.client import PTR_MOVE, RustDeskMcpAdapter, RustDeskMcpControl
from savemyliver.backends.rustdesk.combat import CombatControl
from savemyliver.execution.window_lease import WindowLease, window_lock_dir

ROOT = Path(__file__).resolve().parents[1]
RUNS = ROOT / "runs" / "services" / "rustdesk" / "dualpc"
SIZE = (1920, 1080)


class RustDeskTargetGuard:
    """Pin the RustDesk peer, desktop size, frame age and operator stop file."""

    def __init__(self, control: RustDeskMcpControl, peer_id: str, stop_file: Path) -> None:
        self.control = control
        self.peer_id = peer_id
        self.stop_file = stop_file
        self.last_frame = None

    def __call__(self) -> None:
        if self.stop_file.exists():
            raise RuntimeError("operator requested STOP")
        require_no_safety_stop(ROOT)
        if not self.control.connected or self.control.peer_id != self.peer_id:
            raise RuntimeError("RustDesk peer is disconnected or identity changed")
        if self.control.remote_size != SIZE:
            raise RuntimeError("RustDesk desktop size changed")
        frame = self.control.adapter.last_frame
        if frame is None or time.monotonic() - frame.captured_at > 5:
            raise RuntimeError("latest RustDesk frame is missing or expired")
        self.last_frame = frame


def save_frame(control: RustDeskMcpControl, path: Path) -> None:
    image, _ = control.capture_image()
    image.save(path, format="PNG")


def reviewed_reference(directory, peer_id, digest):
    directory = directory.resolve(strict=True)
    frame_path = directory / "before.png"
    summary = json.loads((directory / "summary.json").read_text(encoding="utf-8"))
    if (summary.get("state") != "observation_only" or summary.get("transport") != "rustdesk-mcp"
            or summary.get("peer_id") != peer_id or summary.get("display") != list(SIZE)
            or Path(summary.get("before", "")).resolve() != frame_path):
        raise ValueError("reference must come from an inspect run for this peer and display")
    if frame_path.stat().st_size > 16 * 1024**2:
        raise ValueError("reference PNG is too large")
    raw = frame_path.read_bytes()
    if hashlib.sha256(raw).hexdigest() != digest:
        raise ValueError("reviewed frame SHA-256 mismatch")
    with Image.open(io.BytesIO(raw)) as image:
        if image.format != "PNG" or image.size != SIZE:
            raise ValueError("invalid reviewed frame")
        return image.convert("RGB")


def verify_regions(reference, current, regions, point):
    if reference.size != SIZE or current.size != SIZE or len(regions) != 2:
        raise ValueError("expected a target and a separate window anchor")
    for x1, y1, x2, y2 in regions:
        if (not (0 <= x1 < x2 <= SIZE[0] and 0 <= y1 < y2 <= SIZE[1])
                or not (24 <= x2 - x1 <= 240 and 24 <= y2 - y1 <= 240)):
            raise ValueError("invalid reviewed region bounds")
    target, anchor = regions
    if point is not None and not (target[0] <= point[0] < target[2] and target[1] <= point[1] < target[3]):
        raise ValueError("click is outside the reviewed target")
    if (max(target[0], anchor[0]) < min(target[2], anchor[2])
            and max(target[1], anchor[1]) < min(target[3], anchor[3])):
        raise ValueError("window anchor must not overlap the target")
    for region in regions:
        old = reference.crop(region)
        if ImageStat.Stat(old.convert("L")).stddev[0] < 12:
            raise ValueError("reviewed region lacks distinguishing detail")
        diff = ImageChops.difference(old, current.crop(region))
        hist = diff.histogram()
        changed = sum(sum(hist[i * 256 + 33:(i + 1) * 256]) for i in range(3))
        if max(ImageStat.Stat(diff).mean) > 8 or changed / (old.width * old.height * 3) > 0.05:
            raise RuntimeError("reviewed target or window anchor changed; no input sent")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=("inspect", "click", "key"))
    parser.add_argument("--peer-id", required=True)
    parser.add_argument("--url", default="http://127.0.0.1:59940/mcp")
    parser.add_argument("--x", type=int)
    parser.add_argument("--y", type=int)
    parser.add_argument("--button", choices=("left", "right", "middle"), default="left")
    parser.add_argument("--hold-ms", type=int, help="Optional held click duration (40-500 ms) via desktop_input")
    parser.add_argument("--key")
    parser.add_argument("--desktop-key", action="store_true", help="Send key via desktop_input edges instead of keyboard_hotkey")
    parser.add_argument("--run-dir", type=Path)
    parser.add_argument("--execute-reviewed-click", action="store_true")
    parser.add_argument("--execute-reviewed-key", action="store_true")
    parser.add_argument("--reference-run", type=Path)
    parser.add_argument("--reference-sha256")
    parser.add_argument("--target-roi", nargs=4, type=int, metavar=("X1", "Y1", "X2", "Y2"))
    parser.add_argument("--anchor-roi", nargs=4, type=int, metavar=("X1", "Y1", "X2", "Y2"))
    args = parser.parse_args()

    if args.action == "click" and (args.x is None or args.y is None):
        parser.error("click requires --x and --y")
    if args.action == "key" and not args.key:
        parser.error("key requires --key")
    if args.action != "click" and (args.x is not None or args.y is not None or args.hold_ms is not None):
        parser.error("--x, --y and --hold-ms are only valid for click")
    if args.desktop_key and args.action != "key":
        parser.error("--desktop-key is only valid for key")
    if args.hold_ms is not None and not 40 <= args.hold_ms <= 500:
        parser.error("--hold-ms must be between 40 and 500")

    review_args = (args.reference_run, args.reference_sha256, args.target_roi, args.anchor_roi)
    reviewed = args.execute_reviewed_click or args.execute_reviewed_key
    if reviewed:
        valid_click = args.execute_reviewed_click and args.action == "click" and args.button == "left"
        valid_key = args.execute_reviewed_key and args.action == "key" and args.key in {"f2", "esc"}
        if args.execute_reviewed_click == args.execute_reviewed_key or not (valid_click or valid_key):
            parser.error("reviewed execution only supports one left click or one f2/esc key")
        if not all(review_args):
            parser.error("reviewed execution requires a reference run, SHA-256 and both regions")
        reference = reviewed_reference(args.reference_run, args.peer_id, args.reference_sha256)
    elif any(review_args):
        parser.error("review arguments require a reviewed execution flag")
    point = (args.x, args.y) if args.action == "click" else None
    regions = [args.target_roi, args.anchor_roi]

    if args.action != "inspect":
        require_no_safety_stop(ROOT)
    directory = (args.run_dir or RUNS / uuid.uuid4().hex).resolve()
    directory.mkdir(parents=True, exist_ok=False)
    stop_file = directory / "STOP"
    adapter = RustDeskMcpAdapter(args.url, read_only=args.action == "inspect")
    control = (
        CombatControl(adapter, size=SIZE)
        if (args.hold_ms is not None or args.desktop_key)
        else RustDeskMcpControl(adapter, size=SIZE)
    )
    guard = RustDeskTargetGuard(control, args.peer_id, stop_file)
    result = {
        "transport": "rustdesk-mcp",
        "peer_id": args.peer_id,
        "target_process_verified": False,
        "target_window_verified": False,
        "game_response_verified": False,
        "run_directory": str(directory),
        "stop_file": str(stop_file),
        "input_attempted": False,
    }
    summary_path = directory / "summary.json"

    def record():
        summary_path.write_text(json.dumps(result, ensure_ascii=False, indent=2), encoding="utf-8")

    def begin_dispatch():
        if reviewed:
            control.wait_for_new_frame(control.frame_generation, timeout=10)
            guard()
            save_frame(control, directory / "dispatch-frame.png")
            image, _ = control.capture_image()
            verify_regions(reference, image, regions, point)
        guard()
        result.update(state="dispatching", input_attempted=True)
        record()
        guard()

    lease = (
        contextlib.nullcontext()
        if args.action == "inspect"
        else WindowLease(window_lock_dir(ROOT), f"rustdesk:{args.peer_id}")
    )
    try:
        with lease:
            state = control.connect(args.peer_id)
            control.wait_for_new_frame(None, timeout=10)
            guard()
            before = directory / "before.png"
            save_frame(control, before)
            result.update({"state": "observation_only", "before": str(before), "display": list(SIZE)})
            if args.action != "inspect":
                if reviewed:
                    image, _ = control.capture_image()
                    verify_regions(reference, image, regions, point)
                    result["review"] = {
                        "sha256": args.reference_sha256,
                        "target": args.target_roi,
                        "anchor": args.anchor_roi,
                        "reference_run": str(args.reference_run.resolve()),
                    }
                elif not sys.stdin.isatty() or input(
                    f"Review {before}. Type RUN to send one reversible remote action: "
                ) != "RUN":
                    raise RuntimeError("remote input was not approved at the local console")
                planned = (
                    {"kind": "mouse_click", "x": args.x, "y": args.y, "button": args.button}
                    if args.action == "click"
                    else {"kind": "key_tap", "key": args.key}
                )
                result.update(state="dispatch_pending", action=planned)
                record()
                guard()
                if args.action == "click" and args.hold_ms is not None:
                    begin_dispatch()
                    started = time.perf_counter()
                    control.send_mouse(PTR_MOVE, args.x, args.y)
                    time.sleep(0.06)
                    control.button_down(args.button)
                    try:
                        time.sleep(args.hold_ms / 1000)
                    finally:
                        control.button_up(args.button)
                    elapsed = (time.perf_counter() - started) * 1000
                elif args.action == "click":
                    elapsed = control.send_click(args.x, args.y, button=args.button, before_dispatch=begin_dispatch)
                elif args.desktop_key:
                    begin_dispatch()
                    started = time.perf_counter()
                    control.send_key_down(args.key)
                    try:
                        time.sleep(0.06)
                    finally:
                        control.send_key_up(args.key)
                    elapsed = (time.perf_counter() - started) * 1000
                else:
                    elapsed = control.send_key_tap(args.key, before_dispatch=begin_dispatch)
                if reviewed:
                    time.sleep(0.8)
                control.wait_for_new_frame(control.frame_generation, timeout=10)
                guard()
                after = directory / "after.png"
                save_frame(control, after)
                result.update(
                    state="requires_visual_review",
                    action=planned,
                    input_submit_ms=elapsed,
                    after=str(after),
                    mcp_state={"session": state.get("session"), "connected": state.get("connected")},
                )
            record()
            print(json.dumps(result, ensure_ascii=False))
    except Exception:
        if result["input_attempted"]:
            result["state"] = "input_attempt_unconfirmed_do_not_retry"
        else:
            result["state"] = "stopped_before_input"
        record()
        raise
    finally:
        control.disconnect()


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8")
    main()
