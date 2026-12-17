"""Bounded HTTP quarantine for activity submissions. Nothing here executes ZIP content."""

from __future__ import annotations

import argparse
import hashlib
import hmac
import json
import os
import re
import socket
import threading
import time
import uuid
import zipfile
from collections import deque
from collections.abc import Callable, Iterator
from contextlib import contextmanager, suppress
from dataclasses import dataclass
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from typing import Any

from savemyliver.catalog.limits import DEFAULT_TRANSFER_BYTES
from savemyliver.contributions.review_status import STATUSES, review_details
from savemyliver.knowledge.evidence import atomic_write
from savemyliver.knowledge.storage import FileLock, safe_path

MAX_UPLOAD_BYTES = DEFAULT_TRANSFER_BYTES
_ID = re.compile(r"[a-f0-9]{32}")
_HASH = re.compile(r"[a-f0-9]{64}")
_TOKEN = re.compile(r"[A-Za-z0-9_-]{43}")
_IDEM = re.compile(r"[A-Za-z0-9_.~-]{16,128}")
_COLLECTION = "/v1/submissions"
_MAX_RECORD_BYTES = 1_048_576
_ROOT_MARKER = "http-quarantine"
_ROOT_MARKER_BYTES = b"SaveMyLiver HTTP quarantine v1\n"
_ROOT_DIRS = frozenset({"records", "archives", "incoming"})
_LEGACY_ENTRY_LIMIT = 20_000


@contextmanager
def record_lock(root: Path) -> Iterator[None]:
    """Cross-process lock shared by the review CLI and gateway commits."""
    with FileLock(safe_path(root, ".locks"), "contribution-records"):
        yield


def check_http_layout(root: Path) -> tuple[Path, bool]:
    """Read-only structural validation; return whether the root needs legacy migration."""
    root = safe_path(root)
    if not root.exists():
        return root, False
    if not root.is_dir():
        raise ValueError("HTTP gateway root must be a directory")
    allowed = _ROOT_DIRS | {".locks", _ROOT_MARKER}
    names = set()
    with os.scandir(root) as entries:
        for entry in entries:
            if entry.name not in allowed:
                raise ValueError("HTTP gateway requires a dedicated quarantine, not a mail or shared root")
            names.add(entry.name)
    for directory in (_ROOT_DIRS | {".locks"}) & names:
        if not safe_path(root, directory).is_dir():
            raise ValueError("invalid HTTP quarantine directory layout")
    if _ROOT_MARKER in names:
        marker = safe_path(root, _ROOT_MARKER)
        if not marker.is_file():
            raise ValueError("invalid HTTP quarantine marker")
        with marker.open("rb") as stream:
            if stream.read(len(_ROOT_MARKER_BYTES) + 1) != _ROOT_MARKER_BYTES:
                raise ValueError("invalid HTTP quarantine marker")
    elif names & _ROOT_DIRS:
        if not _ROOT_DIRS <= names:
            raise ValueError("incomplete legacy HTTP quarantine; use a dedicated empty directory")
        if any(safe_path(root, "incoming").iterdir()):
            raise ValueError("unrecognized legacy HTTP quarantine; inspect and back up the directory before migration")
        return root, True
    return root, False


def _check_root_layout(root: Path) -> Path:
    """Validate legacy ownership before any startup cleanup."""
    root, legacy = check_http_layout(root)
    if legacy:
        _check_legacy_records(root)
    return root


def _check_legacy_records(root: Path) -> None:
    """Never allow startup cleanup on untyped, unpaired files."""
    refusal = "unrecognized legacy HTTP quarantine; inspect and back up the directory before migration"
    records = safe_path(root, "records")
    archives = safe_path(root, "archives")
    ids = set()
    for index, entry in enumerate(records.iterdir(), 1):
        if index > _LEGACY_ENTRY_LIMIT or entry.suffix != ".json" or not _ID.fullmatch(entry.stem):
            raise ValueError(refusal)
        try:
            record = safe_path(records, entry.name)
            if not record.is_file():
                raise ValueError(refusal)
            with record.open("rb") as stream:
                raw = stream.read(_MAX_RECORD_BYTES + 1)
            if len(raw) > _MAX_RECORD_BYTES:
                raise ValueError(refusal)
            row = json.loads(raw)
            if (not isinstance(row, dict) or type(row.get("schema_version")) is not int
                    or row["schema_version"] != 1 or row.get("submission_id") != entry.stem
                    or row.get("source") == "email"
                    or not all(isinstance(row.get(key), str) and _HASH.fullmatch(row[key])
                               for key in ("digest", "token_hash", "idempotency_hash"))
                    or type(row.get("size_bytes")) is not int or not 1 <= row["size_bytes"] <= MAX_UPLOAD_BYTES):
                raise ValueError(refusal)
            aliases = row.get("retry_aliases", [])
            if (not isinstance(aliases, list) or len(aliases) > 64
                    or any(not isinstance(alias, str) or not _HASH.fullmatch(alias) for alias in aliases)):
                raise ValueError(refusal)
            archive = safe_path(archives, f"{entry.stem}.zip")
            if not archive.is_file() or archive.stat().st_size != row["size_bytes"]:
                raise ValueError(refusal)
        except (OSError, ValueError):
            raise ValueError(refusal) from None
        ids.add(entry.stem)
    for index, entry in enumerate(archives.iterdir(), 1):
        if index > _LEGACY_ENTRY_LIMIT or entry.suffix != ".zip" or entry.stem not in ids:
            raise ValueError(refusal)


@dataclass(frozen=True)
class Limits:
    max_bytes: int = MAX_UPLOAD_BYTES
    disk_bytes: int = 2_000_000_000
    max_records: int = 2_000
    concurrency: int = 8
    rate_count: int = 30
    rate_seconds: int = 60
    socket_timeout: float = 15
    upload_timeout: float = 120

    def __post_init__(self):
        if not 1 <= self.max_bytes <= MAX_UPLOAD_BYTES or self.disk_bytes < self.max_bytes:
            raise ValueError("invalid archive or disk limit")
        if not 1 <= self.max_records <= 20_000 or not 1 <= self.concurrency <= 64:
            raise ValueError("invalid record or concurrency limit")
        if min(self.rate_count, self.rate_seconds, self.socket_timeout, self.upload_timeout) <= 0:
            raise ValueError("non-positive service limit")


class RequestError(Exception):
    def __init__(self, code: int, error: str):
        self.code, self.error = code, error


class Store:
    def __init__(self, root: Path, limits: Limits):
        self.root = root.absolute()
        self.limits = limits
        self.guard = threading.Lock()
        self.reserved = 0
        self.archive_bytes = 0
        self.record_bytes = 0
        self.rows: dict[str, dict[str, Any]] = {}
        self.idempotency: dict[str, str] = {}
        self.digests: dict[str, tuple[str, str]] = {}
        for child in ("records", "archives", "incoming"):
            safe_path(self.root, child).mkdir(mode=0o700, parents=True, exist_ok=True)
        self._load()

    def _load(self):
        with record_lock(self.root):
            for file in safe_path(self.root, "records").iterdir():
                if file.name.startswith(".") and file.name.endswith(".tmp") and not file.is_symlink():
                    file.unlink()
                elif file.suffix == ".json" and _ID.fullmatch(file.stem):
                    record = self.read(file.stem)
                    if record is None:
                        raise ValueError("invalid persisted submission record")
                    try:
                        archive = safe_path(self.root, "archives", f"{file.stem}.zip")
                        if not archive.is_file() or archive.stat().st_size != record["size_bytes"]:
                            raise ValueError("archive and submission record disagree")
                        self.record_bytes += _MAX_RECORD_BYTES
                        self.archive_bytes += archive.stat().st_size
                        self._register(record)
                    except KeyError:
                        raise ValueError("invalid persisted submission record metadata") from None
            for file in safe_path(self.root, "incoming").iterdir():
                if file.suffix == ".part" and _ID.fullmatch(file.stem) and not file.is_symlink():
                    file.unlink()
            for file in safe_path(self.root, "archives").iterdir():
                if file.suffix == ".zip" and _ID.fullmatch(file.stem) and file.stem not in self.rows:
                    if not file.is_symlink():
                        file.unlink()

    def _register(self, record: dict[str, Any]):
        submission_id = record["submission_id"]
        self.rows[submission_id] = record
        self.idempotency[record["idempotency_hash"]] = submission_id
        self.digests[record["digest"]] = (record["token_hash"], submission_id)
        for alias in record.get("retry_aliases", []):
            self.idempotency[alias] = submission_id

    def read(self, submission_id: str) -> dict[str, Any] | None:
        path = safe_path(self.root, "records", f"{submission_id}.json")
        try:
            with path.open("rb") as stream:
                raw = stream.read(_MAX_RECORD_BYTES + 1)
            if len(raw) > _MAX_RECORD_BYTES:
                return None
            record = json.loads(raw)
        except (FileNotFoundError, UnicodeError, ValueError):
            return None
        if (not isinstance(record, dict) or record.get("schema_version") != 1
                or record.get("submission_id") != submission_id):
            return None
        return record

    @contextmanager
    def reserve(self, length: int) -> Iterator[None]:
        # Reserve metadata too; bounded notes/records are included in initial usage.
        reservation = length + _MAX_RECORD_BYTES
        with self.guard:
            if self.reserved + self.archive_bytes + self.record_bytes + reservation > self.limits.disk_bytes:
                raise RequestError(507, "quarantine_full")
            if len(self.rows) >= self.limits.max_records:
                raise RequestError(507, "quarantine_full")
            self.reserved += reservation
        try:
            yield
        finally:
            with self.guard:
                self.reserved -= reservation

    @staticmethod
    def encode(record) -> bytes:
        raw = (json.dumps(record, ensure_ascii=False, separators=(",", ":"), allow_nan=False) + "\n").encode()
        if len(raw) > _MAX_RECORD_BYTES:
            raise RequestError(422, "archive_metadata_too_large")
        return raw

    def commit(self, *, staging: Path, length: int, digest: str, metadata: dict[str, Any],
               token_hash: str, idempotency_hash: str) -> tuple[str, bool]:
        with self.guard, record_lock(self.root):
            if submission_id := self.idempotency.get(idempotency_hash):
                return submission_id, True
            previous = self.digests.get(digest)
            if previous:
                previous_token, submission_id = previous
                if not hmac.compare_digest(previous_token, token_hash):
                    # Do not disclose IDs, status, or a bearer usable for a different submission.
                    raise RequestError(409, "submission_conflict")
                record = self.read(submission_id)
                if record is None:
                    raise RequestError(503, "submission_unavailable")
                aliases = record.get("retry_aliases", [])
                if len(aliases) >= 64:
                    raise RequestError(409, "submission_conflict")
                record["retry_aliases"] = [*aliases, idempotency_hash]
                path = safe_path(self.root, "records", f"{submission_id}.json")
                encoded = self.encode(record)
                atomic_write(path, encoded)
                self._register(record)
                return submission_id, True
            if len(self.rows) >= self.limits.max_records:
                raise RequestError(507, "quarantine_full")
            submission_id = uuid.uuid4().hex
            record = {
                "schema_version": 1, "submission_id": submission_id, "token_hash": token_hash,
                "digest": digest, "idempotency_hash": idempotency_hash, "status": "pending",
                "created_at_ms": time.time_ns() // 1_000_000, "size_bytes": length, "metadata": metadata,
            }
            encoded = self.encode(record)
            archive = safe_path(self.root, "archives", f"{submission_id}.zip")
            os.replace(staging, archive)
            try:
                atomic_write(safe_path(self.root, "records", f"{submission_id}.json"), encoded)
            except BaseException:
                archive.unlink(missing_ok=True)
                raise
            self.archive_bytes += length
            self.record_bytes += _MAX_RECORD_BYTES
            self._register(record)
            return submission_id, False


class GatewayServer(ThreadingHTTPServer):
    daemon_threads = False

    def __init__(self, address, root: Path, *, limits: Limits = Limits(),
                 validator: Callable[[Path], dict[str, Any]] | None = None):
        if validator is None:
            from savemyliver.contributions.quarantine import validate_archive

            validator = validate_archive
        self.validator = validator
        self.limits = limits
        root = _check_root_layout(root)
        root.mkdir(mode=0o700, parents=True, exist_ok=True)
        self._instance = FileLock(safe_path(root, ".locks"), "contribution-gateway-instance")
        self._instance.__enter__()
        try:
            # The mail initializer uses the same cross-process record lock.
            with record_lock(root):
                _check_root_layout(root)
                marker = safe_path(root, _ROOT_MARKER)
                if not marker.exists():
                    atomic_write(marker, _ROOT_MARKER_BYTES)
            self.store = Store(root, limits)
            self._slots = threading.BoundedSemaphore(limits.concurrency)
            self._rate_lock = threading.Lock()
            self._hits: dict[str, deque[float]] = {}
            super().__init__(address, Handler)
        except BaseException:
            self._instance.__exit__()
            raise

    def server_close(self):
        try:
            super().server_close()
        finally:
            self._instance.__exit__()

    def process_request(self, request, client_address):
        if not self._slots.acquire(blocking=False):
            # Do not spawn an unbounded worker thread to report overload.
            with suppress(OSError):
                request.settimeout(0.1)
                request.sendall(b"HTTP/1.0 503 Service Unavailable\r\nConnection: close\r\nContent-Length: 0\r\n\r\n")
            self.shutdown_request(request)
            return
        try:
            super().process_request(request, client_address)
        except BaseException:
            self._slots.release()
            raise

    def process_request_thread(self, request, client_address):
        try:
            super().process_request_thread(request, client_address)
        finally:
            self._slots.release()

    def allow(self, address: str) -> bool:
        now = time.monotonic()
        cutoff = now - self.limits.rate_seconds
        with self._rate_lock:
            if address not in self._hits and len(self._hits) >= 4_096:
                self._hits = {key: vals for key, vals in self._hits.items() if vals and vals[-1] > cutoff}
                if len(self._hits) >= 4_096:
                    return False
            hits = self._hits.setdefault(address, deque())
            while hits and hits[0] <= cutoff:
                hits.popleft()
            if len(hits) >= self.limits.rate_count:
                return False
            hits.append(now)
            return True

    def handle_error(self, request, client_address):
        # A last-resort server error must not log authorization, headers, body, or exception arguments.
        return


class Handler(BaseHTTPRequestHandler):
    server: GatewayServer
    server_version = "SaveMyLiver-Contributions"
    sys_version = ""

    def setup(self):
        super().setup()
        self.connection.settimeout(self.server.limits.socket_timeout)
        # A client sending one header byte per inactivity interval may otherwise
        # occupy a worker indefinitely. End the header phase on an absolute deadline.
        self._header_timer = threading.Timer(self.server.limits.socket_timeout, self._end_header_phase)
        self._header_timer.daemon = True
        self._header_timer.start()

    def _end_header_phase(self):
        with suppress(OSError):
            self.connection.shutdown(socket.SHUT_RDWR)

    def finish(self):
        self._header_timer.cancel()
        super().finish()

    def log_message(self, format, *args):
        return

    def _json(self, code: int, body: dict[str, Any]):
        raw = json.dumps(body, separators=(",", ":")).encode()
        self.send_response(code)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(raw)))
        self.send_header("Connection", "close")
        self.send_header("Cache-Control", "no-store")
        self.send_header("X-Content-Type-Options", "nosniff")
        self.end_headers()
        self.close_connection = True
        self.wfile.write(raw)

    def _header(self, name: str) -> str:
        values = self.headers.get_all(name, [])
        if len(values) > 1:
            raise RequestError(400, "invalid_headers")
        return values[0] if values else ""

    def _token_hash(self) -> str:
        auth = self._header("Authorization")
        scheme, sep, token = auth.partition(" ")
        if not sep or scheme.lower() != "bearer" or not _TOKEN.fullmatch(token):
            raise RequestError(401, "authentication_required")
        return hashlib.sha256(token.encode("ascii")).hexdigest()

    def _execute(self, callback):
        self._header_timer.cancel()
        try:
            if not self.server.allow(self.client_address[0]):
                raise RequestError(429, "rate_limit")
            callback()
        except RequestError as exc:
            with suppress(OSError):
                self._json(exc.code, {"error": exc.error})
        except TimeoutError:
            with suppress(OSError):
                self._json(408, {"error": "request_timeout"})
        except OSError:
            with suppress(OSError):
                self._json(503, {"error": "service_unavailable"})
        except RuntimeError:
            with suppress(OSError):
                self._json(503, {"error": "service_busy"})

    def do_POST(self):
        self._execute(self._post)

    def _post(self):
        if self.path != _COLLECTION:
            raise RequestError(404, "not_found")
        token_hash = self._token_hash()
        idem = self._header("Idempotency-Key")
        if not _IDEM.fullmatch(idem):
            raise RequestError(400, "invalid_idempotency_key")
        idem_hash = hashlib.sha256(f"{token_hash}:{idem}".encode("ascii")).hexdigest()
        if self._header("Transfer-Encoding") or self._header("Content-Encoding"):
            raise RequestError(400, "unsupported_encoding")
        if self._header("Content-Type").lower() != "application/zip":
            raise RequestError(415, "zip_required")
        raw_len = self._header("Content-Length")
        if not raw_len or not re.fullmatch(r"[0-9]{1,12}", raw_len):
            raise RequestError(411, "content_length_required")
        length = int(raw_len)
        if length <= 0:
            raise RequestError(400, "empty_archive")
        if length > self.server.limits.max_bytes:
            raise RequestError(413, "archive_too_large")

        store = self.server.store
        with store.guard:
            previous = store.idempotency.get(idem_hash)
        if previous:
            # Drain the bounded retry body before replying. Otherwise a streaming
            # HTTP client can see a connection reset instead of our prior receipt.
            self._stream(length, lambda _: None)
            row = self._receipt(previous, token_hash, missing_code=503)
            self._json(200, {**row, "duplicate": True})
            return

        with store.reserve(length):
            staging = safe_path(store.root, "incoming", f"{uuid.uuid4().hex}.part")
            digest = hashlib.sha256()
            try:
                def write(block: bytes):
                    digest.update(block)
                    stream.write(block)

                with staging.open("xb") as stream:
                    self._stream(length, write)
                    stream.flush()
                    os.fsync(stream.fileno())
                try:
                    metadata = self.server.validator(staging)
                except (ValueError, TypeError, KeyError, zipfile.BadZipFile):
                    raise RequestError(422, "invalid_archive") from None
                if not isinstance(metadata, dict):
                    raise RequestError(422, "invalid_archive")
                submission_id, duplicate = store.commit(staging=staging, length=length, digest=digest.hexdigest(),
                                                         metadata=metadata, token_hash=token_hash,
                                                         idempotency_hash=idem_hash)
            finally:
                staging.unlink(missing_ok=True)
        row = self._receipt(submission_id, token_hash, missing_code=503)
        self._json(200 if duplicate else 201, {**row, "duplicate": duplicate})

    def _stream(self, remaining: int, accept: Callable[[bytes], Any]):
        deadline = time.monotonic() + self.server.limits.upload_timeout
        while remaining:
            seconds = deadline - time.monotonic()
            if seconds <= 0:
                raise RequestError(408, "request_timeout")
            self.connection.settimeout(min(seconds, self.server.limits.socket_timeout))
            block = self.rfile.read1(min(remaining, 1024 * 1024))
            if not block:
                raise RequestError(400, "incomplete_archive")
            remaining -= len(block)
            accept(block)

    def do_GET(self):
        self._execute(self._get)

    def _get(self):
        place, _, submission_id = self.path.rpartition("/")
        if place != _COLLECTION or not _ID.fullmatch(submission_id):
            raise RequestError(404, "not_found")
        self._json(200, self._receipt(submission_id, self._token_hash()))

    def _receipt(self, submission_id: str, token_hash: str, *, missing_code: int = 404) -> dict:
        # Reviews are written atomically by another process. Never project the POST cache.
        row = self.server.store.read(submission_id)
        saved = row.get("token_hash") if row else None
        if not isinstance(saved, str) or not hmac.compare_digest(saved, token_hash):
            error = "not_found" if missing_code == 404 else "submission_unavailable"
            raise RequestError(missing_code, error)
        status = row.get("status")
        if not isinstance(status, str) or status not in STATUSES:
            raise RequestError(503, "submission_unavailable")
        return {"submission_id": submission_id, "status": status, **review_details(row, status)}



def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", required=True, type=Path)
    parser.add_argument("--host", default="127.0.0.1")
    parser.add_argument("--port", type=int, default=8780)
    parser.add_argument("--quota-bytes", type=int, default=2_000_000_000)
    args = parser.parse_args(argv)
    with GatewayServer((args.host, args.port), args.root, limits=Limits(disk_bytes=args.quota_bytes)) as server:
        try:
            server.serve_forever()
        except KeyboardInterrupt:
            pass
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
