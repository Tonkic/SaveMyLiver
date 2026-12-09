"""Offline deliverable audit and adversarial regression checks for SaveMyLiver event packs."""

from __future__ import annotations

import ast
import json
from collections import deque
from pathlib import Path, PurePosixPath
from typing import Any

import numpy as np
from PIL import Image

from savemyliver.catalog.manifest import (
    EventManifest,
    GraphSpec,
    is_redirect,
    load_package,
    package_file,
    validate_graph_file,
)
from savemyliver.knowledge.reflections import ALLOWED_REFLECTION_KINDS, load_reflections
from savemyliver.knowledge.ui_templates import (
    _PRIVATE_SOURCE_KEYS,
    _uid_boxes,
    load_matcher,
    overlaps_uid_strip,
    pack_template_path,
    resolve_template_path,
)
from savemyliver.orchestration.graph_runner import event_package_dir

MAX_RECOMMENDED_REFLECTIONS = 25
MAX_RECOMMENDED_REFLECTION_CHARS = 600
UID_MASK_RGB = (24, 24, 28)
MIN_UID_MASK_COVERAGE = 0.95


def resolve_package_dir(root: Path, target: str | Path) -> Path:
    """Resolve an event_id ('<game>.<slug>') or package directory path safely under root."""
    root = Path(root).resolve()
    raw = str(target).strip()
    if not raw:
        raise ValueError("event_id or package path is required")

    if "/" not in raw and "\\" not in raw and "." in raw:
        candidate = event_package_dir(root, raw)
        if candidate.exists() or candidate.is_symlink():
            if is_redirect(candidate):
                raise ValueError(f"linked activity package is not allowed: {target}")
            if candidate.is_dir():
                return candidate

    path = Path(raw)
    raw_path = path if path.is_absolute() else (root / path)
    if (raw_path.exists() or raw_path.is_symlink()) and is_redirect(raw_path):
        raise ValueError(f"linked activity package is not allowed: {target}")
    resolved = raw_path.resolve()
    if not resolved.is_relative_to(root):
        raise ValueError(f"package path escapes repository root: {target}")
    if is_redirect(resolved) or not resolved.is_dir():
        raise FileNotFoundError(f"event package directory not found: {target}")
    return resolved


def _static_check_skill_callable(pkg: Path, spec: str) -> None:
    """Verify 'skills/<module>.py:<fn>' syntax and top-level symbol binding without executing package code."""
    if ":" not in spec:
        raise ValueError("skill action requires 'skills/<module>.py:<function>'")
    mod_rel, func_name = spec.split(":", 1)
    mod_rel = mod_rel.strip()
    func_name = func_name.strip()
    posix = PurePosixPath(mod_rel)
    if (
        "\\" in mod_rel
        or posix.is_absolute()
        or ".." in posix.parts
        or len(posix.parts) < 2
        or posix.parts[0] != "skills"
        or posix.suffix != ".py"
        or not func_name
    ):
        raise ValueError("skill module must reside under 'skills/<module>.py'")
    script_path = package_file(pkg, mod_rel)
    if is_redirect(script_path):
        raise ValueError(f"linked skill file is not allowed: {mod_rel}")
    tree = ast.parse(script_path.read_text("utf-8"), filename=mod_rel)
    defined: set[str] = set()
    for stmt in tree.body:
        if isinstance(stmt, (ast.FunctionDef, ast.AsyncFunctionDef, ast.ClassDef)):
            defined.add(stmt.name)
        elif isinstance(stmt, ast.Assign):
            for tgt in stmt.targets:
                if isinstance(tgt, ast.Name):
                    defined.add(tgt.id)
        elif isinstance(stmt, ast.AnnAssign) and isinstance(stmt.target, ast.Name):
            defined.add(stmt.target.id)
        elif isinstance(stmt, (ast.Import, ast.ImportFrom)):
            for alias in stmt.names:
                defined.add(alias.asname or alias.name.split(".", 1)[0])
    if func_name not in defined:
        raise ValueError(f"skill callable '{func_name}' not defined at top level in {mod_rel}")


def _check_entry(name: str, status: str, summary: str, details: dict[str, Any] | None = None) -> dict[str, Any]:
    item: dict[str, Any] = {"name": name, "status": status, "summary": summary}
    if details:
        item["details"] = details
    return item


def _graph_entry_path(pkg: Path, manifest: EventManifest) -> str | None:
    for entry in manifest.entrypoints.values():
        if entry.type == "graph":
            return entry.path
    if (pkg / "graph.yaml").is_file():
        return "graph.yaml"
    return None


def _audit_graph_structure(
    root: Path,
    pkg: Path,
    manifest: EventManifest,
    graph_rel: str,
) -> tuple[dict[str, Any], GraphSpec | None, dict[str, Any]]:
    graph = validate_graph_file(pkg, graph_rel)
    expected_w, expected_h = manifest.compatibility.resolution

    # BFS reachability from entry + candidates_always.
    seeds = [graph.entry, *graph.candidates_always]
    visited: set[str] = set()
    queue: deque[str] = deque(seeds)
    while queue:
        cur = queue.popleft()
        if cur in visited:
            continue
        visited.add(cur)
        for nxt in graph.nodes[cur].next:
            if nxt not in visited:
                queue.append(nxt)

    unreachable = sorted(set(graph.nodes) - visited)
    reachable_terminals = sorted(n for n in visited if graph.nodes[n].terminal)

    out_of_bounds: list[dict[str, Any]] = []
    skill_errors: list[dict[str, str]] = []
    missing_templates: list[str] = []
    unbundled_templates: list[str] = []
    loaded_matchers: dict[str, Any] = {}

    has_pack_templates = (pkg / "templates").is_dir() and any((pkg / "templates").glob("*.png"))

    for node_name, node in graph.nodes.items():
        x, y, w, h = node.match.search_xywh
        if x + w > expected_w or y + h > expected_h:
            out_of_bounds.append({
                "node": node_name,
                "search_xywh": node.match.search_xywh,
                "resolution": [expected_w, expected_h],
            })

        if node.action.kind == "skill":
            try:
                _static_check_skill_callable(pkg, node.action.call)
            except Exception as exc:  # noqa: BLE001
                skill_errors.append({"node": node_name, "call": node.action.call, "error": str(exc)})

        tpl_name = node.match.template
        if tpl_name not in loaded_matchers and tpl_name not in missing_templates:
            in_pack = pack_template_path(root, manifest.id, tpl_name)
            resolved = resolve_template_path(root, manifest.id, tpl_name)
            if not resolved.is_file():
                missing_templates.append(tpl_name)
            else:
                if not in_pack.is_file():
                    unbundled_templates.append(tpl_name)
                try:
                    loaded_matchers[tpl_name] = load_matcher(root, manifest.id, tpl_name)
                except Exception as exc:  # noqa: BLE001
                    skill_errors.append({"node": node_name, "template": tpl_name, "error": str(exc)})

    failures: list[str] = []
    warnings: list[str] = []
    if out_of_bounds:
        failures.append(f"{len(out_of_bounds)} node search_xywh exceed compatibility resolution")
    if skill_errors:
        failures.append(f"{len(skill_errors)} skill/template loader errors")
    if missing_templates:
        if manifest.status == "draft" and not has_pack_templates:
            warnings.append(f"draft scaffold missing {len(missing_templates)} placeholder templates")
        else:
            failures.append(f"missing {len(missing_templates)} graph templates: {', '.join(missing_templates)}")
    if not reachable_terminals:
        if manifest.status == "draft":
            warnings.append("no reachable terminal node in draft graph")
        else:
            failures.append("no reachable terminal node in graph")
    if unreachable:
        if manifest.status == "draft":
            warnings.append(f"unreachable nodes: {', '.join(unreachable)}")
        else:
            failures.append(f"unreachable nodes: {', '.join(unreachable)}")
    if unbundled_templates:
        warnings.append(f"templates resolved outside pack: {', '.join(unbundled_templates)}")

    details: dict[str, Any] = {
        "nodes": len(graph.nodes),
        "reachable_terminals": reachable_terminals,
        "unreachable": unreachable,
        "out_of_bounds": out_of_bounds,
        "missing_templates": missing_templates,
        "unbundled_templates": unbundled_templates,
        "errors": skill_errors,
    }
    if failures:
        return _check_entry("graph_structure", "FAIL", "; ".join(failures), details), graph, loaded_matchers
    if warnings:
        return _check_entry("graph_structure", "WARN", "; ".join(warnings), details), graph, loaded_matchers
    return _check_entry(
        "graph_structure",
        "PASS",
        f"{len(graph.nodes)} nodes reachable; {len(reachable_terminals)} terminal(s); all skills & templates valid",
        details,
    ), graph, loaded_matchers


def _audit_template_assets(root: Path, pkg: Path, manifest: EventManifest) -> dict[str, Any]:
    tpl_dir = pkg / "templates"
    pngs = sorted(tpl_dir.glob("*.png")) if tpl_dir.is_dir() else []
    if not pngs:
        return _check_entry("template_assets", "SKIP", "no bundled PNG templates under templates/")

    expected_res = list(manifest.compatibility.resolution)
    failures: list[dict[str, Any]] = []
    privacy_warnings: list[dict[str, Any]] = []

    for png in pngs:
        if is_redirect(png):
            failures.append({"template": png.name, "error": "symlink/redirect not allowed"})
            continue
        try:
            load_matcher(root, manifest.id, png.stem)
            with Image.open(png) as img:
                meta = json.loads(img.info["savemyliver"])
        except Exception as exc:  # noqa: BLE001
            failures.append({"template": png.name, "error": str(exc)})
            continue

        if meta.get("size") != expected_res:
            failures.append({
                "template": png.name,
                "error": f"template resolution {meta.get('size')} != manifest {expected_res}",
            })
        src = meta.get("source")
        if isinstance(src, dict):
            leaked = sorted(set(src) & _PRIVATE_SOURCE_KEYS)
            if leaked:
                failures.append({"template": png.name, "error": f"private source metadata leaked: {', '.join(leaked)}"})
        if overlaps_uid_strip(tuple(meta["size"]), meta["xywh"]):
            privacy_warnings.append({
                "template": png.name,
                "xywh": meta["xywh"],
                "warning": "crop intersects standard UID/version corner strip; inspect manually",
            })

    details = {"count": len(pngs), "failures": failures, "privacy_warnings": privacy_warnings}
    if failures:
        return _check_entry("template_assets", "FAIL", f"{len(failures)}/{len(pngs)} templates failed integrity/privacy checks", details)
    if privacy_warnings:
        return _check_entry(
            "template_assets",
            "WARN",
            f"{len(pngs)} templates valid; {len(privacy_warnings)} intersect standard UID strip (review manually)",
            details,
        )
    return _check_entry("template_assets", "PASS", f"all {len(pngs)} bundled templates passed hash, size, and privacy checks", details)


def _uid_mask_ratios(arr: np.ndarray) -> list[float]:
    h, w = arr.shape[:2]
    ratios: list[float] = []
    for bx1, by1, bx2, by2 in _uid_boxes((w, h)):
        patch = arr[by1:by2, bx1:bx2]
        if patch.size == 0:
            ratios.append(1.0)
            continue
        masked = (
            (patch[:, :, 0] == UID_MASK_RGB[0])
            & (patch[:, :, 1] == UID_MASK_RGB[1])
            & (patch[:, :, 2] == UID_MASK_RGB[2])
        )
        ratios.append(round(float(masked.mean()), 4))
    return ratios


def _audit_fixtures(
    pkg: Path,
    manifest: EventManifest,
    graph: GraphSpec | None,
    matchers: dict[str, Any],
) -> dict[str, Any]:
    fx_dir = pkg / "fixtures"
    fixtures = sorted(fx_dir.glob("*.png")) if fx_dir.is_dir() else []
    if not fixtures:
        return _check_entry("fixture_regression", "SKIP", "no regression fixtures under fixtures/")

    expected_size = tuple(manifest.compatibility.resolution)
    failures: list[dict[str, Any]] = []
    warnings: list[dict[str, Any]] = []
    fixture_hits: dict[str, list[dict[str, Any]]] = {}

    for fx in fixtures:
        if is_redirect(fx):
            failures.append({"fixture": fx.name, "error": "symlink/redirect not allowed"})
            continue
        try:
            with Image.open(fx) as im:
                if im.format != "PNG":
                    raise ValueError("not a PNG image")
                rgb = im.convert("RGB")
        except Exception as exc:  # noqa: BLE001
            failures.append({"fixture": fx.name, "error": str(exc)})
            continue

        if rgb.size != expected_size:
            failures.append({"fixture": fx.name, "error": f"size {list(rgb.size)} != manifest {list(expected_size)}"})
            continue

        arr = np.asarray(rgb, dtype=np.uint8)
        ratios = _uid_mask_ratios(arr)
        if any(r < MIN_UID_MASK_COVERAGE for r in ratios):
            warnings.append({
                "fixture": fx.name,
                "uid_mask_ratios": ratios,
                "warning": "bottom UID/version strip not fully masked with mask_uid()",
            })

        hits: list[dict[str, Any]] = []
        if graph is not None:
            for node_name, node in graph.nodes.items():
                matcher = matchers.get(node.match.template)
                if matcher is None:
                    continue
                try:
                    res = matcher(arr, node.match.search_xywh, node.match.threshold)
                except ValueError as exc:
                    failures.append({
                        "fixture": fx.name,
                        "node": node_name,
                        "template": node.match.template,
                        "error": str(exc),
                    })
                    continue
                if res["status"] == "ambiguous":
                    failures.append({
                        "fixture": fx.name,
                        "node": node_name,
                        "template": node.match.template,
                        "error": f"ambiguous match (score={round(float(res.get('score', 0.0)), 4)})",
                    })
                elif res["status"] == "unique":
                    hits.append({
                        "node": node_name,
                        "score": round(float(res["score"]), 4),
                    })
        fixture_hits[fx.name] = hits

    details = {
        "fixtures_checked": len(fixtures),
        "fixture_hits": fixture_hits,
        "failures": failures,
        "warnings": warnings,
    }
    if failures:
        return _check_entry("fixture_regression", "FAIL", f"{len(failures)} fixture regression failure(s)", details)
    if warnings:
        return _check_entry(
            "fixture_regression",
            "WARN",
            f"{len(fixtures)} fixtures matched cleanly; {len(warnings)} have incomplete UID corner masking",
            details,
        )
    return _check_entry(
        "fixture_regression",
        "PASS",
        f"{len(fixtures)} fixtures verified: UID-masked, resolution-exact, zero ambiguous template matches",
        details,
    )


def _audit_adversarial_probes(
    manifest: EventManifest,
    graph: GraphSpec | None,
    matchers: dict[str, Any],
) -> dict[str, Any]:
    if graph is None or not matchers:
        return _check_entry("adversarial_probes", "SKIP", "no loaded graph templates to probe")

    w, h = manifest.compatibility.resolution
    black = np.zeros((h, w, 3), dtype=np.uint8)
    white = np.full((h, w, 3), 245, dtype=np.uint8)
    wrong_res = np.zeros((h + 16, w + 16, 3), dtype=np.uint8)

    failures: list[dict[str, Any]] = []
    probes_run = 0

    for node_name, node in graph.nodes.items():
        matcher = matchers.get(node.match.template)
        if matcher is None:
            continue
        for label, frame in (("solid_black", black), ("solid_white", white)):
            probes_run += 1
            try:
                hit = matcher(frame, node.match.search_xywh, node.match.threshold)
            except ValueError as exc:
                failures.append({
                    "probe": label,
                    "node": node_name,
                    "template": node.match.template,
                    "error": str(exc),
                })
                continue
            if hit["status"] != "not_found":
                failures.append({
                    "probe": label,
                    "node": node_name,
                    "template": node.match.template,
                    "status": hit["status"],
                    "score": round(float(hit.get("score", 0.0)), 4),
                })

    first_node = next((n for n in graph.nodes.values() if n.match.template in matchers), None)
    if first_node is not None:
        probes_run += 1
        try:
            res = matchers[first_node.match.template](wrong_res, first_node.match.search_xywh, first_node.match.threshold)
        except ValueError as exc:
            failures.append({
                "probe": "incompatible_resolution",
                "template": first_node.match.template,
                "error": str(exc),
            })
        else:
            if res["status"] != "incompatible_resolution":
                failures.append({
                    "probe": "incompatible_resolution",
                    "template": first_node.match.template,
                    "status": res["status"],
                })

    details = {"probes_run": probes_run, "failures": failures}
    if failures:
        return _check_entry("adversarial_probes", "FAIL", f"{len(failures)} adversarial probe failure(s)", details)
    return _check_entry("adversarial_probes", "PASS", f"{probes_run} adversarial probes passed (zero false positives)", details)


def _audit_reflections(root: Path, pkg: Path, manifest: EventManifest) -> dict[str, Any]:
    ref_path = pkg / "references" / "reflections.jsonl"
    if not ref_path.is_file():
        return _check_entry("reflections_hygiene", "PASS", "no reflections.jsonl yet")

    try:
        rows = load_reflections(root, manifest.id, strict=True)
    except ValueError as exc:
        return _check_entry("reflections_hygiene", "FAIL", str(exc))

    failures: list[dict[str, Any]] = []
    warnings: list[str] = []
    seen_titles: set[str] = set()
    dup_titles: list[str] = []

    for idx, item in enumerate(rows, start=1):
        kind = str(item.get("kind", "")).strip()
        title = str(item.get("title", "")).strip()
        body = str(item.get("reflection", "")).strip()
        if kind not in ALLOWED_REFLECTION_KINDS:
            failures.append({"line": idx, "error": f"unsupported kind {kind!r}"})
        if not title or not body:
            failures.append({"line": idx, "error": "empty title or reflection"})
        if title:
            norm = title.casefold()
            if norm in seen_titles:
                dup_titles.append(title)
            seen_titles.add(norm)
        if len(body) > MAX_RECOMMENDED_REFLECTION_CHARS:
            warnings.append(f"line {idx} reflection length ({len(body)} chars) exceeds {MAX_RECOMMENDED_REFLECTION_CHARS}; consider distilling")
        fx = str(item.get("fixture", "")).strip()
        if fx:
            try:
                package_file(pkg, fx)
            except ValueError as exc:
                failures.append({"line": idx, "fixture": fx, "error": str(exc)})

    if len(rows) > MAX_RECOMMENDED_REFLECTIONS:
        warnings.append(
            f"{len(rows)} reflection entries exceed recommended cap ({MAX_RECOMMENDED_REFLECTIONS}); "
            "distill via event_reflect(..., supersedes_id=...)"
        )
    if dup_titles:
        warnings.append(f"duplicate reflection titles ({len(dup_titles)}); consider merging with supersedes_id")

    details = {"entries": len(rows), "failures": failures, "warnings": warnings}
    if failures:
        return _check_entry("reflections_hygiene", "FAIL", f"{len(failures)} reflection integrity error(s)", details)
    if warnings:
        return _check_entry("reflections_hygiene", "WARN", "; ".join(warnings), details)
    return _check_entry("reflections_hygiene", "PASS", f"{len(rows)} reflection entries clean and bounded", details)


def audit_package(
    root: Path,
    target: str | Path,
    *,
    run_adversarial: bool = True,
    strict: bool = False,
) -> dict[str, Any]:
    """Run independent offline deliverable audit checks on one event package."""
    root = Path(root).resolve()
    checks: list[dict[str, Any]] = []
    pkg = resolve_package_dir(root, target)

    try:
        manifest, digest = load_package(pkg)
    except Exception as exc:  # noqa: BLE001
        checks.append(_check_entry("manifest_contract", "FAIL", str(exc)))
        return {
            "package": str(pkg.relative_to(root).as_posix()),
            "verdict": "FAIL",
            "success": False,
            "replay_allowed": False,
            "live_verification_required": True,
            "promotion_requirements": ["live_reentry_verification", "bound_package_digest", "human_pr_review"],
            "checks": checks,
        }

    rules_file = pkg / "references" / "rules.md"
    event_packs_root = root / "event_packs"
    contract_errors: list[str] = []
    if pkg.is_relative_to(event_packs_root):
        rel_parts = pkg.relative_to(event_packs_root).parts
        if len(rel_parts) == 2:
            game_dir, slug_dir = rel_parts
            if manifest.id != f"{game_dir}.{slug_dir}" or manifest.game != game_dir:
                contract_errors.append(
                    f"manifest id/game ({manifest.id}/{manifest.game}) does not match path {game_dir}/{slug_dir}"
                )
    if not rules_file.is_file() or is_redirect(rules_file) or not rules_file.read_text("utf-8").strip():
        contract_errors.append("missing or empty references/rules.md")
    if contract_errors:
        checks.append(_check_entry("manifest_contract", "FAIL", "; ".join(contract_errors)))
    else:
        checks.append(_check_entry("manifest_contract", "PASS", f"manifest {manifest.id}@{manifest.version} ({manifest.status}) valid"))

    graph_rel = _graph_entry_path(pkg, manifest)
    graph: GraphSpec | None = None
    matchers: dict[str, Any] = {}
    if graph_rel is not None:
        graph_check, graph, matchers = _audit_graph_structure(root, pkg, manifest, graph_rel)
        checks.append(graph_check)
    else:
        checks.append(_check_entry("graph_structure", "SKIP", "package has no graph.yaml entrypoint"))

    checks.append(_audit_template_assets(root, pkg, manifest))
    checks.append(_audit_fixtures(pkg, manifest, graph, matchers))
    if run_adversarial:
        checks.append(_audit_adversarial_probes(manifest, graph, matchers))
    checks.append(_audit_reflections(root, pkg, manifest))

    statuses = {c["status"] for c in checks}
    if "FAIL" in statuses:
        verdict = "FAIL"
    elif "WARN" in statuses or "SKIP" in statuses:
        verdict = "PARTIAL"
    else:
        verdict = "PASS"

    success = verdict == "PASS" if strict else verdict != "FAIL"
    return {
        "event_id": manifest.id,
        "package": str(pkg.relative_to(root).as_posix()),
        "status": manifest.status,
        "digest": digest,
        "verdict": verdict,
        "success": success,
        "replay_allowed": False,
        "live_verification_required": True,
        "promotion_requirements": [
            "live_reentry_verification",
            "bound_package_digest",
            "human_pr_review",
        ],
        "checks": checks,
    }


def audit_all_packages(
    root: Path,
    *,
    run_adversarial: bool = True,
    strict: bool = False,
) -> dict[str, Any]:
    """Audit all event packages under event_packs/."""
    root = Path(root).resolve()
    event_packs = root / "event_packs"
    if not event_packs.is_dir():
        raise FileNotFoundError("event_packs directory not found")

    reports = [
        audit_package(root, manifest_path.parent, run_adversarial=run_adversarial, strict=strict)
        for manifest_path in sorted(event_packs.glob("*/*/event.yaml"))
    ]
    counts = {"PASS": 0, "PARTIAL": 0, "FAIL": 0}
    for report in reports:
        counts[report["verdict"]] = counts.get(report["verdict"], 0) + 1
    if counts["FAIL"] > 0:
        overall = "FAIL"
    elif counts["PARTIAL"] > 0:
        overall = "PARTIAL"
    else:
        overall = "PASS"
    success = overall == "PASS" if strict else overall != "FAIL"
    return {
        "verdict": overall,
        "success": success,
        "replay_allowed": False,
        "live_verification_required": True,
        "counts": counts,
        "packages": reports,
    }
