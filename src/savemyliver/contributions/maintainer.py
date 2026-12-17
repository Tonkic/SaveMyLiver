"""Local, operator-only review and draft handoff. This module makes no network requests."""

from __future__ import annotations

import argparse
import hashlib
import heapq
import io
import json
import os
import re
import shutil
import sys
import tempfile
import time
from pathlib import Path
from zipfile import BadZipFile, ZipFile

from savemyliver.catalog.limits import DEFAULT_TRANSFER_BYTES
from savemyliver.contributions.review_status import REASONS as _REASONS
from savemyliver.knowledge.evidence import atomic_write, json_bytes
from savemyliver.knowledge.storage import safe_path

_SUBMISSION_ID = re.compile(r"[0-9a-f]{32}\Z")
_DIGEST = re.compile(r"[0-9a-f]{64}\Z")
_EVENT_ID = re.compile(r"(?:zzz|ww|ef|hsr)\.[a-z0-9][a-z0-9-]{0,79}\Z")
_MAX_RECORD = 16 * 1024
_MAX_ARCHIVE = DEFAULT_TRANSFER_BYTES
_PAGE_RECORD_LIMIT = 20_000
_PAGE_SCAN_LIMIT = 40_000
_PAGE_CURSOR = re.compile(r"v1\.(newest|oldest)\.([a-z_]{1,20}|-)\.([0-9]{1,20})\.([a-f0-9]{32})")
_STATES = frozenset({"pending", *_REASONS})
_META_KEYS = ("schema_version", "kind", "activity_id", "file_count", "evidence_count", "has_code")
_KINDS = frozenset({"new_activity", "activity_fix", "blocker_feedback"})


def _id(value: str) -> str:
    if not isinstance(value, str) or not _SUBMISSION_ID.fullmatch(value):
        raise ValueError("Invalid submission ID.")
    return value


def _record_lock(root: Path):
    # The gateway and every maintainer writer serialize reads/updates with one OS lock.
    from savemyliver.contributions.gateway import record_lock

    return record_lock(root)


def _validate_archive(raw: bytes) -> dict:
    from savemyliver.contributions.quarantine import validate_archive

    with tempfile.TemporaryDirectory(prefix="sml-maintainer-validation-") as tmp:
        private_copy = Path(tmp) / "archive.zip"
        private_copy.write_bytes(raw)
        return validate_archive(private_copy)


def _metadata(raw: object) -> dict:
    if not isinstance(raw, dict):
        raise ValueError("Invalid stored submission metadata.")
    result = {key: raw.get(key) for key in _META_KEYS}
    if (
        type(result["schema_version"]) is not int or result["schema_version"] != 1
        or not isinstance(result["kind"], str)
        or result["kind"] not in _KINDS
        or (result["activity_id"] is None and result["kind"] != "blocker_feedback")
        or (result["activity_id"] is not None
            and (not isinstance(result["activity_id"], str)
                 or not _EVENT_ID.fullmatch(result["activity_id"])))
        or type(result["file_count"]) is not int or not 1 <= result["file_count"] <= 256
        or type(result["evidence_count"]) is not int
        or not 0 <= result["evidence_count"] <= result["file_count"]
        or type(result["has_code"]) is not bool
    ):
        raise ValueError("Invalid stored submission metadata.")
    return result


def _read_record(path: Path, submission_id: str, *, accept_published: bool = False) -> dict:
    try:
        if not path.is_file():
            raise ValueError("Submission record not found.")
        with path.open("rb") as stream:
            raw = stream.read(_MAX_RECORD + 1)
        if len(raw) > _MAX_RECORD:
            raise ValueError("Invalid stored submission record.")
        row = json.loads(raw)
    except (UnicodeError, json.JSONDecodeError):
        raise ValueError("Invalid stored submission record.") from None
    if (
        not isinstance(row, dict) or type(row.get("schema_version")) is not int
        or row["schema_version"] != 1 or row.get("submission_id") != submission_id
        or not isinstance(row.get("digest"), str) or not _DIGEST.fullmatch(row["digest"])
        or not isinstance(row.get("status"), str)
        or (row["status"] not in _STATES and not (accept_published and row["status"] == "published"))
        or type(row.get("size_bytes")) is not int or not 1 <= row["size_bytes"] <= _MAX_ARCHIVE
        or type(row.get("created_at_ms")) is not int or row["created_at_ms"] < 0
    ):
        raise ValueError("Invalid stored submission record.")
    # The HTTP gateway accepted historical published receipts before requiring
    # contribution metadata. Only opt-in read-only diagnostics accept its absence.
    if not (accept_published and row["status"] == "published" and "metadata" not in row):
        _metadata(row.get("metadata"))
    if row["status"] in _REASONS:
        stamp = row.get("reviewed_at_ms")
        if type(stamp) is not int or stamp < row["created_at_ms"]:
            raise ValueError("Invalid stored review.")
    return row


def _public(row: dict) -> dict:
    result = {
        key: row[key] for key in (
            "schema_version", "submission_id", "digest", "status", "created_at_ms", "size_bytes"
        )
    }
    result["metadata"] = _metadata(row["metadata"])
    if row["status"] != "pending":
        result["reviewed_at_ms"] = row["reviewed_at_ms"]
        code = row.get("review_reason_code")
        reason = _REASONS[row["status"]].get(code) if isinstance(code, str) else None
        if reason is not None:
            result["review_reason_code"] = code
            result["review_reason"] = reason
    return result


class ReviewStore:
    """Inspect redacted queue records and authorize an exact contribution digest."""

    def __init__(self, root: Path):
        self.root = safe_path(Path(root))
        if not self.root.is_dir():
            raise ValueError("The private gateway data root must already exist.")

    def _path(self, submission_id: str) -> Path:
        return safe_path(self.root, "records", f"{_id(submission_id)}.json")

    def get(self, submission_id: str) -> dict:
        with _record_lock(self.root):
            return _public(_read_record(self._path(submission_id), submission_id))

    def list(self, status: str | None = None, limit: int = 20) -> list[dict]:
        """Keep the original array response and select from the whole queue."""
        return self._select(status, limit, order="newest", boundary=None, paged=False)

    def page(self, status: str | None = None, limit: int = 20, *,
             order: str = "newest", after: str | None = None) -> dict:
        """Page by immutable insertion timestamp and exact ID, not by mutable review state."""
        if order not in {"newest", "oldest"}:
            raise ValueError("Invalid queue order.")
        boundary = None
        if after is not None:
            match = _PAGE_CURSOR.fullmatch(after)
            if match is None or match.group(1, 2) != (order, status or "-"):
                raise ValueError("Invalid cursor or queue filter changed.")
            boundary = (int(match[3]), match[4])
        rows = self._select(status, limit, order=order, boundary=boundary, paged=True)
        next_cursor = None
        if len(rows) > limit:
            last = rows[limit - 1]
            next_cursor = f"v1.{order}.{status or '-'}.{last['created_at_ms']}.{last['submission_id']}"
        return {"entries": rows[:limit], "next_cursor": next_cursor}

    def _select(self, status, limit, *, order, boundary, paged) -> list[dict]:
        if status is not None and status not in _STATES:
            raise ValueError("Invalid status filter.")
        if type(limit) is not int or not 1 <= limit <= 100:
            raise ValueError("Limit must be an integer in [1, 100].")

        def key(row):
            return row["created_at_ms"], row["submission_id"]

        with _record_lock(self.root):
            records = safe_path(self.root, "records")
            if not records.is_dir():
                return []

            def selected(entries):
                candidates = 0
                for index, entry in enumerate(entries, 1):
                    if paged and index > _PAGE_SCAN_LIMIT:
                        raise ValueError("Review queue exceeds the page directory scan limit.")
                    ident, _, suffix = entry.name.rpartition(".")
                    if suffix != "json" or not _SUBMISSION_ID.fullmatch(ident):
                        continue
                    candidates += 1
                    if paged and candidates > _PAGE_RECORD_LIMIT:
                        raise ValueError("Review queue exceeds the page record limit.")
                    row = _read_record(self._path(ident), ident)
                    if status is not None and row["status"] != status:
                        continue
                    if boundary is not None:
                        ahead = key(row) < boundary if order == "newest" else key(row) > boundary
                        if not ahead:
                            continue
                    yield row

            choose = heapq.nlargest if order == "newest" else heapq.nsmallest
            with os.scandir(records) as entries:
                rows = choose(limit + int(paged), selected(entries), key=key)
            return [_public(row) for row in rows]

    def find_digest(self, digest: str) -> dict:
        """Find the review state in a private queue, without publishing a lookup API."""
        if not isinstance(digest, str) or not _DIGEST.fullmatch(digest):
            raise ValueError("The full submission SHA-256 is required.")
        match = None
        with _record_lock(self.root):
            records = safe_path(self.root, "records")
            if records.is_dir():
                for index, entry in enumerate(records.iterdir(), 1):
                    if index > 20_000:
                        raise ValueError("Review queue exceeds the lookup limit.")
                    if entry.suffix != ".json" or not _SUBMISSION_ID.fullmatch(entry.stem):
                        continue
                    row = _read_record(self._path(entry.stem), entry.stem)
                    if row["digest"] != digest:
                        continue
                    if match is not None:
                        raise ValueError("Multiple records match the same submission digest.")
                    match = _public(row)
        if match is None:
            raise ValueError("Submission record not found.")
        return match

    def _verified_archive(self, row: dict) -> tuple[bytes, dict]:
        archive = safe_path(self.root, "archives", f"{row['submission_id']}.zip")
        if not archive.is_file():
            raise ValueError("Submission archive is missing.")
        with archive.open("rb") as stream:
            raw = stream.read(row["size_bytes"] + 1)
        if len(raw) != row["size_bytes"] or hashlib.sha256(raw).hexdigest() != row["digest"]:
            raise ValueError("Submission archive integrity check failed.")
        checked = _metadata(_validate_archive(raw))
        if checked != _metadata(row["metadata"]):
            raise ValueError("Submission archive no longer matches its stored metadata.")
        return raw, checked

    def inspect(self, submission_id: str) -> dict:
        """Open bounded private reviewer context after integrity and admission checks."""
        with _record_lock(self.root):
            row = _read_record(self._path(submission_id), submission_id)
        raw, _ = self._verified_archive(row)
        with ZipFile(io.BytesIO(raw)) as archive, archive.open("submission.json") as source:
            body = source.read(32 * 1024 + 1)
        if len(body) > 32 * 1024:
            raise ValueError("Private review context exceeds the read limit.")
        details = json.loads(body)
        result = {"submission_id": submission_id, "digest": row["digest"], "private": True,
                  "summary": details["summary"]}
        if "compatibility" in details:
            result["compatibility"] = {
                key: details["compatibility"][key]
                for key in ("game_version", "resolution", "notes")
                if key in details["compatibility"]
            }
        return result

    def review(self, submission_id: str, digest: str, decision: str, reason_code: str) -> dict:
        if not isinstance(digest, str) or not _DIGEST.fullmatch(digest):
            raise ValueError("The exact reviewed SHA-256 is required.")
        if decision not in _REASONS or reason_code not in _REASONS[decision]:
            raise ValueError("Select a public reason code for this decision.")
        path = self._path(submission_id)

        def pending() -> dict:
            row = _read_record(path, submission_id)
            if row["digest"] != digest:
                raise ValueError("The submission digest differs from the reviewed value.")
            if row["status"] != "pending":
                raise ValueError("This submission already has a review decision.")
            return row

        with _record_lock(self.root):
            before = pending()
        if decision == "approved":
            self._verified_archive(before)
        with _record_lock(self.root):
            row = pending()
            if _public(row) != _public(before):
                raise ValueError("The submission changed during review; recheck it.")
            row.update(
                status=decision,
                reviewed_at_ms=max(time.time_ns() // 1_000_000, row["created_at_ms"]),
                review_reason_code=reason_code,
                review_reason=_REASONS[decision][reason_code],
            )
            atomic_write(path, json_bytes(row))
            return _public(row)

    def export_draft(
        self, submission_id: str, destination: Path, *, include_fixtures: bool = False
    ) -> dict:
        path = self._path(submission_id)
        with _record_lock(self.root):
            row = _read_record(path, submission_id)
            if row["status"] != "approved":
                raise ValueError("Only an approved submission can be exported for a draft PR.")
            if _metadata(row["metadata"])["kind"] == "blocker_feedback":
                raise ValueError("A feedback-only submission has no publishable activity pack.")
            snapshot = _public(row)

        raw, checked = self._verified_archive(row)
        activity = checked["activity_id"]
        if not isinstance(activity, str) or not _EVENT_ID.fullmatch(activity):
            raise ValueError("Approved submission has no valid activity ID.")
        game, slug = activity.split(".")
        destination = Path(destination).absolute()
        out = safe_path(destination.parent, destination.name)
        quarantine = self.root.resolve()
        if out.resolve().is_relative_to(quarantine):
            raise ValueError("Draft output must be outside the quarantine directory.")

        # Exclusive creation guarantees we never replace existing files or a previous export.
        with _record_lock(self.root):
            if _public(_read_record(path, submission_id)) != snapshot:
                raise ValueError("Review changed during export; recheck it.")
            out.mkdir(mode=0o700, parents=False, exist_ok=False)
        try:
            relative = Path("event_packs", game, slug)
            omitted_fixtures = 0
            staged_files: dict[str, dict[str, str | int]] = {}
            with ZipFile(io.BytesIO(raw)) as archive:
                for info in sorted(archive.infolist(), key=lambda item: item.filename):
                    if info.is_dir() or not info.filename.startswith("pack/"):
                        # Do not copy the private submission envelope or standalone evidence.
                        continue
                    parts = info.filename.split("/")[1:]
                    if parts[0] == "fixtures" and not include_fixtures:
                        omitted_fixtures += 1
                        continue
                    target = safe_path(out, *relative.parts, *parts)
                    target.parent.mkdir(parents=True, exist_ok=True)
                    digest = hashlib.sha256()
                    amount = 0
                    with archive.open(info) as source, target.open("xb") as handle:
                        while chunk := source.read(128 * 1024):
                            amount += len(chunk)
                            if amount > info.file_size:
                                raise ValueError("Unexpected draft export member size.")
                            digest.update(chunk)
                            handle.write(chunk)
                    if amount != info.file_size:
                        raise ValueError("Unexpected draft export member size.")
                    staged_files[target.relative_to(out).as_posix()] = {
                        "sha256": digest.hexdigest(), "size_bytes": amount
                    }
            for required in ("event.yaml", "SKILL.md"):
                if (relative / required).as_posix() not in staged_files:
                    raise ValueError("The approved pack is missing required draft files.")

            draft = (
                f"# Review activity pack: {activity}\n\n"
                "This is a maintainer-reviewed contribution prepared as a draft. "
                "Uploaded code was not executed. An offline review is not evidence of a live run.\n"
            )
            (out / "DRAFT-PR.md").write_text(draft, encoding="utf-8")
            # Atomic receipt written last. A killed process leaves no valid export marker.
            result = {
                "schema_version": 1, "activity_id": activity, "submission_id": submission_id,
                "archive_sha256": row["digest"], "pack_path": relative.as_posix(),
                "has_code": checked["has_code"], "omitted_fixtures": omitted_fixtures,
                "files": staged_files, "ready": True,
            }
            atomic_write(out / "EXPORT.json", json_bytes(result))
        except BaseException:
            shutil.rmtree(out)
            raise
        return result


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path, required=True, help="private gateway data root")
    commands = parser.add_subparsers(dest="command", required=True)
    listing = commands.add_parser("list", help="show redacted submission records")
    listing.add_argument("--status", choices=sorted(_STATES))
    listing.add_argument("--limit", type=int, default=20)
    listing.add_argument("--page", action="store_true", help="return entries and next_cursor")
    listing.add_argument("--order", choices=("newest", "oldest"), default="newest")
    listing.add_argument("--after", help="resume using next_cursor with the same order and filter")
    get = commands.add_parser("get", help="show one redacted submission record")
    get.add_argument("submission_id")
    lookup = commands.add_parser("lookup", help="find a review record by exact ZIP SHA-256 in this private queue")
    lookup.add_argument("--digest", required=True)
    inspect = commands.add_parser("inspect", help="show verified private submission context; do not share")
    inspect.add_argument("submission_id")
    review = commands.add_parser("review", help="record a human decision for an exact digest")
    review.add_argument("submission_id")
    review.add_argument("--digest", required=True)
    review.add_argument("--decision", choices=sorted(_REASONS), required=True)
    review.add_argument("--reason", choices=sorted({code for group in _REASONS.values() for code in group}),
                        required=True, help="fixed public reason code; no private notes")
    export = commands.add_parser("export-draft", help="prepare an approved bundle in a new directory")
    export.add_argument("submission_id")
    export.add_argument("--output", type=Path, required=True)
    export.add_argument("--include-fixtures", action="store_true",
                        help="include only after independently reviewing the redacted pack fixtures")
    args = parser.parse_args(argv)
    try:
        store = ReviewStore(args.root)
        if args.command == "list":
            if args.page or args.after is not None or args.order != "newest":
                result = store.page(args.status, args.limit, order=args.order, after=args.after)
            else:
                result = store.list(args.status, args.limit)
        elif args.command == "get":
            result = store.get(args.submission_id)
        elif args.command == "lookup":
            result = store.find_digest(args.digest)
        elif args.command == "inspect":
            result = store.inspect(args.submission_id)
        elif args.command == "review":
            result = store.review(args.submission_id, args.digest, args.decision, args.reason)
        else:
            result = store.export_draft(args.submission_id, args.output, include_fixtures=args.include_fixtures)
    except (BadZipFile, OSError, RuntimeError, ValueError) as exc:
        # Never emit the untrusted archive, a record body, or unreviewed annotations.
        message = str(exc) if isinstance(exc, ValueError) else "Local review storage is unavailable."
        print(json.dumps({"status": "error", "message": message}, ensure_ascii=True), file=sys.stderr)
        return 1
    print(json.dumps(result, ensure_ascii=True))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
