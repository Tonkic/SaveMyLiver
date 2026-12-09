"""Generative-Agents-style reflection log and ranked retrieval for SaveMyLiver event packs."""

from __future__ import annotations

import json
import re
import uuid
from pathlib import Path
from typing import Any

from savemyliver.knowledge.evidence import atomic_write, identifier, store_lock, utc_now
from savemyliver.knowledge.storage import safe_path

_KIND_WEIGHT = {"invariant": 1.6, "rule": 1.5, "edge_case": 1.3, "popup": 1.25, "note": 1.0}
_TOKEN_RE = re.compile(r"[a-z0-9_]+|[\u4e00-\u9fff]", re.IGNORECASE)
MAX_REFLECTIONS_BYTES = 4 * 1024 * 1024


def _tokens(text: str) -> set[str]:
    return {t.lower() for t in _TOKEN_RE.findall(text)}


def reflections_path(project: Path, event_id: str) -> Path:
    if "." not in event_id:
        raise ValueError("event_id must look like '<game>.<slug>'")
    game, slug = event_id.split(".", 1)
    return safe_path(Path(project), "event_packs", identifier(game), identifier(slug), "references", "reflections.jsonl")


def record_reflection(
    project: Path,
    event_id: str,
    title: str,
    reflection: str,
    *,
    kind: str = "edge_case",
    node: str = "",
    fixture: str = "",
) -> dict[str, Any]:
    clean_title = title.strip()
    clean_body = reflection.strip()
    if not clean_title or not clean_body:
        raise ValueError("title and reflection must be non-empty")
    clean_kind = kind.strip() or "edge_case"
    if clean_kind not in _KIND_WEIGHT:
        allowed = ", ".join(sorted(_KIND_WEIGHT))
        raise ValueError(f"unsupported reflection kind {clean_kind!r} (allowed: {allowed})")
    path = reflections_path(project, event_id)
    if not (path.parent.parent / "event.yaml").is_file():
        raise FileNotFoundError(f"event package manifest not found for {event_id!r}; create the event pack first")
    path.parent.mkdir(parents=True, exist_ok=True)
    entry: dict[str, Any] = {
        "id": uuid.uuid4().hex[:12],
        "created_at": utc_now(),
        "kind": clean_kind,
        "node": node.strip(),
        "title": clean_title,
        "reflection": clean_body,
    }
    if fixture:
        entry["fixture"] = fixture
    lock_root = safe_path(Path(project), "runs")
    lock_root.mkdir(parents=True, exist_ok=True)
    with store_lock(lock_root, f"reflections:{event_id}"):
        existing = path.read_text("utf-8") if path.is_file() else ""
        if len(existing.encode("utf-8")) > MAX_REFLECTIONS_BYTES:
            raise ValueError("reflections.jsonl size limit exceeded")
        prefix = existing if not existing or existing.endswith("\n") else existing + "\n"
        atomic_write(path, (prefix + json.dumps(entry, ensure_ascii=False) + "\n").encode("utf-8"))
    return entry


def retrieve_reflections(
    project: Path,
    event_id: str,
    *,
    query: str = "",
    node: str = "",
    limit: int = 8,
) -> list[dict[str, Any]]:
    if limit <= 0:
        return []
    path = reflections_path(project, event_id)
    if not path.is_file():
        return []
    if path.stat().st_size > MAX_REFLECTIONS_BYTES:
        return []
    rows: list[dict[str, Any]] = []
    for line in path.read_text("utf-8", errors="replace").splitlines():
        text = line.strip()
        if not text:
            continue
        try:
            parsed = json.loads(text)
        except json.JSONDecodeError:
            continue
        if isinstance(parsed, dict):
            rows.append(parsed)
    if not rows:
        return []

    q_tokens = _tokens(f"{query} {node}")
    n_total = len(rows)
    scored: list[tuple[float, int, dict[str, Any]]] = []
    for idx, item in enumerate(rows):
        importance = _KIND_WEIGHT.get(str(item.get("kind", "")), 1.0)
        recency = 0.5 * ((idx + 1) / n_total)
        relevance = 0.0
        if node and item.get("node") == node:
            relevance += 3.0
        if q_tokens:
            doc_tokens = _tokens(f"{item.get('title', '')} {item.get('reflection', '')} {item.get('node', '')}")
            overlap = len(q_tokens & doc_tokens) / max(1, len(q_tokens))
            relevance += 2.5 * overlap
        scored.append((importance + recency + relevance, idx, item))

    scored.sort(key=lambda t: (t[0], t[1]), reverse=True)
    return [item for _, _, item in scored[:limit]]
