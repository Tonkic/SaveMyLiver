"""Lightweight declarative state-graph + Python micro-skill runner for SaveMyLiver event packs."""

from __future__ import annotations

import ast
import asyncio
import importlib.util
import inspect
import sys
import time
import uuid
from collections.abc import Callable
from dataclasses import dataclass, field
from functools import lru_cache
from pathlib import Path
from typing import Any

import numpy as np
from PIL import Image

from savemyliver.catalog.layout import pack_for_event
from savemyliver.catalog.manifest import (
    ActionSpec,
    EventManifest,
    GraphSpec,
    MatchSpec,
    NodeSpec,
    load_package,
    validate_graph_file,
)
from savemyliver.catalog.preflight import (
    check_skill_symbol,
    node_geometry_errors,
    resolve_skill_script_path,
)
from savemyliver.knowledge.ui_templates import compute_frame_diff, load_matcher

__all__ = [
    "ActionSpec",
    "GraphSpec",
    "HandoffRequired",
    "MatchSpec",
    "NodeSpec",
    "SkillContext",
    "event_package_dir",
    "load_graph",
    "run_event_graph",
]


class HandoffRequired(RuntimeError):
    """Raised by a micro-skill when an unexpected game state requires AI Agent reflection."""


def event_package_dir(project: Path, event_id: str) -> Path:
    return pack_for_event(project, event_id)


def load_graph(project: Path, event_id: str, relative_path: str = "graph.yaml") -> tuple[Path, GraphSpec]:
    pkg = event_package_dir(project, event_id)
    return pkg, validate_graph_file(pkg, relative_path)


def _to_rgb_array(frame: Image.Image) -> np.ndarray:
    rgb = frame if frame.mode == "RGB" else frame.convert("RGB")
    return np.asarray(rgb)


@dataclass
class SkillContext:
    """Ergonomic, fast runtime handle passed to `skills/*.py` micro-skills."""

    project: Path
    event_id: str
    node: str
    frame: Image.Image
    match_box: list[int]
    _capture_fn: Any
    _act_fn: Any
    state: dict[str, Any] = field(default_factory=dict)
    _matcher_cache: dict[str, Any] = field(default_factory=dict, repr=False)
    _frame_rgb: np.ndarray | None = field(default=None, repr=False)

    async def observe(self) -> Image.Image:
        self.frame, _ = await self._capture_fn()
        self._frame_rgb = None
        return self.frame

    def find_template(self, name: str, search_xywh: list[int], threshold: float = 0.92) -> dict[str, Any]:
        matcher = self._matcher_cache.get(name)
        if matcher is None:
            matcher = load_matcher(self.project, self.event_id, name)
            self._matcher_cache[name] = matcher
        if self._frame_rgb is None:
            self._frame_rgb = _to_rgb_array(self.frame)
        return matcher(self._frame_rgb, search_xywh, threshold)

    async def click(self, x: int, y: int, *, button: str = "left", hold_ms: int = 0) -> dict[str, Any]:
        return await self._act_fn("click", x=int(x), y=int(y), button=button, hold_ms=hold_ms)

    async def drag(self, x: int, y: int, end_x: int, end_y: int, *, button: str = "left", hold_ms: int = 180) -> dict[str, Any]:
        return await self._act_fn("drag", x=int(x), y=int(y), end_x=int(end_x), end_y=int(end_y), button=button, hold_ms=hold_ms)

    async def wheel(self, x: int, y: int, delta: int) -> dict[str, Any]:
        return await self._act_fn("wheel", x=int(x), y=int(y), delta=int(delta))

    async def key(self, key: str, *, hold_ms: int = 0) -> dict[str, Any]:
        return await self._act_fn("key", key=key, hold_ms=hold_ms)

    def handoff(self, reason: str) -> None:
        raise HandoffRequired(reason)


def _catches_import_error(handlers: list[ast.ExceptHandler]) -> bool:
    names = {"ImportError", "ModuleNotFoundError", "Exception", "BaseException"}

    def _matches(expr: ast.expr) -> bool:
        if isinstance(expr, ast.Name) and expr.id in names:
            return True
        return isinstance(expr, ast.Attribute) and expr.attr in names

    for handler in handlers:
        if handler.type is None or _matches(handler.type):
            return True
        if isinstance(handler.type, ast.Tuple) and any(_matches(elt) for elt in handler.type.elts):
            return True
    return False


def _is_type_checking_guard(test: ast.expr) -> bool:
    if isinstance(test, ast.Name) and test.id == "TYPE_CHECKING":
        return True
    return isinstance(test, ast.Attribute) and test.attr == "TYPE_CHECKING"


@lru_cache(maxsize=32)
def _skill_requires_cv2(source: str) -> bool:
    """Return True if a skill source unconditionally imports cv2 outside TYPE_CHECKING or ImportError fallbacks."""
    tree = ast.parse(source)

    def _visit(node: ast.AST, guarded: bool) -> bool:
        if isinstance(node, ast.Import):
            if not guarded and any(
                alias.name == "cv2" or alias.name.startswith("cv2.") for alias in node.names
            ):
                return True
            return False
        if isinstance(node, ast.ImportFrom):
            mod = node.module or ""
            if not guarded and node.level == 0 and (mod == "cv2" or mod.startswith("cv2.")):
                return True
            return False
        if isinstance(node, ast.If) and _is_type_checking_guard(node.test):
            return any(_visit(stmt, guarded) for stmt in node.orelse)
        if isinstance(node, ast.Try):
            body_guarded = guarded or _catches_import_error(node.handlers)
            if any(_visit(stmt, body_guarded) for stmt in node.body):
                return True
            for handler in node.handlers:
                if any(_visit(stmt, guarded) for stmt in handler.body):
                    return True
            if any(_visit(stmt, guarded) for stmt in node.orelse):
                return True
            return any(_visit(stmt, guarded) for stmt in node.finalbody)
        return any(_visit(child, guarded) for child in ast.iter_child_nodes(node))

    return _visit(tree, False)


def _check_skill_optional_deps(pkg: Path, graph: GraphSpec, event_id: str) -> None:
    """Fail fast before any live input when a graph's skill requires uninstalled optional OpenCV."""
    if importlib.util.find_spec("cv2") is not None:
        return
    checked: set[str] = set()
    for node in graph.nodes.values():
        if node.action.kind != "skill":
            continue
        mod_rel, _func_name, script_path = resolve_skill_script_path(pkg, node.action.call)
        if mod_rel in checked:
            continue
        checked.add(mod_rel)
        if _skill_requires_cv2(script_path.read_text("utf-8")):
            raise RuntimeError(
                f"event pack '{event_id}' skill '{mod_rel}' requires optional OpenCV ('cv2'); "
                "install it with `uv sync --locked --extra vision` before running"
            )


def _load_skill_callable(pkg: Path, spec: str):
    mod_rel, func_name, script_path = resolve_skill_script_path(pkg, spec)
    mod_name = f"savemyliver_skill_{uuid.uuid4().hex[:10]}"
    module_spec = importlib.util.spec_from_file_location(mod_name, script_path)
    if module_spec is None or module_spec.loader is None:
        raise RuntimeError(f"cannot load skill module: {mod_rel}")
    module = importlib.util.module_from_spec(module_spec)
    sys.modules[mod_name] = module
    try:
        # Bundles are read-only. Never consume stale bytecode or create __pycache__
        # beside a reviewed skill (the package digest deliberately excludes it).
        code = compile(script_path.read_bytes(), str(script_path), "exec", dont_inherit=True)
        exec(code, module.__dict__)
    except ModuleNotFoundError as exc:
        sys.modules.pop(mod_name, None)
        missing = exc.name or ""
        if missing == "cv2" or missing.startswith("cv2."):
            raise RuntimeError(
                f"skill '{mod_rel}' requires optional OpenCV ('cv2'); "
                "install it with `uv sync --locked --extra vision` before running"
            ) from exc
        raise
    except BaseException:
        sys.modules.pop(mod_name, None)
        raise
    fn = getattr(module, func_name, None)
    if not callable(fn):
        sys.modules.pop(mod_name, None)
        raise TypeError(f"skill callable '{func_name}' not found in {mod_rel}")
    return fn


def _match_candidates(
    frame_rgb: np.ndarray,
    candidates: list[str],
    graph: GraphSpec,
    template_matchers: dict[str, Any],
) -> tuple[str | None, list[int], list[dict[str, Any]]]:
    diagnostics: list[dict[str, Any]] = []
    for cand in candidates:
        spec = graph.nodes[cand]
        hit = template_matchers[spec.match.template](frame_rgb, spec.match.search_xywh, spec.match.threshold)
        diag: dict[str, Any] = {"node": cand, "template": spec.match.template, "status": hit["status"]}
        if "score" in hit:
            diag["score"] = round(float(hit["score"]), 4)
        diagnostics.append(diag)
        if hit["status"] == "unique":
            return cand, hit["xywh"], diagnostics
    return None, [0, 0, 0, 0], diagnostics


@dataclass(frozen=True)
class GraphPlan:
    package: Path
    graph: GraphSpec
    matchers: dict[str, Any]


def prepare_graph(
    project: Path, event_id: str, relative: str = "graph.yaml", *, manifest: EventManifest | None = None,
) -> GraphPlan:
    pkg, graph = load_graph(project, event_id, relative)
    _check_skill_optional_deps(pkg, graph, event_id)
    for call in dict.fromkeys(n.action.call for n in graph.nodes.values() if n.action.kind == "skill"):
        check_skill_symbol(pkg, call)
    names = dict.fromkeys(n.match.template for n in graph.nodes.values())
    matchers = {name: load_matcher(project, event_id, name) for name in names}
    if manifest is None:
        manifest, _ = load_package(pkg)
    expected = (matchers[graph.nodes[graph.entry].match.template].source_size
                if manifest.status == "draft" else tuple(manifest.compatibility.resolution))
    for node_name, node in graph.nodes.items():
        matcher = matchers[node.match.template]
        if matcher.source_size != expected:
            raise ValueError(f"node '{node_name}': template source resolution {list(matcher.source_size)} "
                             f"does not match the common graph resolution {list(expected)}")
        errors = node_geometry_errors(node, matcher.source_size, matcher.template_size)
        if errors:
            raise ValueError(f"node '{node_name}': {errors[0]}")
    return GraphPlan(pkg, graph, matchers)


async def run_event_graph(
    project: Path,
    event_id: str,
    capture_fn,
    act_fn,
    *,
    start_node: str = "",
    max_steps: int = 0,
    max_actions: int | None = None,
    timeout_seconds: float | None = None,
    max_unchanged_actions: int | None = None,
    plan: GraphPlan | None = None,
    on_step: Callable[[str], None] | None = None,
) -> tuple[dict[str, Any], Image.Image, bytes]:
    if type(max_steps) is not int or max_steps < 0 or max_steps > 500:
        raise ValueError("max_steps must be an integer in [0, 500]")
    if max_actions is not None and (type(max_actions) is not int or max_actions <= 0):
        raise ValueError("max_actions must be a positive integer")
    if timeout_seconds is not None and (isinstance(timeout_seconds, bool) or float(timeout_seconds) <= 0):
        raise ValueError("timeout_seconds must be positive")
    if max_unchanged_actions is not None and (
        type(max_unchanged_actions) is not int or max_unchanged_actions < 0 or max_unchanged_actions > 50
    ):
        raise ValueError("max_unchanged_actions must be an integer in [0, 50]")

    if plan is None:
        plan = await asyncio.to_thread(prepare_graph, project, event_id)
    pkg, graph = plan.package, plan.graph
    if start_node and start_node not in graph.nodes:
        raise ValueError(f"unknown start_node '{start_node}'")
    unchanged_limit = graph.max_unchanged_actions if max_unchanged_actions is None else max_unchanged_actions
    template_matchers = plan.matchers.copy()

    skill_cache: dict[str, Any] = {}
    shared_state: dict[str, Any] = {}
    triggers: dict[str, int] = {}
    history: list[dict[str, Any]] = []
    action_count = 0
    deadline = time.monotonic() + float(timeout_seconds) if timeout_seconds is not None else None

    async def _bounded_act(act: str, **kwargs):
        nonlocal action_count
        if deadline is not None and time.monotonic() >= deadline:
            raise HandoffRequired(f"timeout_seconds ({timeout_seconds}) exceeded")
        if max_actions is not None and action_count >= max_actions:
            raise HandoffRequired(f"max_actions ({max_actions}) reached")
        action_count += 1
        return await act_fn(act, **kwargs)

    current: str | None = None
    forced_next: str | None = start_node or None
    budget = min(max_steps, graph.max_steps) if max_steps else graph.max_steps
    stalls = 0
    steps = 0
    unchanged_streak = 0
    prev_action_rgb: np.ndarray | None = None
    prev_action_focus: list[tuple[int, int]] | None = None
    prev_action_counted = False
    last_img: Image.Image | None = None
    last_png: bytes = b""

    while steps < budget:
        if deadline is not None and time.monotonic() >= deadline:
            if last_img is None:
                last_img, last_png = await capture_fn()
            return (
                {
                    "status": "handoff",
                    "reason": f"timeout_seconds ({timeout_seconds}) exceeded",
                    "event_id": event_id,
                    "stuck_after_node": current,
                    "candidates_checked": [],
                    "steps": steps,
                    "actions": action_count,
                    "history": history[-10:],
                },
                last_img,
                last_png,
            )

        last_img, last_png = await capture_fn()
        if forced_next:
            candidates = [forced_next, *[c for c in graph.candidates_always if c != forced_next]]
        elif current is None:
            candidates = [graph.entry, *[c for c in graph.candidates_always if c != graph.entry]]
        else:
            nxt = graph.nodes[current].next
            candidates = [*nxt, *[c for c in graph.candidates_always if c not in nxt]]

        if not candidates:
            return (
                {
                    "status": "handoff",
                    "reason": "no_candidates_configured",
                    "event_id": event_id,
                    "stuck_after_node": current,
                    "candidates_checked": [],
                    "steps": steps,
                    "actions": action_count,
                    "history": history[-10:],
                },
                last_img,
                last_png,
            )

        frame_rgb = _to_rgb_array(last_img)
        unchanged_handoff_diff: dict[str, Any] | None = None
        if unchanged_limit > 0 and prev_action_rgb is not None:
            diff = await asyncio.to_thread(
                compute_frame_diff,
                prev_action_rgb,
                frame_rgb,
                focus_points=prev_action_focus,
                unchanged_threshold=graph.unchanged_diff_threshold,
            )
            if diff.get("comparable") and diff.get("likely_no_effect"):
                if not prev_action_counted:
                    unchanged_streak += 1
                    prev_action_counted = True
                if unchanged_streak >= unchanged_limit:
                    unchanged_handoff_diff = diff
            else:
                unchanged_streak = 0
                prev_action_rgb = None
                prev_action_focus = None
                prev_action_counted = False

        matched_name, matched_box, diagnostics = await asyncio.to_thread(
            _match_candidates, frame_rgb, candidates, graph, template_matchers,
        )

        if unchanged_handoff_diff is not None:
            is_no_action_terminal = (
                matched_name is not None
                and graph.nodes[matched_name].terminal
                and graph.nodes[matched_name].action.kind == "none"
            )
            if not is_no_action_terminal:
                return (
                    {
                        "status": "handoff",
                        "reason": (
                            f"frame unchanged after {unchanged_streak} consecutive actions "
                            f"(last node '{current}')"
                        ),
                        "event_id": event_id,
                        "stuck_after_node": current,
                        "candidates_checked": candidates,
                        "candidate_diagnostics": diagnostics,
                        "unchanged_actions": unchanged_streak,
                        "last_frame_diff": unchanged_handoff_diff,
                        "steps": steps,
                        "actions": action_count,
                        "history": history[-10:],
                    },
                    last_img,
                    last_png,
                )

        if matched_name is None:
            stalls += 1
            if stalls >= graph.stall_polls:
                return (
                    {
                        "status": "handoff",
                        "reason": "no_candidate_matched",
                        "event_id": event_id,
                        "stuck_after_node": current,
                        "candidates_checked": candidates,
                        "candidate_diagnostics": diagnostics,
                        "steps": steps,
                        "actions": action_count,
                        "history": history[-10:],
                    },
                    last_img,
                    last_png,
                )
            if graph.step_interval_ms > 0:
                sleep_s = graph.step_interval_ms / 1000
                if deadline is not None:
                    sleep_s = min(sleep_s, max(0.0, deadline - time.monotonic()))
                if sleep_s > 0:
                    await asyncio.sleep(sleep_s)
            continue

        stalls = 0
        forced_next = None
        node = graph.nodes[matched_name]
        count = triggers.get(matched_name, 0) + 1
        if count > node.max_triggers:
            return (
                {
                    "status": "handoff",
                    "reason": f"node '{matched_name}' exceeded max_triggers ({node.max_triggers})",
                    "event_id": event_id,
                    "stuck_after_node": matched_name,
                    "candidates_checked": candidates,
                    "steps": steps,
                    "actions": action_count,
                    "history": history[-10:],
                },
                last_img,
                last_png,
            )
        triggers[matched_name] = count
        steps += 1
        if on_step is not None:
            on_step(matched_name)
        act = node.action
        jump_to: str | None = None
        action_focus: list[tuple[int, int]] | None = None
        dispatched_direct = False

        try:
            if act.kind == "click_match":
                cx = matched_box[0] + matched_box[2] // 2 + act.offset_xy[0]
                cy = matched_box[1] + matched_box[3] // 2 + act.offset_xy[1]
                await _bounded_act("click", x=cx, y=cy, button=act.button, hold_ms=act.hold_ms)
                action_focus = [(cx, cy)]
                dispatched_direct = True
            elif act.kind in {"click", "double_click"}:
                await _bounded_act(act.kind, x=act.x, y=act.y, button=act.button, hold_ms=act.hold_ms)
                action_focus = [(int(act.x), int(act.y))]
                dispatched_direct = True
            elif act.kind == "drag":
                await _bounded_act("drag", x=act.x, y=act.y, end_x=act.end_x, end_y=act.end_y, button=act.button, hold_ms=act.hold_ms or 180)
                action_focus = [(int(act.x), int(act.y)), (int(act.end_x), int(act.end_y))]
                dispatched_direct = True
            elif act.kind == "wheel":
                await _bounded_act("wheel", x=act.x, y=act.y, delta=act.delta)
                action_focus = [(int(act.x), int(act.y))]
                dispatched_direct = True
            elif act.kind == "key":
                await _bounded_act("key", key=act.key, hold_ms=act.hold_ms)
                dispatched_direct = True
            elif act.kind == "skill":
                fn = skill_cache.get(act.call)
                if fn is None:
                    fn = _load_skill_callable(pkg, act.call)
                    skill_cache[act.call] = fn
                ctx = SkillContext(
                    project, event_id, matched_name, last_img, matched_box,
                    capture_fn, _bounded_act, shared_state,
                    _matcher_cache=template_matchers, _frame_rgb=frame_rgb,
                )
                if deadline is not None:
                    remaining = max(0.001, deadline - time.monotonic())
                    async with asyncio.timeout(remaining):
                        res = fn(ctx)
                        if inspect.isawaitable(res):
                            res = await res
                else:
                    res = fn(ctx)
                    if inspect.isawaitable(res):
                        res = await res
                if isinstance(res, str):
                    if res not in graph.nodes:
                        raise HandoffRequired(f"skill '{act.call}' returned unknown next node '{res}'")
                    jump_to = res
                last_img = ctx.frame
        except TimeoutError:
            last_img, last_png = await capture_fn()
            return (
                {
                    "status": "handoff",
                    "reason": f"timeout_seconds ({timeout_seconds}) exceeded during '{matched_name}'",
                    "event_id": event_id,
                    "stuck_after_node": matched_name,
                    "candidates_checked": candidates,
                    "steps": steps,
                    "actions": action_count,
                    "history": history[-10:],
                },
                last_img,
                last_png,
            )
        except HandoffRequired as handoff_exc:
            last_img, last_png = await capture_fn()
            return (
                {
                    "status": "handoff",
                    "reason": str(handoff_exc),
                    "event_id": event_id,
                    "stuck_after_node": matched_name,
                    "candidates_checked": candidates,
                    "steps": steps,
                    "actions": action_count,
                    "history": history[-10:],
                },
                last_img,
                last_png,
            )

        history.append({"step": steps, "node": matched_name, "action": act.kind, "xywh": matched_box})
        if node.terminal:
            # The trigger frame only makes this node eligible. The observation
            # handed back to the caller must independently prove completion.
            trigger_size = (frame_rgb.shape[1], frame_rgb.shape[0])
            last_img, last_png = await capture_fn()
            diagnostics = []
            confirmed = None
            if last_img.size != trigger_size:
                reason = "terminal_frame_size_changed"
            elif deadline is not None and time.monotonic() >= deadline:
                reason = "terminal_verification_timeout"
            else:
                confirmed, _, diagnostics = await asyncio.to_thread(
                    _match_candidates, _to_rgb_array(last_img), [matched_name], graph, template_matchers,
                )
                if deadline is not None and time.monotonic() >= deadline:
                    confirmed = None
                    reason = "terminal_verification_timeout"
                else:
                    reason = "terminal_not_confirmed"
            if confirmed is None:
                return ({
                    "status": "handoff",
                    "reason": reason,
                    "event_id": event_id,
                    "stuck_after_node": matched_name,
                    "candidates_checked": [matched_name],
                    "candidate_diagnostics": diagnostics,
                    "steps": steps,
                    "actions": action_count,
                    "history": history[-10:],
                }, last_img, last_png)
            return (
                {
                    "status": "completed",
                    "event_id": event_id,
                    "terminal_node": matched_name,
                    "steps": steps,
                    "actions": action_count,
                    "history": history[-10:],
                },
                last_img,
                last_png,
            )

        current = matched_name
        if dispatched_direct and unchanged_limit > 0:
            prev_action_rgb = frame_rgb
            prev_action_focus = action_focus
            prev_action_counted = False
        elif act.kind == "skill":
            prev_action_rgb = None
            prev_action_focus = None
            prev_action_counted = False
            unchanged_streak = 0
        if jump_to:
            forced_next = jump_to
        if graph.step_interval_ms > 0:
            sleep_s = graph.step_interval_ms / 1000
            if deadline is not None:
                sleep_s = min(sleep_s, max(0.0, deadline - time.monotonic()))
            if sleep_s > 0:
                await asyncio.sleep(sleep_s)

    last_img, last_png = await capture_fn()
    return (
        {
            "status": "handoff",
            "reason": f"max_steps ({budget}) reached without hitting a terminal node",
            "event_id": event_id,
            "stuck_after_node": current,
            "candidates_checked": [],
            "steps": steps,
            "actions": action_count,
            "history": history[-10:],
        },
        last_img,
        last_png,
    )
