"""Offline draft formatting for the official contribution inbox; never sends mail."""

import base64
import os
from pathlib import Path

from savemyliver.catalog.limits import DEFAULT_TRANSFER_BYTES
from savemyliver.contributions import consent
from savemyliver.contributions.client_archive import reviewed_archive
from savemyliver.knowledge.storage import safe_path

OFFICIAL_RECIPIENT = "savemyliver@163.com"
SUBJECT = "[SaveMyLiver Contribution v1]"
ATTACHMENT = "savemyliver-contribution.zip"
BODY = "护肝酱活动投稿。请在隔离审核区检查随信附带的 ZIP。收件不等于审核通过。"
MAX_MESSAGE_BYTES = 140_000_000  # wire cap for a 100 MB ZIP plus MIME/base64 overhead
CRLF = b"\r\n"
# 57 decoded bytes produce 76 encoded bytes. Use larger aligned writes without buffering the MIME.
_BLOCK = 57 * 4096


def _draft(archive: dict) -> tuple[bytes, bytes]:
    boundary = f"sml-{archive['sha256'][:40]}"
    head = CRLF.join([
        f"To: {OFFICIAL_RECIPIENT}".encode("ascii"),
        f"Subject: {SUBJECT}".encode("ascii"),
        b"MIME-Version: 1.0",
        f'Content-Type: multipart/mixed; boundary="{boundary}"'.encode("ascii"),
        b"", f"--{boundary}".encode("ascii"),
        b"Content-Type: text/plain; charset=utf-8",
        b"Content-Transfer-Encoding: base64",
        b"", base64.b64encode(BODY.encode("utf-8"))[:76],
    ])
    encoded = base64.b64encode(BODY.encode("utf-8"))
    # The fixed short body has no variable content or user data.
    head += b"".join(CRLF + encoded[pos:pos + 76] for pos in range(76, len(encoded), 76))
    head += CRLF + CRLF.join([
        b"", f"--{boundary}".encode("ascii"),
        b"Content-Type: application/zip",
        b"Content-Transfer-Encoding: base64",
        f'Content-Disposition: attachment; filename="{ATTACHMENT}"'.encode("ascii"),
        b"", b"",
    ])
    return head, f"--{boundary}--\r\n".encode("ascii")


def _message_size(size: int, head: bytes, tail: bytes) -> int:
    return len(head) + 4 * ((size + 2) // 3) + 2 * ((size + 56) // 57) + len(tail)


def preview_details(archive: dict) -> dict:
    confirmation = consent.details(sha256=archive["sha256"], kind=archive["kind"],
                                   channel="email", destination=OFFICIAL_RECIPIENT)
    head, tail = _draft(archive)
    return {
        "consent": confirmation, "to": OFFICIAL_RECIPIENT, "subject": SUBJECT, "body": BODY,
        "attachment_name": ATTACHMENT,
        "attachment_size": archive["size"], "message_size": _message_size(archive["size"], head, tail),
    }


def export(archive: Path, output: Path, *, confirm_consent: str,
           max_message_bytes: int = MAX_MESSAGE_BYTES) -> dict:
    """Export a review-approved draft to a new private file, without sending."""
    if type(max_message_bytes) is not int or not 1 <= max_message_bytes <= MAX_MESSAGE_BYTES:
        raise ValueError("invalid mail platform message limit")
    source, checked = reviewed_archive(Path(archive))
    if not 0 < len(source) <= DEFAULT_TRANSFER_BYTES:
        raise ValueError("attachment exceeds transfer limit")
    consent.require(confirm_consent, sha256=checked["sha256"], kind=checked["kind"],
                    channel="email", destination=OFFICIAL_RECIPIENT)
    detail = preview_details({**checked, "size": len(source)})
    if detail["message_size"] > max_message_bytes:
        raise ValueError("MIME draft exceeds the configured mail platform limit")
    output = safe_path(Path(output).absolute())
    if output.suffix.lower() != ".eml":
        raise ValueError("choose a new .eml path")
    head, tail = _draft(checked)
    flags = os.O_WRONLY | os.O_CREAT | os.O_EXCL | getattr(os, "O_BINARY", 0)
    fd = os.open(output, flags, 0o600)
    try:
        with os.fdopen(fd, "wb") as stream:
            stream.write(head)
            for offset in range(0, len(source), _BLOCK):
                encoded = base64.b64encode(source[offset:offset + _BLOCK])
                stream.write(b"".join(encoded[pos:pos + 76] + CRLF for pos in range(0, len(encoded), 76)))
            stream.write(tail)
    except BaseException:
        output.unlink(missing_ok=True)
        raise
    return {**detail, "sent": False, "status": "draft_only"}
