"""Local, redacted task snapshots and cooperative per-run stop requests."""

from __future__ import annotations

import heapq
import json
import math
import os
import re
import time
import unicodedata
import uuid
from pathlib import Path
from typing import Any

from savemyliver.knowledge.evidence import atomic_write, identifier
from savemyliver.knowledge.storage import safe_path

SCHEMA_VERSION = 1
STALE_AFTER_MS = 15_000
ACTIVE = frozenset({"preparing", "running", "stopping"})
TERMINAL = frozenset({"waiting_user", "succeeded", "failed", "cancelled"})
STATES = ACTIVE | TERMINAL
TRANSITIONS = {
    "preparing": (ACTIVE | TERMINAL) - {"preparing"},
    "running": (ACTIVE | TERMINAL) - {"preparing", "running"},
    "stopping": frozenset({"failed", "cancelled"}),
}
_MAX_SNAPSHOT_BYTES = 4096
_ACTIVE_SCAN_LIMIT = 1024
_HEARTBEAT_SECONDS = 1
_MIN_STEP_SECONDS = 0.2
_RUN_ID = re.compile(r"[0-9a-f]{32}")
_UNSET = object()


def now_ms() -> int:
    return time.time_ns() // 1_000_000


def _check_run_id(run_id: str) -> str:
    if not isinstance(run_id, str) or not _RUN_ID.fullmatch(run_id):
        raise ValueError("run_id must have exactly 32 lowercase hexadecimal characters")
    return run_id


def _clean_display(value: str, *, limit: int) -> str:
    if not isinstance(value, str):
        raise ValueError("display fields must be strings")
    text = "".join(c for c in value[: limit * 4] if not unicodedata.category(c).startswith("C"))
    return " ".join(text.split())[:limit]


def _clean_event_id(event_id: str) -> str:
    if not isinstance(event_id, str):
        raise ValueError("invalid event_id")
    game, sep, slug = event_id.partition(".")
    if not sep:
        raise ValueError("event_id must look like '<game>.<slug>'")
    return f"{identifier(game)}.{identifier(slug)}"


def _measure(progress: object) -> float | int | None:
    if progress is None:
        return None
    if type(progress) not in (int, float) or not 0 <= progress <= 100 or not math.isfinite(progress):
        raise ValueError("progress must be null or a number in [0, 100]")
    return progress


def _status_dir(root: Path) -> Path:
    return safe_path(Path(root), "runs", "status")


def _status_path(root: Path, run_id: str, suffix: str = ".json") -> Path:
    return safe_path(root, "runs", "status", f"{_check_run_id(run_id)}{suffix}")


def _read_snapshot(root: Path, run_id: str, current: int) -> dict[str, Any] | None:
    try:
        path = _status_path(root, run_id)
        if not path.is_file():
            return None
        with path.open("rb") as stream:
            raw = stream.read(_MAX_SNAPSHOT_BYTES + 1)
        if len(raw) > _MAX_SNAPSHOT_BYTES:
            return None
        val = json.loads(raw)
        if not isinstance(val, dict) or val.get("schema_version") != SCHEMA_VERSION or val.get("run_id") != run_id:
            return None
        status = val.get("status")
        started, updated = val.get("started_at_ms"), val.get("updated_at_ms")
        if status not in STATES or type(started) is not int or type(updated) is not int or not 0 <= started <= updated:
            return None
        # Reproject known fields only. Never emit paths or extra metadata from a user-controlled file.
        finished = val.get("finished_at_ms")
        stale = status in ACTIVE and (current - updated > STALE_AFTER_MS or updated > current + STALE_AFTER_MS)
        return {
            "schema_version": SCHEMA_VERSION,
            "run_id": run_id,
            "event_id": _clean_event_id(val.get("event_id")),
            "game": identifier(val.get("game")),
            "status": "interrupted" if stale else status,
            "step": _clean_display(val.get("step", ""), limit=160),
            "progress": _measure(val.get("progress")),
            "started_at_ms": started,
            "updated_at_ms": updated,
            "finished_at_ms": finished if type(finished) is int and finished >= started else None,
            "reason": "Runner heartbeat expired; verify game state before a new run." if stale else
                _clean_display(val.get("reason", ""), limit=220),
            "needs_user": stale or status == "waiting_user",
        }
    except (OSError, ValueError, TypeError, UnicodeError):
        return None


def get_task(root: Path, run_id: str) -> dict[str, Any] | None:
    """Read one snapshot; a stale running heartbeat is reported as interrupted, never active."""
    return _read_snapshot(root, _check_run_id(run_id), now_ms())


def list_tasks(root: Path, *, limit: int = 20, active_only: bool = False) -> list[dict[str, Any]]:
    """Return bounded recent snapshots or a filtered list of active runs."""
    return scan_tasks(root, limit=limit, active_only=active_only)["tasks"]


def scan_tasks(root: Path, *, limit: int = 20, active_only: bool = False) -> dict[str, Any]:
    """Return snapshots, scan completeness, and any redacted directory-level error."""
    if type(limit) is not int or not 1 <= limit <= 50:
        raise ValueError("limit must be an integer in [1, 50]")
    incomplete = False

    def records(iterator):
        nonlocal incomplete
        for entry in iterator:
            if not entry.name.endswith(".json") or not _RUN_ID.fullmatch(entry.name[:-5]):
                continue
            try:
                if entry.is_file(follow_symlinks=False):
                    yield entry.stat(follow_symlinks=False).st_mtime_ns, entry.name[:-5]
            except OSError:
                incomplete = True

    # Terminal records can temporarily outnumber active heartbeats by far.
    budget = _ACTIVE_SCAN_LIMIT if active_only else limit * 4
    try:
        directory = _status_dir(root)
        try:
            iterator = os.scandir(directory)
        except FileNotFoundError:
            return {"tasks": [], "scan_truncated": False}
        with iterator as entries:
            ids = heapq.nlargest(budget + int(active_only), records(entries))
    except (OSError, ValueError):
        return {"tasks": [], "scan_truncated": True, "scan_error": "status_directory_unreadable"}

    current = now_ms()
    result = []
    for _, run_id in ids[:budget]:
        val = _read_snapshot(root, run_id, current)
        if val is None:
            incomplete = True
        elif not active_only or val["status"] in ACTIVE:
            result.append(val)
            if len(result) >= limit:
                break
    return {"tasks": result, "scan_truncated": incomplete or (active_only and len(ids) > budget)}


def request_stop(root: Path, run_id: str) -> dict[str, Any]:
    """Place an idempotent request for an exact active run; only its executor can acknowledge."""
    run_id = _check_run_id(run_id)
    snapshot = get_task(root, run_id)
    if not snapshot or snapshot["status"] not in ACTIVE:
        return {"status": "not_active", "run_id": run_id}
    path = _status_path(root, run_id, ".stop")
    try:
        with path.open("xb"):
            pass
    except FileExistsError:
        if not path.is_file():
            raise ValueError("invalid stop request path") from None
    return {"status": "stop_requested", "run_id": run_id}


class TaskRun:
    """Single-writer snapshot for a live run or a no-input demonstration."""

    def __init__(self, root: Path, event_id: str, *, game: str = "") -> None:
        self.root = Path(root).absolute()
        ident = _clean_event_id(event_id)
        self.run_id = uuid.uuid4().hex
        self.path = _status_path(self.root, self.run_id)
        self._last_publish = -float("inf")
        self._started_tick = time.monotonic()
        stamp = now_ms()
        self._snapshot: dict[str, Any] = {
            "schema_version": SCHEMA_VERSION,
            "run_id": self.run_id,
            "event_id": ident,
            "game": identifier(game or ident.partition(".")[0]),
            "status": "preparing",
            "step": "",
            "progress": None,
            "reason": "",
            "started_at_ms": stamp,
            "updated_at_ms": stamp,
            "finished_at_ms": None,
            "needs_user": False,
            "pid": os.getpid(),
        }
        self._publish()

    @property
    def snapshot(self) -> dict[str, Any]:
        return self._snapshot.copy()

    def _publish(self) -> None:
        tick = time.monotonic()
        stamp = max(0, now_ms())
        # Wall time can jump backwards or forwards. Keep the duration accurate
        # using monotonic time, without pinning an active heartbeat in the future.
        elapsed = max(0, round((tick - self._started_tick) * 1_000))
        self._snapshot["started_at_ms"] = max(0, stamp - elapsed)
        self._snapshot["updated_at_ms"] = stamp
        if self._snapshot["status"] in TERMINAL:
            self._snapshot["finished_at_ms"] = stamp
        data = json.dumps(self._snapshot, ensure_ascii=False, allow_nan=False, separators=(",", ":"))
        atomic_write(_status_path(self.root, self.run_id), (data + "\n").encode("utf-8"))
        self._last_publish = tick

    def update(self, status: str, *, step: str | None = None, progress: object = _UNSET, reason: str | None = None) -> None:
        current = self._snapshot["status"]
        if status not in STATES:
            raise ValueError("unknown task status")
        if status != current and status not in TRANSITIONS.get(current, ()):
            raise ValueError(f"invalid task transition: {current} → {status}")
        if current in TERMINAL:
            return
        updates = {"status": status}
        if step is not None:
            updates["step"] = _clean_display(step, limit=160)
        if progress is not _UNSET:
            updates["progress"] = _measure(progress)
        if reason is not None:
            updates["reason"] = _clean_display(reason, limit=220)
        if not any(self._snapshot[key] != value for key, value in updates.items()):
            return
        self._snapshot.update(updates)
        if status in TERMINAL:
            self._snapshot["needs_user"] = status == "waiting_user"
        if status != current or time.monotonic() - self._last_publish >= _MIN_STEP_SECONDS:
            self._publish()
        if status in TERMINAL:
            # A late request is harmless: this run is terminal and never restarted.
            try:
                _status_path(self.root, self.run_id, ".stop").unlink(missing_ok=True)
            except (OSError, ValueError):
                pass

    def heartbeat(self) -> None:
        if self._snapshot["status"] in ACTIVE and time.monotonic() - self._last_publish >= _HEARTBEAT_SECONDS:
            self._publish()

    def stop_requested(self) -> bool:
        if self._snapshot["status"] not in ACTIVE:
            return False
        try:
            return _status_path(self.root, self.run_id, ".stop").is_file()
        except (OSError, ValueError):
            return False
