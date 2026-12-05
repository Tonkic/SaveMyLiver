"""Run an offline button workflow or scan archived frames with one pinned template."""

import argparse
import asyncio
import json
import random
from pathlib import Path
from statistics import median
from tempfile import TemporaryDirectory
from time import perf_counter_ns

from PIL import Image

from savemyliver.execution.mock_adapter import MockAdapter
from savemyliver.knowledge.evidence import EvidenceStore
from savemyliver.knowledge.ui_templates import find_template, load_matcher, save_candidate

EVENT = "hsr.example-event"
SIZE = (320, 180)
ROI = [64, 44, 168, 92]
PATCH = (24, 16)
BUTTON = (128, 70)


def icon(seed):
    return Image.frombytes("RGB", PATCH, random.Random(seed).randbytes(3 * PATCH[0] * PATCH[1]))


def render(items):
    frame = Image.new("RGB", SIZE, "#202830")
    for patch, position in items:
        frame.paste(patch, position)
    return frame


async def demo(root, case, samples):
    start, done = icon(17), icon(53)
    for name, patch in [("start", start), ("done", done)]:
        save_candidate(root, EVENT, name, render([(patch, (10, 10))]), [10, 10, *PATCH],
                       {"simulation": True})
    start_match = load_matcher(root, EVENT, "start")
    done_match = load_matcher(root, EVENT, "done")
    mock = MockAdapter(size=SIZE)

    async def observe():
        state = await mock.observe()
        if state.scene == "event_menu":
            items = [] if case == "missing" else [(start, BUTTON)]
            if case == "duplicate":
                items.append((start, (80, 55)))
        else:
            items = [] if case == "no-confirmation" else [(done, (152, 82))]
        return state.id, render(items)

    report = {"mode": "simulation", "simulated_clicks": 0}
    try:
        first_id, before = await observe()
        hit = start_match(before, ROI)
        if hit["status"] != "unique":
            return {**report, "status": hit["status"]}
        x, y, w, h = hit["xywh"]
        cx, cy = x + w // 2, y + h // 2
        # The mock accepts named actions; only map a point inside its actual button.
        if not (BUTTON[0] <= cx < BUTTON[0]+PATCH[0] and BUTTON[1] <= cy < BUTTON[1]+PATCH[1]):
            return {**report, "status": "wrong_target"}
        await mock.act({"type": "click_target", "target": "start"})
        report.update(simulated_clicks=1, center=[cx, cy])
        next_id, after = await observe()
        confirmed = next_id != first_id and done_match(after, ROI)["status"] == "unique"
        report["status"] = "confirmed" if confirmed else "unconfirmed"
        if samples and confirmed:
            report["benchmark"] = benchmark(root, before, start_match, samples)
        return report
    finally:
        await mock.stop()


def benchmark(root, frame, matcher, count):
    # Warm both paths, alternate their order, compare the exact same frame/ROI.
    methods = {"one_shot": lambda: find_template(root, EVENT, "start", frame, ROI),
               "preloaded": lambda: matcher(frame, ROI)}
    expected = methods["one_shot"]()
    if expected != methods["preloaded"]():
        raise RuntimeError("lookup disagreement")
    times = {name: [] for name in methods}
    for i in range(count):
        for name in (reversed(methods) if i % 2 else methods):
            t = perf_counter_ns()
            result = methods[name]()
            times[name].append((perf_counter_ns() - t) / 1_000_000)
            if result != expected:
                raise RuntimeError("lookup disagreement")
    return {"samples_per_method": count, "median_ms": {k: round(median(v), 3) for k, v in times.items()}}


def scan(root, event, template, roi, refs):
    store = EvidenceStore(root)
    match = load_matcher(root, event, template)
    hits = []
    for ref in refs:
        record, frame, _ = store.frame(ref)
        if record["context"].get("event_id") != event:
            raise ValueError("archived frame must be labeled with the requested event")
        hit = match(frame, roi)
        hits.append({"ref": ref, **hit})
        if hit["status"] != "unique":
            break
    return {"mode": "archive_read_only", "status": hits[-1]["status"], "frames": hits}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="mode", required=True)
    demo_cmd = sub.add_parser("demo")
    demo_cmd.add_argument("--case", choices=["success", "missing", "duplicate", "no-confirmation"],
                          default="success")
    demo_cmd.add_argument("--samples", type=int, default=0, help="paired benchmark rounds (0..1000)")
    read = sub.add_parser("scan", help="locate a saved candidate in labeled archive frames; no input")
    read.add_argument("--root", type=Path, default=Path.cwd())
    for key in ("event", "template"):
        read.add_argument(f"--{key}", required=True)
    read.add_argument("--roi", nargs=4, type=int, required=True, metavar=("X", "Y", "W", "H"))
    read.add_argument("refs", nargs="+", metavar="RUN/FRAME")
    args = parser.parse_args()
    if args.mode == "demo":
        if not 0 <= args.samples <= 1000:
            parser.error("--samples must be between 0 and 1000")
        with TemporaryDirectory(prefix="savemyliver-template-") as root:
            result = asyncio.run(demo(Path(root), args.case, args.samples))
    else:
        result = scan(args.root, args.event, args.template, args.roi, args.refs)
    print(json.dumps(result))
    return 0 if result["status"] in ("confirmed", "unique") else 1


if __name__ == "__main__":
    raise SystemExit(main())
