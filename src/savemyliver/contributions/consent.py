"""Bind the user-visible confirmation to the exact payload, channel and recipient."""

import hashlib
import hmac
import json
import re

from savemyliver.contributions.quarantine import KINDS


def details(*, sha256: str, kind: str, channel: str, destination: str) -> dict:
    if (not re.fullmatch(r"[0-9a-f]{64}", sha256) or kind not in KINDS
            or channel not in {"http", "email"} or not destination):
        raise ValueError("invalid contribution confirmation fields")
    scope = {"sha256": sha256, "kind": kind, "channel": channel, "destination": destination}
    canonical = json.dumps(scope, sort_keys=True, separators=(",", ":")).encode("ascii")
    return {**scope, "consent_code": hashlib.sha256(b"SML:submission-consent:v1\x00" + canonical).hexdigest()}


def require(code: str, **scope) -> dict:
    expected = details(**scope)
    if not isinstance(code, str) or not re.fullmatch(r"[0-9a-f]{64}", code):
        raise ValueError("missing or invalid contribution consent code")
    if not hmac.compare_digest(expected["consent_code"], code):
        raise ValueError("contribution confirmation does not match payload, kind or destination")
    return expected
