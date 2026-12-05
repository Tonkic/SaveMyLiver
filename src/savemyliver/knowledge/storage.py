"""Path containment and bounded JSON reads for offline evidence and memory."""

import json
from pathlib import Path

from savemyliver.catalog.manifest import is_redirect

MAX_JSON = 2 * 1024 * 1024


def safe_path(root, *parts):
    """Reject traversal, symlinks and Windows junctions, including existing ancestors."""
    root = Path(root).absolute()
    path = root.joinpath(*parts)
    if ".." in path.parts or not path.is_relative_to(root):
        raise ValueError("path outside allowed root")
    for item in (path, *path.parents):
        if item.is_symlink() or (item.exists() and is_redirect(item)):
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
