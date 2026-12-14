"""Connection-only smoke for the project's approved IMAP mailbox.

Do not log protocol traffic, replies, account information, or exceptions.
An EXAMINE (imaplib's select(..., readonly=True)) never opens a writable inbox.
"""

from __future__ import annotations

import imaplib
import os
import ssl
from collections.abc import Callable, Mapping

_HOST = "imap.163.com"
_PORT = 993
_MAILBOX = "INBOX"
_ADDRESS = "savemyliver@163.com"
_TIMEOUT = 15


def check(
    environment: Mapping[str, str],
    connector: Callable[..., imaplib.IMAP4_SSL] | None = None,
) -> str:
    """Return a fixed diagnostic category; no value returned by IMAP is replayed."""
    if environment.get("SML_MAIL_CONFIG_VALID", "").lower() != "true":
        return "invalid_configuration"
    auth_code = environment.get("SML_MAIL_AUTH_CODE", "")
    if not auth_code or len(auth_code) > 256 or not all(33 <= ord(c) <= 126 for c in auth_code):
        return "missing_or_invalid_auth_code"

    session = None
    result = "tls_connection_failed"
    try:
        context = ssl.create_default_context()
        context.minimum_version = ssl.TLSVersion.TLSv1_2
        session = (connector or imaplib.IMAP4_SSL)(
            _HOST, _PORT, ssl_context=context, timeout=_TIMEOUT
        )
        result = "authentication_failed"
        status, _ = session.login(_ADDRESS, auth_code)
        if status == "OK":
            result = "readonly_examine_failed"
            status, _ = session.select(_MAILBOX, readonly=True)
            if status == "OK":
                result = "ok"
    except Exception:
        # A service error string may contain the supplied mailbox address.
        pass
    finally:
        if session is not None:
            try:
                status, _ = session.logout()
                if status not in {"OK", "BYE"} and result == "ok":
                    result = "logout_failed"
            except Exception:
                if result == "ok":
                    result = "logout_failed"
    return result


def main() -> int:
    result = check(os.environ)
    if result == "ok":
        print("IMAP TLS, authentication, read-only INBOX access, and logout passed.")
        return 0
    print(f"IMAP read-only check did not pass: {result}.")
    return 1


if __name__ == "__main__":
    raise SystemExit(main())
