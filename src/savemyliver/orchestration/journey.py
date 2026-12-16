"""Agent-guided activity discovery and resumable, non-authorizing review notes."""

import hashlib
import io
import time
from pathlib import Path

from savemyliver.catalog.discovery import discover_events
from savemyliver.catalog.layout import pack_for_event
from savemyliver.catalog.manifest import load_package
from savemyliver.catalog.profile import GAME_CATALOG, load_profile
from savemyliver.catalog.scaffold import scaffold
from savemyliver.knowledge.evidence import atomic_write, identifier, json_bytes
from savemyliver.knowledge.storage import FileLock, read_json, safe_path
from savemyliver.knowledge.ui_templates import mask_uid
from savemyliver.orchestration.event_context import inspect_event


def split_event(event_id):
    game, _, slug = event_id.partition(".")
    if game not in GAME_CATALOG or "_" in slug:
        raise ValueError("expected game.slug")
    return game, identifier(slug)


def create_draft(root, event_id, name):
    game, slug = split_event(event_id)
    if not 1 <= len(name.strip()) <= 160:
        raise ValueError("provide the observed activity name")
    if pack_for_event(root, event_id).exists():
        raise ValueError("existing activity; inspect before editing")
    result = scaffold(root, game, slug, name.strip())
    return {**result, "event_id": event_id, "next": "observe_entry_and_goal",
            "replay_allowed": False}


def plan_activity(root, game, query, event_id, version, after):
    if not event_id:
        found = discover_events(root, game=game, query=query, after=after)
        if len(found["entries"]) != 1 or found["next_cursor"] or found["unavailable"] or not query.strip():
            return {**found, "next": ("select_event" if found["entries"] or found["next_cursor"]
                                       else "repair_catalog" if found["unavailable"]
                                       else "observe_then_draft"), "live_availability": "unknown"}
        event_id = found["entries"][0]["event_id"]
    gid, _ = split_event(event_id)
    if game and gid != game:
        raise ValueError("wrong game for activity")
    manifest, digest, graph, readiness = inspect_event(root, event_id)
    required = manifest.compatibility.game_version
    if not graph:
        step = "explore" if readiness.get("reason") == "no_graph" else "review_pack"
    elif not version or required == "unknown" or version != required:
        step = "verify_version" if not version else "review_version"
    else:
        step = "verify_live_entry"
    return {"event_id": event_id, "name": manifest.name, "digest": digest,
            "readiness": readiness, "required_version": required,
            "resolution": manifest.compatibility.resolution,
            "entry": graph.graph.entry if graph else None,
            "graph_goal": manifest.verification.required_scene, "next": step,
            "live_availability": "unknown", "replay_allowed": False,
            "progress": progress(root, event_id, version)}


def context(root, event_id, version):
    game, slug = split_event(event_id)
    manifest, digest = load_package(pack_for_event(root, event_id))
    if manifest.id != event_id:
        raise ValueError("mismatched package")
    profile = load_profile(root)
    entry = profile.games.get(game) if profile else None
    cid = entry.channel_id if entry and entry.enabled else ""
    scope = {"event_id": event_id, "digest": digest, "channel_id": cid,
             "version": version, "resolution": manifest.compatibility.resolution}
    return safe_path(root, "runs", "activity-progress", game, slug), scope


def progress(root, event_id, version):
    folder, scope = context(root, event_id, version)
    path = safe_path(folder, "progress.json")
    if not path.is_file():
        return {"state": "new"}
    saved = read_json(path)
    if not version or saved["scope"] != scope:
        return {"state": "needs_review", "reason": "verify_version_channel_and_package"}
    return {"state": "historical_only", "checkpoints": saved["checkpoints"],
            "next": "reobserve_before_continuing", "replay_allowed": False}


def checkpoint(root: Path, event_id, version, step, note, obs, epoch, ttl):
    """Record the reviewing Agent's assessment, never a verified or replayable outcome."""
    if step not in ("entry", "stage", "settlement", "rewards", "blocked"):
        raise ValueError("expected entry, stage, settlement, rewards or blocked")
    if not note.strip() or len(note) > 500 or not version.strip() or version == "unknown" or len(version) > 64:
        raise ValueError("record observed game version and a short review without personal details")
    folder, scope = context(root, event_id, version)
    if (obs.backend != "yomori" or not scope["channel_id"] or obs.target_id != scope["channel_id"]
            or obs.window_id != "yomori:" + obs.target_id or obs.requested_xywh is not None
            or list(obs.full_size) != scope["resolution"] or obs.source.get("event_id") not in (None, event_id)
            or not obs.yomori_queue_idle_at_capture or epoch < 0 or obs.yomori_queue_epoch != epoch
            or not 0 <= time.monotonic() - obs.captured_monotonic <= ttl):
        raise ValueError("need a fresh full live observation on the exact bound channel")
    pixels = io.BytesIO()
    mask_uid(obs.image).save(pixels, format="PNG")
    raw = pixels.getvalue()
    digest = hashlib.sha256(raw).hexdigest()
    with FileLock(safe_path(folder, ".locks"), "progress"):
        path = safe_path(folder, "progress.json")
        saved = read_json(path) if path.exists() else {"scope": scope, "checkpoints": []}
        if scope != saved["scope"] or step == "entry":
            if step != "entry":
                raise ValueError("changed activity context: observe and record entry first")
            saved = {"scope": scope, "checkpoints": []}
        history = saved["checkpoints"]
        if not history and step != "entry":
            raise ValueError("record the activity entry first")
        if step == "rewards" and (not any(c["step"] == "settlement" for c in history)
                                  or history[-1]["step"] not in ("settlement", "rewards")
                                  or history[-1]["evidence"] == digest):
            raise ValueError("review settlement then a distinct reward overview")
        atomic_write(safe_path(folder, digest + ".png"), raw)
        history.append({"step": step, "note": note.strip(), "evidence": digest, "at": time.time()})
        saved["checkpoints"] = history[-50:]
        atomic_write(path, json_bytes(saved))
    return {"state": "agent_review_recorded", "step": step, "evidence": digest,
            "replay_allowed": False, "verified": False}
