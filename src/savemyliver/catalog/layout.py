"""Resolve runtime data and read-only resources for source and installed launches."""

import os
from pathlib import Path

from savemyliver.knowledge.evidence import identifier
from savemyliver.knowledge.storage import safe_path


def _environment_path(key: str) -> Path | None:
    value = os.environ.get(key)
    if not value:
        return None
    path = Path(value)
    if not path.is_absolute():
        raise ValueError(f"{key} must be an absolute path")
    return path.resolve()


def default_installed_home() -> Path:
    """Choose the per-user data directory without creating or migrating it."""
    if os.name != "nt":
        xdg = os.environ.get("XDG_DATA_HOME")
        if xdg and Path(xdg).is_absolute():
            return Path(xdg) / "SaveMyLiver"
    base = _environment_path("LOCALAPPDATA") or (Path.home() / ".local" / "share")
    return base / "SaveMyLiver"


def resolve_root(root: Path | str | None = None) -> Path:
    """--root > configured data home > installed per-user home > source workspace."""
    home = Path(root).resolve() if root is not None else _environment_path("SAVEMYLIVER_HOME")
    if home is None:
        if not os.environ.get("SAVEMYLIVER_RESOURCE_ROOT"):
            return Path.cwd().resolve()
        home = default_installed_home().resolve()
    if resource_root(home) is not None:
        # Reject junctions into the bundle before dispatching any write-capable command.
        for directory in ("local", "data", "runs", "event_packs"):
            safe_path(home, directory)
    return home


def resource_root(home: Path) -> Path | None:
    """Only the installed launcher configures resources. Never search cwd or Git."""
    resources = _environment_path("SAVEMYLIVER_RESOURCE_ROOT")
    if resources is None:
        return None
    if not resources.is_dir():
        raise FileNotFoundError(f"SAVEMYLIVER_RESOURCE_ROOT directory not found: {resources}")
    home = Path(home).resolve()
    if home.is_relative_to(resources) or resources.is_relative_to(home):
        raise ValueError("SAVEMYLIVER_RESOURCE_ROOT and the writable home must not overlap")
    return resources


def catalog_roots(home: Path) -> tuple[Path, ...]:
    """Whole packages, never individual executable files, shadow bundled packages."""
    resources = resource_root(home)
    return (home, resources) if resources else (home,)


def event_pack_dir(home: Path, game: str, slug: str) -> Path:
    parts = ("event_packs", identifier(game), identifier(slug))
    for base in catalog_roots(home):
        if safe_path(base, *parts, "event.yaml").is_file():
            return safe_path(base, *parts)
    return safe_path(home, *parts)


def resolve_pack_path(home: Path, path: Path) -> Path:
    """Map a logical event_packs/game/slug path without widening absolute path access."""
    if len(path.parts) == 3 and path.parts[0] == "event_packs" and resource_root(home):
        return event_pack_dir(home, *path.parts[1:])
    return home / path


def pack_for_event(home: Path, event_id: str, *, writable: bool = False) -> Path:
    if "." not in event_id:
        raise ValueError("event_id must look like '<game>.<slug>'")
    game, slug = event_id.split(".", 1)
    if writable and resource_root(home):
        # Never mutate either bundled resources or a separately installed pack's digest.
        return safe_path(home, "local", "drafts", identifier(game), identifier(slug))
    return event_pack_dir(home, game, slug)


def event_pack_dirs(home: Path, *, directory: str = "event_packs") -> list[Path]:
    """List effective packages deterministically, checking links before traversal."""
    found: dict[Path, Path] = {}
    for base in catalog_roots(home):
        packs = safe_path(base, directory)
        if not packs.is_dir():
            continue
        for game in packs.iterdir():
            if not safe_path(packs, game.name).is_dir():
                continue
            for package in game.iterdir():
                manifest = safe_path(game, package.name, "event.yaml")
                if manifest.is_file():
                    found.setdefault(package.relative_to(packs), package)
    return [found[key] for key in sorted(found)]
