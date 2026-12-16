"""Optional private-host IMAP transport for the isolated contribution queue."""

from __future__ import annotations

import imaplib
import json
import re
import ssl
import time
from contextlib import suppress
from email.errors import MessageError
from pathlib import Path

from savemyliver.contributions import mail_ingest
from savemyliver.contributions.mail_format import OFFICIAL_RECIPIENT, SUBJECT
from savemyliver.contributions.quarantine import ArchiveRejected
from savemyliver.knowledge.evidence import atomic_write, json_bytes, store_lock
from savemyliver.knowledge.storage import safe_path

HOST = "imap.163.com"
PORT = 993
FOLDER = "INBOX"
MAX_UINT = 2**32 - 1
UID_SPAN = 32
HEAD_PEEK = 8192
MAX_MESSAGES = 4
TIME_BUDGET = 90
SOCKET_TIMEOUT = 12
MAX_CONTROL_LINE = 16_384


class PollError(ValueError):
    """Safe, coarse failure category; never include server output."""


class BoundedIMAP(imaplib.IMAP4_SSL):
    """Cap reply lines/literals and aggregate bytes before imaplib allocates them."""

    def __init__(self, context: ssl.SSLContext, *, max_wire: int, deadline: float):
        self._literal_limit = HEAD_PEEK
        self._remaining = max_wire + UID_SPAN * (HEAD_PEEK + 8192) + 256_000
        self._deadline = deadline
        self._buffer = bytearray()
        super().__init__(HOST, PORT, ssl_context=context, timeout=SOCKET_TIMEOUT)

    def _set_timeout(self):
        remaining_time = self._deadline - time.monotonic()
        if remaining_time <= 0:
            raise PollError("imap_deadline")
        self.sock.settimeout(min(remaining_time, SOCKET_TIMEOUT))

    def _chunk(self, limit: int) -> bytes:
        self._set_timeout()
        if self._remaining < 1:
            raise PollError("imap_protocol_limit")
        # read() and readline() share our own bounded buffer. Read directly
        # from the TLS socket rather than imaplib's deprecated file property.
        raw = self.sock.recv(min(limit, self._remaining))
        if not raw:
            raise PollError("imap_incomplete_reply")
        self._remaining -= len(raw)
        return raw

    def send(self, data):
        self._set_timeout()
        return super().send(data)

    def _take(self, count: int) -> bytes:
        result = bytes(self._buffer[:count])
        del self._buffer[:count]
        return result

    def readline(self):
        while True:
            newline = self._buffer.find(b"\n")
            if newline >= 0:
                return self._take(newline + 1)
            else:
                room = MAX_CONTROL_LINE - len(self._buffer)
                if room <= 0:
                    raise PollError("imap_protocol_limit")
                self._buffer.extend(self._chunk(min(room, 4096)))

    def read(self, size):
        if (size < 0 or size > self._literal_limit
                or size > self._remaining + len(self._buffer)):
            raise PollError("imap_protocol_limit")
        raw = bytearray(self._take(size))
        while len(raw) < size:
            raw.extend(self._chunk(min(size - len(raw), 65_536)))
        return bytes(raw)


def _uint(raw: bytes) -> int:
    if not isinstance(raw, bytes) or not re.fullmatch(rb"[1-9][0-9]{0,9}", raw):
        raise PollError("imap_invalid_uid")
    number = int(raw)
    if number > MAX_UINT:
        raise PollError("imap_invalid_uid")
    return number


def _response_int(session, name: str) -> int:
    _, rows = session.response(name)
    if not isinstance(rows, list) or len(rows) != 1:
        raise PollError("imap_invalid_uid")
    return _uint(rows[0])


def _uid_present(header: bytes, uid: int) -> bool:
    values = re.findall(rb"(?:^|[ (])UID ([0-9]+)(?=[ )])", header)
    return len(values) == 1 and _uint(values[0]) == uid


def _search(session, start: int, end: int) -> list[int]:
    status, rows = session.uid("SEARCH", None, "UID", f"{start}:{end}")
    if status != "OK" or not isinstance(rows, list) or len(rows) != 1:
        raise PollError("imap_search_failed")
    row = rows[0]
    if not isinstance(row, bytes) or len(row) > UID_SPAN * 11:
        raise PollError("imap_search_failed")
    uids = [_uint(item) for item in row.split()]
    if len(set(uids)) != len(uids) or any(not start <= uid <= end for uid in uids):
        raise PollError("imap_search_failed")
    return sorted(uids)


def _size(session, uid: int) -> int:
    status, rows = session.uid("FETCH", str(uid), "(UID RFC822.SIZE)")
    if status != "OK" or not isinstance(rows, list) or len(rows) != 1:
        raise PollError("imap_fetch_failed")
    row = rows[0]
    if not isinstance(row, bytes) or not _uid_present(row, uid):
        raise PollError("imap_fetch_failed")
    sizes = re.findall(rb"(?:^|[ (])RFC822\.SIZE ([0-9]+)(?=[ )])", row)
    if len(sizes) != 1:
        raise PollError("imap_fetch_failed")
    return _uint(sizes[0])


def _fetch(session, uid: int, item: str, returned: bytes, limit: int) -> bytes:
    session._literal_limit = limit
    try:
        status, rows = session.uid("FETCH", str(uid), f"(UID {item}<0.{limit}>)")
    finally:
        session._literal_limit = HEAD_PEEK
    if (status != "OK" or not isinstance(rows, list) or len(rows) != 2
            or not isinstance(rows[0], tuple) or len(rows[0]) != 2
            or not isinstance(rows[0][0], bytes) or not isinstance(rows[0][1], bytes)
            or not isinstance(rows[1], bytes)):
        raise PollError("imap_fetch_failed")
    head, literal = rows[0]
    if (returned not in head or not _uid_present(head + b" " + rows[1], uid)
            or len(literal) > limit or not re.fullmatch(rb"(?: UID [0-9]+)?\)", rows[1])):
        raise PollError("imap_fetch_failed")
    return literal


def _candidate(session, uid: int) -> bool:
    raw = _fetch(session, uid, "BODY.PEEK[HEADER.FIELDS (SUBJECT)]",
                 b"BODY[HEADER.FIELDS (SUBJECT)]<0>", HEAD_PEEK)
    try:
        message, _ = mail_ingest._headers(raw, 0, len(raw))
        subject = mail_ingest._unique(message, "Subject", required=False)
        return subject is not None and str(subject) == SUBJECT
    except (mail_ingest.IntakeRejected, MessageError, IndexError, RecursionError, UnicodeError):
        return False


def _cursor(path: Path, uidvalidity: int) -> int:
    if not path.exists():
        return 0
    with path.open("rb") as stream:
        raw = stream.read(257)
    if len(raw) > 256:
        raise PollError("invalid_imap_cursor")
    value = json.loads(raw)
    if (not isinstance(value, dict) or set(value) != {"uidvalidity", "last_uid"}
            or type(value["uidvalidity"]) is not int or type(value["last_uid"]) is not int
            or not 0 <= value["last_uid"] <= MAX_UINT):
        raise PollError("invalid_imap_cursor")
    if value["uidvalidity"] != uidvalidity:
        raise PollError("imap_uidvalidity_changed")
    return value["last_uid"]


def _poll(session, root: Path, zip_limit: int, wire: int, max_messages: int) -> dict:
    cursor = safe_path(root, "imap-cursor.json")
    status, _ = session.select(FOLDER, readonly=True)
    if status != "OK":
        raise PollError("imap_examine_failed")
    uidvalidity = _response_int(session, "UIDVALIDITY")
    uidnext = _response_int(session, "UIDNEXT")
    previous = _cursor(cursor, uidvalidity)
    if previous >= uidnext:
        raise PollError("imap_uidnext_regressed")
    counts = {"imported": 0, "duplicates": 0, "ignored": 0, "rejected": 0}
    end = min(previous + UID_SPAN, uidnext - 1)
    transferred = 0
    fetched = 0

    def save(last: int) -> None:
        atomic_write(cursor, json_bytes({"uidvalidity": uidvalidity, "last_uid": last}))

    if previous == end:
        return counts
    for uid in _search(session, previous + 1, end):
        if not _candidate(session, uid):
            counts["ignored"] += 1
        else:
            length = _size(session, uid)
            if length > wire:
                counts["rejected"] += 1
            else:
                if fetched >= max_messages or transferred + length > wire:
                    return counts  # This UID will be retried on the next invocation.
                fetched += 1
                transferred += length
                raw = _fetch(session, uid, "BODY.PEEK[]", b"BODY[]<0>", length)
                if len(raw) != length:
                    raise PollError("imap_fetch_size_mismatch")
                try:
                    imported = mail_ingest.import_message(root, raw, zip_limit=zip_limit)
                except (mail_ingest.IntakeRejected, ArchiveRejected, MessageError):
                    counts["rejected"] += 1
                else:
                    key = "duplicates" if imported["duplicate"] else "imported"
                    counts[key] += 1
        save(uid)
    save(end)
    return counts


def poll(root: Path, environment, *, zip_limit: int = mail_ingest.DEFAULT_ZIP_LIMIT,
         max_wire: int | None = None, max_messages: int = MAX_MESSAGES,
         connector=BoundedIMAP) -> dict:
    """Check one finite UID window. Credential required; disabled unless separately enabled."""
    if environment.get("SML_MAIL_ENABLED") != "true":
        raise PollError("imap_intake_disabled")
    if environment.get("GITHUB_ACTIONS"):
        raise PollError("imap_intake_requires_private_host")
    auth = environment.get("SML_MAIL_AUTH_CODE", "")
    if not auth or len(auth) > 256 or not all(33 <= ord(char) <= 126 for char in auth):
        raise PollError("imap_missing_auth")
    root = mail_ingest._root(root)
    wire = mail_ingest.effective_wire_limit(zip_limit, max_wire)
    if type(max_messages) is not int or not 1 <= max_messages <= MAX_MESSAGES:
        raise PollError("invalid_imap_batch_size")
    with store_lock(root, "contribution-imap-cursor"):
        context = ssl.create_default_context()
        context.minimum_version = ssl.TLSVersion.TLSv1_2
        session = None
        try:
            session = connector(context, max_wire=wire, deadline=time.monotonic() + TIME_BUDGET)
            session.debug = 0
            status, _ = session.login(OFFICIAL_RECIPIENT, auth)
            if status != "OK":
                raise PollError("imap_authentication_failed")
            return _poll(session, root, zip_limit, wire, max_messages)
        except (imaplib.IMAP4.error, OSError):
            raise PollError("imap_unavailable") from None
        finally:
            if session is not None:
                with suppress(Exception):
                    session.logout()
                with suppress(Exception):
                    session.shutdown()
