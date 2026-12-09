"""Path containment, cooperative storage locks, and bounded JSON reads."""

import hashlib
import json
import os
from pathlib import Path

from savemyliver.catalog.manifest import is_redirect

MAX_JSON = 2 * 1024 * 1024


class FileLock:
    """Process-scoped non-blocking OS file lock for offline data stores."""

    def __init__(self, directory: Path, name: str):
        directory.mkdir(parents=True, exist_ok=True)
        self.path = directory / (hashlib.sha256(name.encode("utf-8")).hexdigest() + ".lock")
        self.file = None

    def __enter__(self):
        if self.file is not None:
            raise RuntimeError("storage lock is already active")
        self.file = self.path.open("a+b")
        self.file.seek(0, os.SEEK_END)
        if not self.file.tell():
            self.file.write(b"0")
            self.file.flush()
        self.file.seek(0)
        try:
            if os.name == "nt":
                import msvcrt

                msvcrt.locking(self.file.fileno(), msvcrt.LK_NBLCK, 1)
            else:
                import fcntl

                fcntl.flock(self.file, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except OSError as exc:
            self.file.close()
            self.file = None
            raise RuntimeError("storage lock is already held by another process") from exc
        return self

    def __exit__(self, *_):
        if self.file:
            self.file.close()
            self.file = None


def safe_path(root, *parts):
    """Reject traversal, symlinks and Windows junctions inside root (without failing on OS ancestors)."""
    root = Path(root).absolute()
    path = root.joinpath(*parts)
    if ".." in path.parts or not path.is_relative_to(root):
        raise ValueError("path outside allowed root")
    current = root
    if current.is_symlink() or (current.exists() and is_redirect(current)):
        raise ValueError("linked paths are not allowed")
    for part in path.relative_to(root).parts:
        current = current / part
        if current.is_symlink() or (current.exists() and is_redirect(current)):
            raise ValueError("linked paths are not allowed")
    if not path.resolve().is_relative_to(root.resolve()):
        raise ValueError("path outside allowed root")
    return path


def read_json(path):
    path = Path(path)
    if path.stat().st_size > MAX_JSON:
        raise ValueError("JSON size limit exceeded")
    value = json.loads(path.read_text("utf-8"))
    if not isinstance(value, dict):
        raise TypeError("expected a JSON object")
    return value
