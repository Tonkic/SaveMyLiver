"""Local submission previews, consent-bound uploads and private receipt lookups."""

import argparse
import http.client
import ipaddress
import json
import re
import secrets
import sys
from pathlib import Path
from urllib.parse import urlsplit

from savemyliver.contributions import consent, mail_format
from savemyliver.contributions.client_archive import preview as _preview
from savemyliver.contributions.client_archive import reviewed_archive
from savemyliver.contributions.private_receipt import read_receipt, save_receipt
from savemyliver.contributions.quarantine import ArchiveRejected
from savemyliver.contributions.review_status import STATUSES, review_details
from savemyliver.knowledge.storage import FileLock, safe_path

_ID = r"[0-9a-f]{32}"
_SHA = r"[0-9a-f]{64}"
_PATH = "/v1/submissions"
_MAX_RESPONSE = 16 * 1024


def _origin(value: str) -> str:
    """Trusted runtime setting only. Never infer a receiver from a draft or ZIP."""
    if not value or not value.isascii() or any(ord(c) < 33 or c in "\\?#@%\x7f" for c in value):
        raise ValueError("invalid submission service origin")
    parts = urlsplit(value)
    host = parts.hostname or ""
    if (parts.path not in ("", "/") or not host or parts.netloc.endswith(":")
            or parts.port == 0 or parts.scheme not in ("https", "http")):
        raise ValueError("expected HTTPS origin without path, credentials or query")
    authority = f"[{host}]" if ":" in host else host
    if parts.port is not None:
        authority += f":{parts.port}"
    if parts.netloc.lower() != authority:
        raise ValueError("ambiguous submission origin")
    if parts.scheme == "http" and host not in {"127.0.0.1", "::1", "localhost"}:
        raise ValueError("HTTP is restricted to loopback tests")
    if host == "localhost" and parts.scheme == "http":
        host = "127.0.0.1"
    if ":" in host:
        host = f"[{ipaddress.IPv6Address(host)}]"
    elif not re.fullmatch(r"[a-z0-9.-]+", host):
        raise ValueError("invalid submission service hostname")
    port = parts.port or (443 if parts.scheme == "https" else 80)
    return f"{parts.scheme}://{host}:{port}"


def _request(state: dict, body: bytes | None = None) -> dict:
    # http.client does not follow Location, send cookies, use netrc or read proxy variables.
    origin = urlsplit(state["endpoint"])
    connection = http.client.HTTPSConnection if origin.scheme == "https" else http.client.HTTPConnection
    client = connection(origin.hostname, origin.port, timeout=30)
    headers = {"Authorization": f"Bearer {state['token']}", "Accept": "application/json"}
    method, path = "POST", _PATH
    if body is None:
        method, path = "GET", f"{_PATH}/{state['submission_id']}"
    else:
        headers.update({"Content-Type": "application/zip", "Idempotency-Key": state["key"]})
    try:
        client.request(method, path, body, headers)
        response = client.getresponse()
        if response.status not in ((200,) if body is None else (200, 201)):
            raise ValueError(f"submission service returned HTTP {response.status}; no redirect followed")
        data = response.read(_MAX_RESPONSE + 1)
    finally:
        client.close()
    if len(data) > _MAX_RESPONSE:
        raise ValueError("oversized submission response")
    reply = json.loads(data)
    if (not isinstance(reply, dict) or not isinstance(reply.get("submission_id"), str)
            or not re.fullmatch(_ID, reply["submission_id"])
            or not isinstance(reply.get("status"), str) or reply["status"] not in STATUSES
            or (state["submission_id"] and state["submission_id"] != reply["submission_id"])
            or (body is not None and not isinstance(reply.get("duplicate"), bool))):
        raise ValueError("invalid submission response")
    status = reply["status"]
    result = {"submission_id": reply["submission_id"], "status": status, **review_details(reply, status)}
    if body is not None:
        result["duplicate"] = reply["duplicate"]
    return result


def _receipt_file(receipt: Path) -> Path:
    path = Path(receipt).absolute()
    return safe_path(path.parent, path.name)


def _state(path: Path, endpoint: str) -> dict:
    state = read_receipt(path)
    fields = {"sha256": _SHA, "token": r"[A-Za-z0-9_-]{43}", "key": _ID,
              "submission_id": f"(?:{_ID})?"}
    if (state.get("schema_version") != 1 or state.get("endpoint") != endpoint
            or any(not isinstance(state.get(key), str) or not re.fullmatch(pattern, state[key])
                   for key, pattern in fields.items())):
        raise ValueError("receipt invalid or belongs to a different endpoint")
    return state


def preview(source: Path, output: Path, *, endpoint: str | None = None,
            email: bool = False, **kwargs) -> dict:
    if email and endpoint is not None:
        raise ValueError("choose exactly one contribution channel")
    destination = _origin(endpoint) if endpoint is not None else None
    result = _preview(source, output, **kwargs)
    if email:
        result.update(mail_format.preview_details(result))
    if destination is not None:
        result["endpoint"] = destination
        result["consent"] = consent.details(sha256=result["sha256"], kind=result["kind"],
                                            channel="http", destination=destination)
    return result


def submit(archive: Path, *, endpoint: str, confirm_consent: str, receipt: Path) -> dict:
    """Check the entire approved scope before creating a receipt or contacting the network."""
    endpoint = _origin(endpoint)
    body, checked = reviewed_archive(Path(archive))
    digest = checked["sha256"]
    consent.require(confirm_consent, sha256=digest, kind=checked["kind"],
                    channel="http", destination=endpoint)
    path = _receipt_file(receipt)
    path.parent.mkdir(mode=0o700, parents=True, exist_ok=True)
    with FileLock(safe_path(path.parent, ".locks"), path.name.casefold()):
        if path.exists():
            state = _state(path, endpoint)
            if state["sha256"] != digest:
                raise ValueError("receipt belongs to a different archive; use a new receipt")
        else:
            state = {
                "schema_version": 1, "endpoint": endpoint, "sha256": digest,
                "key": secrets.token_hex(16), "token": secrets.token_urlsafe(32),
                "submission_id": "",
            }
            save_receipt(path, state)
        result = _request(state, body)
        save_receipt(path, {**state, "submission_id": result["submission_id"]})
        return result


def status(*, endpoint: str, receipt: Path) -> dict:
    state = _state(_receipt_file(receipt), _origin(endpoint))
    if not state["submission_id"]:
        raise ValueError("no confirmed submission ID; retry with the same archive and receipt")
    return _request(state)


def main(argv=None) -> int:
    for stream in (sys.stdout, sys.stderr):
        if hasattr(stream, "reconfigure"):
            stream.reconfigure(encoding="utf-8")
    parser = argparse.ArgumentParser(description="活动投稿：离线预览、逐包授权提交、凭回执查询", allow_abbrev=False)
    subs = parser.add_subparsers(dest="action", required=True)
    local = subs.add_parser("preview", help="离线制作待核对的 ZIP，不上传", allow_abbrev=False)
    local.add_argument("source", type=Path, help="只含投稿材料的暂存目录")
    local.add_argument("--output", required=True, type=Path, help="新 ZIP 路径，必须在暂存目录外")
    local.add_argument("--evidence", action="append", default=[], help="逐个指定 evidence/ 内的文件名")
    local.add_argument("--confirm-redacted", action="store_true", help="已逐张确认所有截图均已脱敏")
    target = local.add_mutually_exclusive_group()
    target.add_argument("--endpoint", help="仅预览可信服务地址，不访问网络")
    target.add_argument("--email", action="store_true", help="离线预览官方投稿邮件及实际收件方")
    mail = subs.add_parser("export-email", help="导出已批准的邮件草稿，不发送", allow_abbrev=False)
    mail.add_argument("archive", type=Path)
    mail.add_argument("--output", type=Path, required=True, help="新建 .eml 草稿路径")
    mail.add_argument("--confirm-consent", required=True, help="用户已批准的邮件预览 consent_code")
    mail.add_argument("--max-message-bytes", type=int, default=mail_format.MAX_MESSAGE_BYTES,
                      help="邮件平台允许的整封编码后邮件字节数")
    send = subs.add_parser("submit", help="仅在用户同意本次预览及接收地址后提交", allow_abbrev=False)
    send.add_argument("archive", type=Path)
    send.add_argument("--confirm-consent", required=True, help="用户已批准的预览 consent_code")
    lookup = subs.add_parser("status", help="读取已确认的投稿状态", allow_abbrev=False)
    for sub in (send, lookup):
        sub.add_argument("--receipt", type=Path, required=True, help="个人专用的回执文件，重试时保持不变")
        sub.add_argument("--endpoint", required=True, help="可信 HTTPS 服务源地址，无路径")
    args = parser.parse_args(argv)
    try:
        if args.action == "preview":
            result = preview(args.source, args.output, endpoint=args.endpoint, email=args.email,
                             evidence=args.evidence, confirm_redacted=args.confirm_redacted)
        elif args.action == "export-email":
            result = mail_format.export(args.archive, args.output, confirm_consent=args.confirm_consent,
                                        max_message_bytes=args.max_message_bytes)
        elif args.action == "submit":
            result = submit(args.archive, endpoint=args.endpoint, confirm_consent=args.confirm_consent,
                            receipt=args.receipt)
        else:
            result = status(endpoint=args.endpoint, receipt=args.receipt)
    except (OSError, http.client.HTTPException, ValueError, TypeError, KeyError, RuntimeError) as exc:
        # Never echo untrusted server content, private receipts or local validation input.
        message = {
            "preview": "预览失败，检查材料、脱敏确认、大小限制和输出路径。未上传。",
            "export-email": "邮件草稿未生成，请核对原预览确认码、输出路径和邮件平台大小限制。未发送。",
            "submit": "尚未确认提交成功。请核对确认码、地址和回执；重试时复用原 ZIP 和回执。",
            "status": "查询失败，请核对服务地址和私人回执。"
        }[args.action]
        error = {"error": message}
        if isinstance(exc, ArchiveRejected):
            error["code"] = exc.code
        print(json.dumps(error, ensure_ascii=False), file=sys.stderr)
        return 1
    print(json.dumps(result, indent=2, ensure_ascii=False))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
