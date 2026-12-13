"""Cooperative, process-scoped ownership of a window identifier."""

import hashlib
import os
from pathlib import Path


def window_lock_dir(root: Path) -> Path:
    """Return the shared cooperative window-lock directory under a workspace root."""
    return Path(root) / "runs" / "locks"


class WindowLease:
    """OS lock automatically released on process exit; applies only to cooperating clients."""

    def __init__(self, directory: Path, window_id: str):
        directory.mkdir(parents=True, exist_ok=True)
        if window_id.startswith("yomori:"):
            window_id = window_id.casefold()
        self.path = directory / (hashlib.sha256(window_id.encode()).hexdigest() + ".lock")
        self.file = None

    def __enter__(self):
        if self.file is not None:
            raise RuntimeError("window lease is already active")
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
            raise RuntimeError("window already has an active input owner") from exc
        return self

    def __exit__(self, *_):
        if self.file:
            self.file.close()
            self.file = None
