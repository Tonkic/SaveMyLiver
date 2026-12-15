"""Offline event inspection; readiness is neither delivery audit nor live verification."""

from pathlib import Path
from typing import Any

from savemyliver.catalog.distribution import ensure_execution_trusted
from savemyliver.catalog.layout import catalog_roots, resource_root
from savemyliver.catalog.manifest import is_redirect, load_package, validate_graph_file
from savemyliver.catalog.preflight import graph_entry_path
from savemyliver.knowledge.evidence import identifier
from savemyliver.knowledge.reflections import retrieve_reflections
from savemyliver.orchestration.graph_runner import event_package_dir, prepare_graph

MAX_GAME_INDEX_BYTES = 4096
CONTEXT_REFLECTIONS_MAX_CHARS = 3600


def _read_game_index(root: Path, game: str) -> tuple[str | None, str | None]:
    for base in catalog_roots(root):
        path, text = _game_index_at(base, game)
        if path:
            return path, text
    return None, None


def _game_index_at(root: Path, game: str) -> tuple[str | None, str | None]:
    game_packs_dir = root / "game_packs"
    game_dir = game_packs_dir / identifier(game)
    idx_path = game_dir / "index.md"
    if (
        not idx_path.is_file()
        or is_redirect(game_packs_dir)
        or is_redirect(game_dir)
        or is_redirect(idx_path)
    ):
        return None, None
    resolved = idx_path.resolve()
    if not resolved.is_relative_to(root.resolve()):
        return None, None
    with resolved.open("rb") as fh:
        raw = fh.read(MAX_GAME_INDEX_BYTES + 1)
    if len(raw) > MAX_GAME_INDEX_BYTES:
        text = raw[:MAX_GAME_INDEX_BYTES].decode("utf-8", errors="ignore").rstrip() + "\n... [truncated]"
    else:
        text = raw.decode("utf-8", errors="replace").strip()
    if not text:
        return None, None
    return f"game_packs/{game}/index.md", text


def inspect_event(root: Path, event_id: str):
    pkg = event_package_dir(root, event_id)
    manifest, digest = load_package(pkg)
    if manifest.id != event_id:
        raise ValueError("manifest id does not match event_id")
    relative = graph_entry_path(pkg, manifest)
    plan = None
    if not relative:
        readiness = {"ready": False, "reason": "no_graph"}
    else:
        try:
            ensure_execution_trusted(root, event_id, pkg, digest)
            plan = prepare_graph(root, event_id, relative, manifest=manifest)
        except (ValueError, OSError, RuntimeError, SyntaxError, KeyError, TypeError) as exc:
            readiness = {"ready": False, "reason": str(exc)}
        else:
            readiness = {"ready": True, "local_templates": sorted(
                name for name in plan.matchers if not (pkg / "templates" / f"{name}.png").is_file()
            )}
    return manifest, digest, plan, readiness


def event_details(root: Path, event_id: str, query: str, node: str, detail: str) -> dict[str, Any]:
    if detail not in ("summary", "normal", "full"):
        raise ValueError("detail must be summary, normal or full")
    manifest, digest, plan, readiness = inspect_event(root, event_id)
    brief = {"event_id": event_id, "name": manifest.name, "status": manifest.status, "readiness": readiness}
    if detail == "summary":
        return brief
    pkg = event_package_dir(root, event_id)
    graph_summary: dict[str, Any] | None = None
    relative = graph_entry_path(pkg, manifest)
    if relative:
        graph = plan.graph if plan else validate_graph_file(pkg, relative)
        graph_summary = {
            "entry": graph.entry,
            "candidates_always": graph.candidates_always,
            **({"max_unchanged_actions": graph.max_unchanged_actions} if graph.max_unchanged_actions > 0 else {}),
            "nodes": {
                k: {"template": v.match.template, "action": v.action.kind, "next": v.next, "terminal": v.terminal}
                for k, v in graph.nodes.items()
            },
        }
    if detail == "normal":
        return {**brief, "graph": graph_summary, "reflections": retrieve_reflections(
            root, event_id, query=query, node=node, limit=2, max_chars=900,
        )}
    tpl_dir = pkg / "templates"
    pack_templates = sorted(p.stem for p in tpl_dir.glob("*.png")) if tpl_dir.is_dir() else []
    game_index_path, game_index = _read_game_index(root, manifest.game)
    response: dict[str, Any] = {
        "event_id": event_id,
        "digest": digest,
        "readiness": readiness,
        "manifest": manifest.model_dump(),
        "graph": graph_summary,
        "pack_templates": pack_templates,
        "reflections": retrieve_reflections(
            root,
            event_id,
            query=query,
            node=node,
            limit=8,
            max_chars=CONTEXT_REFLECTIONS_MAX_CHARS,
        ),
    }
    if game_index_path and game_index:
        response["game_index_path"] = game_index_path
        response["game_index"] = game_index
        if resource_root(root):
            response["game_index_note"] = "仅供参考，通道、路径与脚本配置以本机 profile 为准。"
    return response
