"""Distilled reflection log and ranked retrieval for SaveMyLiver event packs."""

from __future__ import annotations

import json
import re
import uuid
from pathlib import Path
from typing import Any

from savemyliver.catalog.layout import pack_for_event
from savemyliver.knowledge.evidence import atomic_write, store_lock, utc_now
from savemyliver.knowledge.storage import safe_path

_KIND_WEIGHT = {
    "invariant": 1.6,
    "rule": 1.5,
    "template_fix": 1.45,
    "strategy": 1.35,
    "edge_case": 1.3,
    "popup": 1.25,
    "note": 1.0,
}
ALLOWED_REFLECTION_KINDS = frozenset(_KIND_WEIGHT)
_TOKEN_RE = re.compile(r"[a-z0-9_]+|[\u4e00-\u9fff]", re.IGNORECASE)
MAX_REFLECTIONS_BYTES = 4 * 1024 * 1024


def _tokens(text: str) -> set[str]:
    return {t.lower() for t in _TOKEN_RE.findall(text)}


def reflections_path(project: Path, event_id: str) -> Path:
    draft = pack_for_event(project, event_id, writable=True)
    return safe_path(draft, "references", "reflections.jsonl")


def _parse_jsonl(raw: str, *, strict: bool = False) -> list[dict[str, Any]]:
    rows: list[dict[str, Any]] = []
    # Split strictly on JSONL '\n' (not str.splitlines()) so valid U+2028/U+2029 inside JSON strings stay intact.
    for lineno, line in enumerate(raw.split("\n"), start=1):
        text = line.rstrip("\r").strip()
        if not text:
            continue
        try:
            parsed = json.loads(text)
        except json.JSONDecodeError as exc:
            if strict:
                raise ValueError(f"malformed JSON in reflections.jsonl line {lineno}") from exc
            continue
        if not isinstance(parsed, dict):
            if strict:
                raise ValueError(f"expected JSON object in reflections.jsonl line {lineno}")
            continue
        rows.append(parsed)
    return rows


def load_reflections_from_path(path: Path, *, strict: bool = False) -> list[dict[str, Any]]:
    if not path.is_file():
        return []
    if path.stat().st_size > MAX_REFLECTIONS_BYTES:
        if strict:
            raise ValueError("reflections.jsonl size limit exceeded")
        return []
    return _parse_jsonl(path.read_text("utf-8", errors="replace"), strict=strict)


def load_reflections(project: Path, event_id: str, *, strict: bool = False) -> list[dict[str, Any]]:
    package = pack_for_event(project, event_id)
    bundled = safe_path(package, "references", "reflections.jsonl")
    draft = reflections_path(project, event_id)
    rows = load_reflections_from_path(bundled, strict=strict)
    if draft != bundled:
        rows.extend(load_reflections_from_path(draft, strict=strict))
    return rows


def _parse_supersede_ids(raw: str) -> list[str]:
    if not raw.strip():
        return []
    seen: list[str] = []
    for part in raw.split(","):
        item = part.strip()
        if item and item not in seen:
            seen.append(item)
    if not seen:
        raise ValueError("supersedes_id contains no valid reflection IDs")
    return seen


def validate_reflection_write(
    project: Path,
    event_id: str,
    title: str,
    reflection: str,
    *,
    kind: str = "edge_case",
    supersedes_id: str = "",
) -> None:
    """Pre-validate reflection inputs before writing side-effect artifacts such as fixtures."""
    if not title.strip() or not reflection.strip():
        raise ValueError("title and reflection must be non-empty")
    clean_kind = kind.strip() or "edge_case"
    if clean_kind not in _KIND_WEIGHT:
        allowed = ", ".join(sorted(_KIND_WEIGHT))
        raise ValueError(f"unsupported reflection kind {clean_kind!r} (allowed: {allowed})")
    path = reflections_path(project, event_id)
    if not (pack_for_event(project, event_id) / "event.yaml").is_file():
        raise FileNotFoundError(f"event package manifest not found for {event_id!r}; create the event pack first")
    existing = path.read_text("utf-8") if path.is_file() else ""
    if len(existing.encode("utf-8")) > MAX_REFLECTIONS_BYTES:
        raise ValueError("reflections.jsonl size limit exceeded")
    target_ids = _parse_supersede_ids(supersedes_id)
    if target_ids:
        rows = _parse_jsonl(existing, strict=True)
        existing_ids = {str(item.get("id", "")) for item in rows if item.get("id")}
        missing = [tid for tid in target_ids if tid not in existing_ids]
        if missing:
            raise ValueError(f"reflection id(s) not found to supersede: {', '.join(missing)}")


def record_reflection(
    project: Path,
    event_id: str,
    title: str,
    reflection: str,
    *,
    kind: str = "edge_case",
    node: str = "",
    fixture: str = "",
    supersedes_id: str = "",
    deduplicate: bool = True,
) -> dict[str, Any]:
    clean_title = title.strip()
    clean_body = reflection.strip()
    if not clean_title or not clean_body:
        raise ValueError("title and reflection must be non-empty")
    clean_kind = kind.strip() or "edge_case"
    if clean_kind not in _KIND_WEIGHT:
        allowed = ", ".join(sorted(_KIND_WEIGHT))
        raise ValueError(f"unsupported reflection kind {clean_kind!r} (allowed: {allowed})")
    clean_node = node.strip()
    clean_fixture = fixture.strip()
    target_ids = _parse_supersede_ids(supersedes_id)

    path = reflections_path(project, event_id)
    if not (pack_for_event(project, event_id) / "event.yaml").is_file():
        raise FileNotFoundError(f"event package manifest not found for {event_id!r}; create the event pack first")
    path.parent.mkdir(parents=True, exist_ok=True)

    lock_root = safe_path(Path(project), "runs")
    lock_root.mkdir(parents=True, exist_ok=True)
    with store_lock(lock_root, f"reflections:{event_id}"):
        existing = path.read_text("utf-8") if path.is_file() else ""
        if len(existing.encode("utf-8")) > MAX_REFLECTIONS_BYTES:
            raise ValueError("reflections.jsonl size limit exceeded")

        if target_ids:
            rows = _parse_jsonl(existing, strict=True)
            existing_by_id = {str(item.get("id", "")): item for item in rows if item.get("id")}
            missing = [tid for tid in target_ids if tid not in existing_by_id]
            if missing:
                raise ValueError(f"reflection id(s) not found to supersede: {', '.join(missing)}")
            replaced = [existing_by_id[tid] for tid in target_ids]
            inherited_fixtures = {str(item.get("fixture", "")).strip() for item in replaced if item.get("fixture")}
            if not clean_fixture and len(inherited_fixtures) == 1:
                clean_fixture = next(iter(inherited_fixtures))
            target_set = set(target_ids)
            kept = [item for item in rows if str(item.get("id", "")) not in target_set]
            entry: dict[str, Any] = {
                "id": uuid.uuid4().hex[:12],
                "created_at": utc_now(),
                "kind": clean_kind,
                "node": clean_node,
                "title": clean_title,
                "reflection": clean_body,
                "supersedes": target_ids,
            }
            if clean_fixture:
                entry["fixture"] = clean_fixture
            kept.append(entry)
            payload = "".join(json.dumps(item, ensure_ascii=False) + "\n" for item in kept).encode("utf-8")
            if len(payload) > MAX_REFLECTIONS_BYTES:
                raise ValueError("reflections.jsonl size limit exceeded")
            atomic_write(path, payload)
            return entry

        if deduplicate and existing:
            for item in _parse_jsonl(existing, strict=False):
                if (
                    item.get("kind") == clean_kind
                    and item.get("node", "") == clean_node
                    and item.get("title") == clean_title
                    and item.get("reflection") == clean_body
                    and (not clean_fixture or item.get("fixture") == clean_fixture)
                ):
                    return {**item, "deduplicated": True}

        entry = {
            "id": uuid.uuid4().hex[:12],
            "created_at": utc_now(),
            "kind": clean_kind,
            "node": clean_node,
            "title": clean_title,
            "reflection": clean_body,
        }
        if clean_fixture:
            entry["fixture"] = clean_fixture
        prefix = existing if not existing or existing.endswith("\n") else existing + "\n"
        payload = (prefix + json.dumps(entry, ensure_ascii=False) + "\n").encode("utf-8")
        if len(payload) > MAX_REFLECTIONS_BYTES:
            raise ValueError("reflections.jsonl size limit exceeded")
        atomic_write(path, payload)
    return entry


def _shrink_text_field(entry: dict[str, Any], key: str, max_list_chars: int) -> bool:
    """Binary-search longest prefix of entry[key] (+ '...') so json.dumps([entry]) <= max_list_chars."""
    raw = str(entry.get(key, ""))
    if not raw:
        return len(json.dumps([entry], ensure_ascii=False)) <= max_list_chars
    entry[key] = ""
    if len(json.dumps([entry], ensure_ascii=False)) > max_list_chars:
        return False
    lo, hi = 0, len(raw)
    best = ""
    while lo <= hi:
        mid = (lo + hi) // 2
        candidate = (raw[:mid].rstrip() + "...") if mid > 0 else "..."
        entry[key] = candidate
        if len(json.dumps([entry], ensure_ascii=False)) <= max_list_chars:
            best = candidate
            lo = mid + 1
        else:
            hi = mid - 1
    entry[key] = best
    return len(json.dumps([entry], ensure_ascii=False)) <= max_list_chars


def _fit_first_reflection(item: dict[str, Any], max_chars: int) -> dict[str, Any] | None:
    """Truncate a single oversized reflection so json.dumps([entry]) strictly stays <= max_chars."""
    trimmed = dict(item)
    trimmed["truncated"] = True
    if _shrink_text_field(trimmed, "reflection", max_chars):
        return trimmed
    trimmed["reflection"] = ""
    if _shrink_text_field(trimmed, "title", max_chars):
        return trimmed
    return None


def retrieve_reflections(
    project: Path,
    event_id: str,
    *,
    query: str = "",
    node: str = "",
    limit: int = 8,
    max_chars: int = 0,
) -> list[dict[str, Any]]:
    if isinstance(limit, bool) or type(limit) is not int:
        raise ValueError("limit must be an integer")
    if isinstance(max_chars, bool) or type(max_chars) is not int or max_chars < 0 or max_chars == 1:
        raise ValueError("max_chars must be 0 (unlimited) or an integer >= 2")
    if limit <= 0:
        return []
    rows = load_reflections(project, event_id, strict=False)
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
    ranked = [item for _, _, item in scored[:limit]]
    if max_chars <= 0:
        return ranked

    selected: list[dict[str, Any]] = []
    for item in ranked:
        if len(json.dumps([*selected, item], ensure_ascii=False)) <= max_chars:
            selected.append(item)
            continue
        if not selected:
            fitted = _fit_first_reflection(item, max_chars)
            if fitted is not None and len(json.dumps([fitted], ensure_ascii=False)) <= max_chars:
                selected.append(fitted)
    return selected
