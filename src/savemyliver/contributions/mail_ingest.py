"""Operator-only ingestion of a contribution email into a separate private queue."""

from __future__ import annotations

import argparse
import binascii
import hashlib
import json
import os
import re
import stat
import sys
import tempfile
import time
import uuid
from email import policy
from email.errors import MessageError
from email.parser import BytesHeaderParser
from pathlib import Path

from savemyliver.catalog.limits import DEFAULT_TRANSFER_BYTES
from savemyliver.contributions.gateway import record_lock
from savemyliver.contributions.mail_format import ATTACHMENT, OFFICIAL_RECIPIENT, SUBJECT
from savemyliver.contributions.quarantine import ArchiveRejected, validate_archive
from savemyliver.knowledge.evidence import atomic_write, json_bytes
from savemyliver.knowledge.storage import safe_path

HEADER_LIMIT = 32 * 1024
TEXT_WIRE_LIMIT = 16 * 1024
DEFAULT_ZIP_LIMIT = DEFAULT_TRANSFER_BYTES
DEFAULT_DISK_LIMIT = 512_000_000
DEFAULT_RECORD_LIMIT = 1000
RECORD_CHARGE = 16 * 1024
MARKER = b"SaveMyLiver mail quarantine v1\n"
ID = re.compile(r"[0-9a-f]{32}")
DIGEST = re.compile(r"[0-9a-f]{64}")
SEPARATOR = re.compile(rb"\r?\n\r?\n")
BOUNDARY = re.compile(r"[a-zA-Z0-9'()+_,./:=? -]{1,70}")
B64_LINE = re.compile(rb"[A-Za-z0-9+/]+={0,2}")


class IntakeRejected(ValueError):
    """An untrusted message did not meet the public input contract."""


def wire_limit(zip_limit: int) -> int:
    # At most four MIME headers/preambles, plus base64 transport and ordinary line wrapping.
    if not 22 <= zip_limit <= DEFAULT_TRANSFER_BYTES:
        raise ValueError("invalid_attachment_limit")
    encoded = 4 * ((zip_limit + 2) // 3)
    return encoded + 2 * ((encoded + 63) // 64) + 4 * HEADER_LIMIT


def effective_wire_limit(zip_limit: int, max_wire: int | None) -> int:
    ceiling = wire_limit(zip_limit)
    if max_wire is None:
        return ceiling
    if type(max_wire) is not int or not HEADER_LIMIT <= max_wire <= ceiling:
        raise ValueError("invalid_wire_limit")
    return max_wire


def _headers(raw: bytes, start: int, end: int):
    separator = SEPARATOR.search(raw, start, min(end, start + HEADER_LIMIT + 1))
    if separator is None:
        raise IntakeRejected("invalid_mime_headers")
    try:
        message = BytesHeaderParser(policy=policy.default).parsebytes(raw[start:separator.end()])
        if message.defects:
            raise ValueError
    except (TypeError, ValueError, UnicodeError):
        raise IntakeRejected("invalid_mime_headers") from None
    return message, separator.end()


def _unique(message, name, *, required=True):
    values = message.get_all(name, [])
    if not values and not required:
        return None
    if len(values) != 1 or getattr(values[0], "defects", ()):
        raise IntakeRejected("invalid_mime_headers")
    return values[0]


def _type(message, expected: str) -> None:
    _unique(message, "Content-Type")
    if message.get_content_type() != expected:
        raise IntakeRejected("unexpected_mime_type")


def _parts(raw: bytes, start: int, boundary: str):
    token = re.escape(boundary.encode("ascii"))
    marker = re.compile(rb"(?m)^--" + token + rb"(--)?[ \t]*(?:\r?\n|\Z)")
    marks = []
    for match in marker.finditer(raw, start):
        marks.append(match)
        if len(marks) > 3:
            raise IntakeRejected("unexpected_mime_parts")
    if (len(marks) != 3 or marks[0][1] or marks[1][1] or not marks[2][1]
            or marks[0].start() - start > TEXT_WIRE_LIMIT
            or len(raw) - marks[2].end() > TEXT_WIRE_LIMIT):
        raise IntakeRejected("unexpected_mime_parts")
    return [(marks[0].end(), marks[1].start()), (marks[1].end(), marks[2].start())]


def _decode_zip(lines, destination, zip_limit: int) -> tuple[int, str]:
    digest = hashlib.sha256()
    size = 0
    carry = b""
    padded = False
    for line in lines:
        if line.endswith(b"\r"):
            line = line[:-1]
        if not line:
            continue
        if padded or len(line) > 998 or not B64_LINE.fullmatch(line):
            raise IntakeRejected("invalid_attachment_encoding")
        carry += line
        if b"=" in carry:
            padded = True
            count = len(carry)
        else:
            count = len(carry) // 4 * 4
        try:
            decoded = binascii.a2b_base64(carry[:count], strict_mode=True)
        except binascii.Error:
            raise IntakeRejected("invalid_attachment_encoding") from None
        carry = carry[count:]
        size += len(decoded)
        if size > zip_limit:
            raise IntakeRejected("attachment_too_large")
        digest.update(decoded)
        destination.write(decoded)
    if carry or size < 22:
        raise IntakeRejected("invalid_attachment_encoding")
    return size, digest.hexdigest()


def _lines(raw: bytes, start: int, end: int):
    while start < end:
        line_end = raw.find(b"\n", start, min(start + 1001, end))
        if line_end == -1:
            if end - start > 999:
                raise IntakeRejected("invalid_attachment_encoding")
            yield raw[start:end]
            break
        yield raw[start:line_end]
        start = line_end + 1


def decode_message(raw: bytes, destination, zip_limit: int = DEFAULT_ZIP_LIMIT) -> tuple[int, str]:
    """Parse bounded MIME without recursive tree loading; never trust sender or custom headers."""
    if not raw or len(raw) > wire_limit(zip_limit):
        raise IntakeRejected("message_size_limit")
    outer, start = _headers(raw, 0, len(raw))
    _type(outer, "multipart/mixed")
    subject = str(_unique(outer, "Subject"))
    recipient = _unique(outer, "To")
    if (subject != SUBJECT
            or tuple(item.addr_spec for item in recipient.addresses) != (OFFICIAL_RECIPIENT,)):
        raise IntakeRejected("not_contribution_mail")
    boundary = outer.get_boundary()
    if not boundary or not BOUNDARY.fullmatch(boundary) or boundary.endswith(" "):
        raise IntakeRejected("invalid_mime_boundary")
    (first, second), (third, fourth) = _parts(raw, start, boundary)
    intro, first_body = _headers(raw, first, second)
    _type(intro, "text/plain")
    if _unique(intro, "Content-Disposition", required=False) is not None:
        raise IntakeRejected("unexpected_mime_parts")
    if second - first_body > TEXT_WIRE_LIMIT:
        raise IntakeRejected("text_part_too_large")
    attachment, body = _headers(raw, third, fourth)
    _type(attachment, "application/zip")
    _unique(attachment, "Content-Disposition")
    transfer = str(_unique(attachment, "Content-Transfer-Encoding")).strip().lower()
    if (attachment.get_content_disposition() != "attachment"
            or attachment.get_filename() != ATTACHMENT or transfer != "base64"):
        raise IntakeRejected("unexpected_attachment")
    return _decode_zip(_lines(raw, body, fourth), destination, zip_limit)


def _require_private(root: Path) -> None:
    current = root.stat()
    if os.name != "nt" and (current.st_uid != os.geteuid() or current.st_mode & 0o077):
        raise ValueError("quarantine_must_be_private")


def init_root(root: Path) -> Path:
    root = safe_path(root)
    root.mkdir(mode=0o700, exist_ok=True)
    _require_private(root)
    marker = safe_path(root, "mail-quarantine")
    if marker.is_file():
        return _root(root)
    if any(entry.name != ".locks" for entry in root.iterdir()):
        raise ValueError("expected_empty_private_quarantine")
    with record_lock(root):
        if marker.is_file():
            return _root(root)
        if any(entry.name != ".locks" for entry in root.iterdir()):
            raise ValueError("expected_empty_private_quarantine")
        atomic_write(marker, MARKER)
    return root


def _root(root: Path) -> Path:
    root = safe_path(root)
    _require_private(root)
    with safe_path(root, "mail-quarantine").open("rb") as stream:
        if stream.read(len(MARKER) + 1) != MARKER:
            raise ValueError("not_a_mail_quarantine")
    return root


def _commit(root: Path, payload: Path, *, size: int, digest: str, metadata: dict,
            disk_limit: int, record_limit: int) -> dict:
    duplicate = None
    count = 0
    occupied = 0
    records = safe_path(root, "records")
    archives = safe_path(root, "archives")
    for directory in (records, archives):
        directory.mkdir(mode=0o700, exist_ok=True)
    # The shared record lock also protects maintainer review on this root.
    for item in records.iterdir():
        if item.suffix != ".json" or not ID.fullmatch(item.stem):
            continue
        count += 1
        with safe_path(records, item.name).open("rb") as stream:
            raw = stream.read(RECORD_CHARGE + 1)
        if len(raw) > RECORD_CHARGE:
            raise ValueError("invalid_mail_queue")
        row = json.loads(raw)
        path = safe_path(archives, f"{item.stem}.zip")
        if (row.get("source") != "email" or row.get("submission_id") != item.stem
                or not DIGEST.fullmatch(str(row.get("digest", "")))
                or type(row.get("size_bytes")) is not int
                or path.stat().st_size != row["size_bytes"]):
            raise ValueError("invalid_mail_queue")
        if row["digest"] == digest:
            # Do not hide queue corruption behind a successful replay.
            with path.open("rb") as stream:
                if hashlib.file_digest(stream, "sha256").hexdigest() != digest:
                    raise ValueError("invalid_mail_queue")
            duplicate = item.stem
        occupied += row["size_bytes"] + RECORD_CHARGE
    if duplicate:
        return {"submission_id": duplicate, "duplicate": True}
    if count >= record_limit or occupied + size + RECORD_CHARGE > disk_limit:
        raise ValueError("mail_quarantine_full")
    submission_id = uuid.uuid4().hex
    row = {
        "schema_version": 1, "submission_id": submission_id, "source": "email",
        "digest": digest, "status": "pending", "created_at_ms": time.time_ns() // 1_000_000,
        "size_bytes": size, "metadata": metadata,
    }
    archive = safe_path(archives, f"{submission_id}.zip")
    os.replace(payload, archive)
    try:
        atomic_write(safe_path(records, f"{submission_id}.json"), json_bytes(row))
    except BaseException:
        archive.unlink(missing_ok=True)
        raise
    return {"submission_id": submission_id, "duplicate": False}


def import_message(root: Path, raw: bytes, *, zip_limit: int = DEFAULT_ZIP_LIMIT,
                   disk_limit: int = DEFAULT_DISK_LIMIT,
                   record_limit: int = DEFAULT_RECORD_LIMIT) -> dict:
    root = _root(root)
    if disk_limit < zip_limit + RECORD_CHARGE or not 1 <= record_limit <= 20_000:
        raise ValueError("invalid_queue_limits")
    with record_lock(root):
        # Reclaim only interrupted staging/orphaned archive writes while holding the record lock.
        incoming = safe_path(root, "incoming")
        incoming.mkdir(mode=0o700, exist_ok=True)
        for path in incoming.iterdir():
            if re.fullmatch(r"upload-[a-z0-9_]+", path.name) and path.is_file():
                safe_path(incoming, path.name).unlink()
        archives = safe_path(root, "archives")
        if archives.is_dir():
            for archive in archives.iterdir():
                if (archive.suffix == ".zip" and ID.fullmatch(archive.stem)
                        and not safe_path(root, "records", f"{archive.stem}.json").exists()):
                    safe_path(archives, archive.name).unlink()
        fd, name = tempfile.mkstemp(dir=incoming, prefix="upload-")
        temporary = Path(name)
        try:
            with os.fdopen(fd, "wb") as destination:
                try:
                    size, digest = decode_message(raw, destination, zip_limit)
                except (MessageError, IndexError, TypeError, UnicodeError, RecursionError):
                    raise IntakeRejected("invalid_mime_headers") from None
                destination.flush()
                os.fsync(destination.fileno())
            metadata = validate_archive(temporary)
            return _commit(root, temporary, size=size, digest=digest, metadata=metadata,
                           disk_limit=disk_limit, record_limit=record_limit)
        finally:
            temporary.unlink(missing_ok=True)


def import_eml(root: Path, source: Path, *, zip_limit: int = DEFAULT_ZIP_LIMIT,
               max_wire: int | None = None, **limits) -> dict:
    max_wire = effective_wire_limit(zip_limit, max_wire)
    path = safe_path(source)
    if not path.is_file():
        raise ValueError("expected_local_eml")
    with path.open("rb") as stream:
        info = os.fstat(stream.fileno())
        if not stat.S_ISREG(info.st_mode) or not 1 <= info.st_size <= max_wire:
            raise IntakeRejected("message_size_limit")
        raw = stream.read(max_wire + 1)
    return import_message(root, raw, zip_limit=zip_limit, **limits)


def main(argv=None) -> int:
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    parser.add_argument("--root", required=True, type=Path)
    sub = parser.add_subparsers(dest="command", required=True)
    sub.add_parser("init", help="Initialize a dedicated, private, empty directory")
    local = sub.add_parser("import-eml", help="Import one local .eml; no network access")
    local.add_argument("path", type=Path)
    poll = sub.add_parser("poll-imap", help="Check one read-only UID window on a private host")
    for command in (local, poll):
        command.add_argument("--max-attachment-bytes", type=int, default=DEFAULT_ZIP_LIMIT)
        command.add_argument("--max-wire-bytes", type=int)
    poll.add_argument("--max-messages", type=int, default=4)
    args = parser.parse_args(argv)
    from savemyliver.contributions import mail_imap

    try:
        if args.command == "init":
            init_root(args.root)
            result = {"initialized": True}
        elif args.command == "import-eml":
            result = import_eml(args.root, args.path, zip_limit=args.max_attachment_bytes,
                                max_wire=args.max_wire_bytes)
        else:
            result = mail_imap.poll(args.root, os.environ, zip_limit=args.max_attachment_bytes,
                                    max_wire=args.max_wire_bytes, max_messages=args.max_messages)
    except mail_imap.PollError as exc:
        print(json.dumps({"error": str(exc)}), file=sys.stderr)
        return 1
    except ArchiveRejected as exc:
        print(json.dumps({"error": "archive_rejected", "code": exc.code}), file=sys.stderr)
        return 1
    except IntakeRejected as exc:
        print(json.dumps({"error": str(exc)}), file=sys.stderr)
        return 1
    except (OSError, TypeError, ValueError, AttributeError, RuntimeError):
        print('{"error":"mail_intake_unavailable"}', file=sys.stderr)
        return 1
    print(json.dumps(result))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
