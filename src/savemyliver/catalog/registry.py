"""SQLite index. Declaring 'verified' in a YAML file never grants replay permission."""

import json
import sqlite3
from pathlib import Path

import yaml

from savemyliver.catalog.compatibility import rejection_reasons
from savemyliver.catalog.layout import event_pack_dirs, pack_for_event
from savemyliver.catalog.manifest import load_package


class Registry:
    def __init__(self, path: Path, *, home: Path | None = None):
        self.home = home
        path.parent.mkdir(parents=True, exist_ok=True)
        self.db = sqlite3.connect(path)
        self.db.row_factory = sqlite3.Row
        self.db.executescript("""
            CREATE TABLE IF NOT EXISTS events (
                id TEXT PRIMARY KEY, path TEXT NOT NULL UNIQUE, digest TEXT NOT NULL,
                manifest TEXT NOT NULL, status TEXT NOT NULL,
                indexed_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
            );
        """)

    def __enter__(self):
        return self

    def __exit__(self, *_):
        self.db.close()

    def index(self, packs: Path) -> list[dict]:
        # Validate everything before modifying the index; duplicate IDs are errors.
        packages = []
        ids = set()
        for path in event_pack_dirs(packs.parent, directory=packs.name):
            manifest, digest = load_package(path)
            if manifest.id in ids:
                raise ValueError(f"duplicate event id: {manifest.id}")
            ids.add(manifest.id)
            packages.append((path.resolve(), manifest, digest))
        result = []
        with self.db:
            existing = {
                row["id"]: dict(row)
                for row in self.db.execute("SELECT id, path, digest, status FROM events").fetchall()
            }
            # Delete all rows inside the transaction before re-inserting so directory swaps
            # between two indexed packages never collide on the UNIQUE(path) constraint.
            self.db.execute("DELETE FROM events")
            for root, manifest, digest in packages:
                previous = existing.get(manifest.id)
                status = manifest.status
                if status == "verified":
                    status = (
                        "candidate"  # Promotion requires evidence; not yet implemented for live.
                    )
                if previous and (previous["digest"] != digest or previous["status"] == "stale"):
                    status = "stale"
                self.db.execute(
                    """
                    INSERT INTO events(id,path,digest,manifest,status) VALUES(?,?,?,?,?)
                """,
                    (manifest.id, str(root), digest, manifest.model_dump_json(), status),
                )
                result.append({"id": manifest.id, "status": status, "digest": digest})
        return result

    def get(self, event_id: str) -> dict:
        row = self.db.execute("SELECT * FROM events WHERE id=?", (event_id,)).fetchone()
        if row is None:
            raise ValueError(f"event not indexed: {event_id}; run index first")
        data = dict(row)
        if reasons := self._check_current(data):
            data["rejection_reasons"] = reasons
        return data

    def _check_current(self, data):
        try:
            indexed = Path(data["path"])
            effective = pack_for_event(self.home, data["id"]) if self.home is not None else indexed
            if not (effective / "event.yaml").is_file():
                reason = "package_unavailable_or_invalid"
            elif effective.resolve() != indexed:
                reason = "package_location_changed"
            else:
                manifest, digest = load_package(effective)
                if manifest.id == data["id"] and digest == data["digest"]:
                    return []
                reason = "package_changed"
        except (OSError, ValueError, TypeError, yaml.YAMLError):
            reason = "package_unavailable_or_invalid"
        data["status"] = "stale"
        return [reason]

    def search(self, query="", game=None, backend=None, game_version=None, resolution=None):
        results = []
        for row in self.db.execute("SELECT * FROM events ORDER BY id"):
            data = dict(row)
            manifest = json.loads(data.pop("manifest"))
            if game and manifest["game"] != game:
                continue
            if (
                query.casefold()
                not in " ".join([manifest["id"], manifest["name"], manifest["gameplay"]]).casefold()
            ):
                continue
            reasons = self._check_current(data)
            reasons.extend(rejection_reasons(
                manifest, status=data["status"], backend=backend,
                game_version=game_version, resolution=resolution,
            ))
            results.append(
                {
                    **data,
                    "name": manifest["name"],
                    "game": manifest["game"],
                    "replay_allowed": not reasons,
                    "rejection_reasons": reasons,
                }
            )
        return results

    def mark_stale(self, event_id: str):
        row = self.db.execute("SELECT 1 FROM events WHERE id=?", (event_id,)).fetchone()
        if row is None:
            raise ValueError(f"event not indexed: {event_id}; run index first")
        with self.db:
            self.db.execute("UPDATE events SET status='stale' WHERE id=?", (event_id,))
