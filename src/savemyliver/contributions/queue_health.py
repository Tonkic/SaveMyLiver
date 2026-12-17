"""Inspect a stopped or running contribution queue, without opening archives or writing files."""

import argparse
import json
import os
import re
import sys
import time
from pathlib import Path

from savemyliver.catalog.limits import DEFAULT_TRANSFER_BYTES
from savemyliver.contributions.gateway import (
    _LEGACY_ENTRY_LIMIT,
    _MAX_RECORD_BYTES,
    Limits,
    check_http_layout,
)
from savemyliver.contributions.mail_ingest import (
    DEFAULT_DISK_LIMIT,
    DEFAULT_RECORD_LIMIT,
    MARKER,
    RECORD_CHARGE,
)
from savemyliver.contributions.maintainer import _STATES, _read_record
from savemyliver.contributions.review_status import STATUSES
from savemyliver.knowledge.storage import safe_path

# Charges include reserved metadata headroom, not merely the JSON file length.
_RECORD_ID = re.compile(r"[a-f0-9]{32}")
_HASH = re.compile(r"[a-f0-9]{64}")
_SCAN_CAP = 40_000


def _stamp(path: Path):
    if not path.exists():
        return None
    info = path.stat()
    return info.st_mtime_ns, info.st_ctime_ns


def _entries(directory: Path, suffix: str, *, legacy_http: bool):
    if not directory.exists():
        return
    if not directory.is_dir():
        raise ValueError("invalid_queue_layout")
    with os.scandir(directory) as entries:
        for index, item in enumerate(entries, 1):
            if index > (_LEGACY_ENTRY_LIMIT if legacy_http else _SCAN_CAP):
                raise ValueError("scan_limit_reached")
            entry = directory / item.name
            if entry.suffix == suffix and _RECORD_ID.fullmatch(entry.stem):
                yield entry
            elif legacy_http:
                raise ValueError("invalid_queue_layout")


def inspect_queue(root: Path, channel: str, *, quota_bytes: int | None = None,
                  record_limit: int | None = None, now_ms: int | None = None) -> dict:
    if channel not in {"http", "mail"}:
        raise ValueError("invalid_channel")
    limits = Limits()
    mail = channel == "mail"
    quota = quota_bytes if quota_bytes is not None else (DEFAULT_DISK_LIMIT if mail else limits.disk_bytes)
    slots = record_limit if record_limit is not None else (DEFAULT_RECORD_LIMIT if mail else limits.max_records)
    if not 1 <= quota or not 1 <= slots <= 20_000:
        raise ValueError("invalid_limits")
    charge = RECORD_CHARGE if mail else _MAX_RECORD_BYTES
    root = safe_path(root)
    legacy_http = False
    if mail:
        mail_marker = safe_path(root, "mail-quarantine")
        if not mail_marker.is_file() or safe_path(root, "http-quarantine").exists():
            raise ValueError("wrong_queue_channel_or_layout")
        with mail_marker.open("rb") as stream:
            if stream.read(len(MARKER) + 1) != MARKER:
                raise ValueError("wrong_queue_channel_or_layout")
    else:
        try:
            root, legacy_http = check_http_layout(root)
        except ValueError:
            raise ValueError("invalid_queue_layout") from None
    records = safe_path(root, "records")
    archives = safe_path(root, "archives")
    layout_warning = None
    if not mail:
        if not (records.is_dir() and archives.is_dir()):
            raise ValueError("wrong_queue_channel_or_layout")
        # Shared validation already rejects missing directories in a nonempty
        # unmarked root, and rejects links and wrong types in every root.
        if not safe_path(root, "incoming").is_dir():
            layout_warning = "incoming_missing_recreated_on_startup"
    before = (_stamp(records), _stamp(archives))
    counts = dict.fromkeys(sorted(_STATES if mail else STATUSES), 0)
    known = set()
    problems = dict.fromkeys(("invalid_records", "missing_archives", "size_mismatches", "orphan_archives"), 0)
    oldest = None
    observed_bytes = 0
    for entry in _entries(records, ".json", legacy_http=legacy_http):
        known.add(entry.stem)
        try:
            row = _read_record(safe_path(records, entry.name), entry.stem, accept_published=not mail)
            status, size, created = row["status"], row["size_bytes"], row["created_at_ms"]
            if (row.get("source") == "email") != mail:
                raise ValueError("wrong record channel")
            if not mail:
                if not all(isinstance(row.get(key), str) and _HASH.fullmatch(row[key])
                           for key in ("token_hash", "idempotency_hash")):
                    raise ValueError("missing HTTP receipt fields")
                aliases = row.get("retry_aliases", [])
                if (not isinstance(aliases, list) or len(aliases) > 64
                        or any(not isinstance(alias, str) or not _HASH.fullmatch(alias) for alias in aliases)):
                    raise ValueError("invalid HTTP receipt aliases")
        except (OSError, ValueError):
            problems["invalid_records"] += 1
            continue
        counts[status] += 1
        if status == "pending":
            oldest = created if oldest is None else min(oldest, created)
        try:
            archive = safe_path(archives, f"{entry.stem}.zip")
            if not archive.is_file():
                problems["missing_archives"] += 1
                continue
            actual_size = archive.stat().st_size
        except (OSError, ValueError):
            problems["missing_archives"] += 1
            continue
        observed_bytes += actual_size
        if actual_size != size:
            problems["size_mismatches"] += 1
    problems["orphan_archives"] = sum(entry.stem not in known for entry in _entries(archives, ".zip", legacy_http=legacy_http))
    changed = before != (_stamp(records), _stamp(archives))
    clean = not changed and not any(problems.values())
    charged = observed_bytes + len(known) * charge
    free = max(0, quota - charged - charge) if len(known) < slots else 0
    now = time.time_ns() // 1_000_000 if now_ms is None else now_ms
    return {
        "status": "changed_during_scan" if changed else ("ok" if clean else "inconsistent"),
        "channel": channel,
        **({"layout_warning": layout_warning} if layout_warning else {}),
        "counts": counts,
        "oldest_pending_seconds": max(0, (now - oldest) // 1000) if oldest is not None else None,
        "problems": problems,
        "quota_bytes": quota,
        "committed_charge_bytes": charged if clean else None,
        "max_next_upload_bytes_before_reservations": min(free, DEFAULT_TRANSFER_BYTES) if clean else None,
    }


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", required=True, type=Path)
    parser.add_argument("--channel", required=True, choices=("http", "mail"))
    parser.add_argument("--quota-bytes", type=int)
    parser.add_argument("--max-records", type=int)
    args = parser.parse_args(argv)
    try:
        result = inspect_queue(args.root, args.channel, quota_bytes=args.quota_bytes, record_limit=args.max_records)
    except ValueError as exc:
        known = {"wrong_queue_channel_or_layout", "invalid_limits", "scan_limit_reached", "invalid_queue_layout"}
        code = str(exc) if str(exc) in known else "invalid_queue_layout"
        print(json.dumps({"status": "unavailable", "reason": code}), file=sys.stderr)
        return 2
    except OSError:
        print(json.dumps({"status": "unavailable", "reason": "storage_unavailable"}), file=sys.stderr)
        return 2
    print(json.dumps(result, sort_keys=True))
    return 0 if result["status"] == "ok" else 1


if __name__ == "__main__":
    raise SystemExit(main())
