"""Read local runner snapshots from a terminal, without opening games or MCP."""

import math
import time
from pathlib import Path


def add_commands(subparsers) -> None:
    runs = subparsers.add_parser("runs", help="查询本机活动状态，不连接游戏或发送输入")
    actions = runs.add_subparsers(dest="runs_action", required=True)
    listing = actions.add_parser("list", help="列出最近的活动状态")
    listing.add_argument("--limit", type=int, default=10)
    show = actions.add_parser("show", help="读取指定 run_id")
    show.add_argument("run_id")
    wait = actions.add_parser("wait", help="等指定运行进入终态，不发出停止请求")
    wait.add_argument("run_id")
    wait.add_argument("--timeout", type=float, default=30, help="本机等待的最长秒数 (0, 3600]")


def dispatch_runs(args, root: Path) -> dict:
    from savemyliver.orchestration.task_status import ACTIVE, get_task, scan_tasks

    if args.runs_action == "list":
        result = scan_tasks(root, limit=args.limit)
        if "scan_error" in result:
            result["success"] = False
        return result
    waiting = args.runs_action == "wait"
    if waiting:
        if not math.isfinite(args.timeout) or not 0 < args.timeout <= 3600:
            raise ValueError("timeout must be in (0, 3600]")
        deadline = time.monotonic() + args.timeout
    last_snapshot = None
    while True:
        if waiting and time.monotonic() >= deadline:
            break
        snapshot = get_task(root, args.run_id)
        if waiting and time.monotonic() >= deadline:
            break
        if snapshot is None:
            return {"status": "not_found", "run_id": args.run_id, "success": False}
        if not waiting:
            return {"status": "found", "task": snapshot}
        if snapshot["status"] not in ACTIVE:
            return {"status": snapshot["status"], "task": snapshot, "success": snapshot["status"] == "succeeded"}
        last_snapshot = snapshot
        remaining = deadline - time.monotonic()
        if remaining <= 0:
            break
        time.sleep(min(remaining, 0.25))
    return {"status": "wait_timed_out", "run_id": args.run_id, "task": last_snapshot, "success": False}
