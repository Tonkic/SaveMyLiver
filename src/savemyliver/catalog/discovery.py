"""Lightweight activity discovery for a fresh installation, without indexing or execution."""

from pathlib import Path

import yaml

from savemyliver.catalog.layout import catalog_roots, resource_root
from savemyliver.catalog.manifest import EventManifest, is_redirect
from savemyliver.catalog.preflight import graph_entry_path
from savemyliver.knowledge.evidence import identifier
from savemyliver.knowledge.storage import safe_path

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


def _effective_paths(root: Path, game: str) -> tuple[dict[str, Path | None], int]:
    """Read a catalog without letting an invalid path poison unrelated entries."""
    choices: dict[str, Path | None] = {}
    blocked_games = set()
    unavailable_groups = 0
    games = (game,) if game else sorted(_GAMES)
    for base in catalog_roots(root):
        try:
            packs = safe_path(base, "event_packs")
        except (OSError, ValueError):
            # An invalid higher-priority resource layer must not silently fall back.
            unavailable_groups += 1
            break
        for folder in games:
            if folder in blocked_games:
                continue
            try:
                game_dir = safe_path(packs, folder)
                if not game_dir.exists():
                    continue
                packages = list(game_dir.iterdir())
            except (OSError, ValueError):
                unavailable_groups += 1
                blocked_games.add(folder)
                continue
            for package in packages:
                try:
                    event_id = f"{folder}.{identifier(package.name)}"
                except ValueError:
                    continue
                if event_id in choices:
                    continue
                try:
                    manifest = safe_path(game_dir, package.name, "event.yaml")
                    if manifest.is_file():
                        choices[event_id] = package
                except (OSError, ValueError):
                    # A linked override blocks this exact ID rather than revealing
                    # the hidden bundled activity as if it were the effective pack.
                    choices[event_id] = None
    return choices, unavailable_groups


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
    choices, unavailable = _effective_paths(root, game)
    scanned = 0
    previous = None
    next_cursor = None
    for event_id, path in sorted(choices.items()):
        if event_id <= after:
            continue
        if len(rows) == limit or scanned == _SCAN_LIMIT:
            next_cursor = previous
            break
        scanned += 1
        previous = event_id
        if path is None:
            unavailable += 1
            continue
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
