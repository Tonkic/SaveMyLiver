"""Lightweight activity discovery for a fresh installation, without indexing or execution."""

from pathlib import Path

import yaml

from savemyliver.catalog.layout import event_pack_dirs, resource_root
from savemyliver.catalog.manifest import EventManifest, is_redirect
from savemyliver.catalog.preflight import graph_entry_path
from savemyliver.knowledge.evidence import identifier

_GAMES = frozenset({"hsr", "zzz", "ef", "ww"})
_SCAN_LIMIT = 200
_MANIFEST_LIMIT = 64 * 1024


def _entry(path: Path, event_id: str, source: str) -> dict:
    manifest_path = path / "event.yaml"
    if is_redirect(manifest_path):
        raise ValueError("linked manifest")
    with manifest_path.open("rb") as stream:
        raw = stream.read(_MANIFEST_LIMIT + 1)
    if len(raw) > _MANIFEST_LIMIT:
        raise ValueError("oversize manifest")
    manifest = EventManifest.model_validate(yaml.safe_load(raw))
    if manifest.id != event_id:
        raise ValueError("activity ID does not match directory")
    # Presence is not readiness. Leave digest, graph, templates, dependencies and
    # local execution approval to the existing per-event summary and preflight.
    graph = graph_entry_path(path, manifest)
    return {
        "event_id": manifest.id,
        "name": manifest.name[:160],
        "game": manifest.game,
        "version": manifest.version,
        "status": manifest.status,
        "source": source,
        "availability": "graph_unchecked" if graph else "reference_only",
    }


def discover_events(root: Path, *, game: str = "", query: str = "",
                    limit: int = 10, after: str = "") -> dict:
    if game and game not in _GAMES:
        raise ValueError("game must be hsr, zzz, ef or ww")
    if type(limit) is not int or not 1 <= limit <= 20:
        raise ValueError("limit must be an integer in [1, 20]")
    if len(query) > 160:
        raise ValueError("query exceeds 160 characters")
    if after:
        prefix, sep, slug = after.partition(".")
        if not sep or prefix not in _GAMES or (game and prefix != game):
            raise ValueError("after must be an event ID in the selected game")
        identifier(slug)
    query = query.strip().casefold()
    resources = resource_root(root)
    home = root.resolve()
    rows = []
    unavailable = 0
    scanned = 0
    previous = None
    next_cursor = None
    for path in event_pack_dirs(root):
        folder = path.parent.name
        if folder not in _GAMES or (game and folder != game):
            continue
        try:
            event_id = f"{folder}.{identifier(path.name)}"
        except ValueError:
            continue
        if event_id <= after:
            continue
        if len(rows) == limit or scanned == _SCAN_LIMIT:
            next_cursor = previous
            break
        scanned += 1
        previous = event_id
        local = resources is None or path.is_relative_to(home)
        source = "workspace" if resources is None else ("user" if local else "bundled")
        try:
            row = _entry(path, event_id, source)
        except (OSError, ValueError, yaml.YAMLError):
            unavailable += 1
            continue
        if query in f"{row['event_id']} {row['name']}".casefold():
            rows.append(row)
    return {"entries": rows, "next_cursor": next_cursor, "unavailable": unavailable}
