"""Private client retry state. A submission bearer is never part of an archive."""

import json
import os
import stat
import tempfile
from pathlib import Path

MAX_RECEIPT = 16 * 1024


def _windows_current_user(data: bytes, *, protect: bool) -> bytes:
    """Windows ignores POSIX 0600. Bind the entire receipt to the current user's DPAPI key."""
    import ctypes
    from ctypes import wintypes

    class Blob(ctypes.Structure):
        _fields_ = [("size", wintypes.DWORD), ("data", ctypes.c_void_p)]

    source = ctypes.create_string_buffer(data)
    raw = Blob(len(data), ctypes.addressof(source))
    out = Blob()
    api = ctypes.windll.crypt32
    operation = api.CryptProtectData if protect else api.CryptUnprotectData
    # CRYPTPROTECT_UI_FORBIDDEN; never use LOCAL_MACHINE or fall back to plaintext.
    if not operation(ctypes.byref(raw), None, None, None, None, 1, ctypes.byref(out)):
        raise ValueError("cannot access private receipt with the current Windows user")
    try:
        return ctypes.string_at(out.data, out.size)
    finally:
        ctypes.windll.kernel32.LocalFree(ctypes.c_void_p(out.data))


def save_receipt(path: Path, state: dict) -> None:
    payload = json.dumps(state, separators=(",", ":")).encode()
    if os.name == "nt":
        payload = _windows_current_user(payload, protect=True)
    fd, name = tempfile.mkstemp(dir=path.parent)
    try:
        with os.fdopen(fd, "wb") as stream:
            stream.write(payload)
            stream.flush()
            os.fsync(stream.fileno())
        os.replace(name, path)
    finally:
        Path(name).unlink(missing_ok=True)


def read_receipt(path: Path) -> dict:
    info = path.lstat()
    if not stat.S_ISREG(info.st_mode) or info.st_nlink != 1 or info.st_size > MAX_RECEIPT:
        raise ValueError("invalid receipt file")
    if os.name != "nt" and (info.st_mode & 0o077 or info.st_uid != os.getuid()):
        raise ValueError("receipt must be private to the current user (0600)")
    data = path.read_bytes()
    if os.name == "nt":
        data = _windows_current_user(data, protect=False)
    value = json.loads(data)
    if not isinstance(value, dict):
        raise ValueError("invalid receipt")
    return value
