"""Lightweight declarative state-graph + Python micro-skill runner for SaveMyLiver event packs."""

from __future__ import annotations

import asyncio
import importlib.util
import inspect
import uuid
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any, Literal

import yaml
from PIL import Image
from pydantic import Field, model_validator

from savemyliver.catalog.manifest import StrictModel, package_file
from savemyliver.knowledge.evidence import identifier
from savemyliver.knowledge.storage import safe_path
from savemyliver.knowledge.ui_templates import find_template, load_matcher


class HandoffRequired(RuntimeError):
    """Raised by a micro-skill when an unexpected game state requires AI Agent reflection."""


class MatchSpec(StrictModel):
    template: str = Field(min_length=1)
    search_xywh: list[int] = Field(min_length=4, max_length=4)
    threshold: float = Field(default=0.92, gt=0.0, le=1.0)


class ActionSpec(StrictModel):
    kind: Literal["click_match", "click", "double_click", "drag", "wheel", "key", "skill", "none"] = "click_match"
    offset_xy: list[int] = Field(default_factory=lambda: [0, 0], min_length=2, max_length=2)
    x: int | None = None
    y: int | None = None
    end_x: int | None = None
    end_y: int | None = None
    delta: int | None = None
    key: str = ""
    button: Literal["left", "right", "middle"] = "left"
    hold_ms: int = Field(default=0, ge=0, le=6000)
    call: str = ""

    @model_validator(mode="after")
    def validate_fields(self):
        if self.kind in {"click", "double_click", "wheel"} and (self.x is None or self.y is None):
            raise ValueError(f"{self.kind} action requires integer x and y")
        if self.kind == "drag" and any(v is None for v in (self.x, self.y, self.end_x, self.end_y)):
            raise ValueError("drag action requires x, y, end_x, and end_y")
        if self.kind == "wheel" and (self.delta is None or self.delta == 0 or abs(self.delta) > 24):
            raise ValueError("wheel action requires nonzero delta in [-24, 24]")
        if self.kind == "key" and not self.key.strip():
            raise ValueError("key action requires a key name")
        if self.kind == "skill" and ":" not in self.call:
            raise ValueError("skill action requires 'skills/<module>.py:<function>'")
        return self


class NodeSpec(StrictModel):
    match: MatchSpec
    action: ActionSpec = Field(default_factory=ActionSpec)
    next: list[str] = Field(default_factory=list)
    terminal: bool = False
    max_triggers: int = Field(default=20, ge=1, le=500)


class GraphSpec(StrictModel):
    entry: str = Field(min_length=1)
    candidates_always: list[str] = Field(default_factory=list)
    max_steps: int = Field(default=40, ge=1, le=500)
    stall_polls: int = Field(default=5, ge=1, le=60)
    step_interval_ms: int = Field(default=250, ge=0, le=10_000)
    nodes: dict[str, NodeSpec] = Field(min_length=1)

    @model_validator(mode="after")
    def check_references(self):
        if self.entry not in self.nodes:
            raise ValueError(f"entry node '{self.entry}' is not defined in nodes")
        for ref in self.candidates_always:
            if ref not in self.nodes:
                raise ValueError(f"candidates_always node '{ref}' is not defined in nodes")
        for name, node in self.nodes.items():
            for nxt in node.next:
                if nxt not in self.nodes:
                    raise ValueError(f"node '{name}' references unknown next node '{nxt}'")
        return self


def event_package_dir(project: Path, event_id: str) -> Path:
    if "." not in event_id:
        raise ValueError("event_id must look like '<game>.<slug>'")
    game, slug = event_id.split(".", 1)
    return safe_path(Path(project), "event_packs", identifier(game), identifier(slug))


def load_graph(project: Path, event_id: str, relative_path: str = "graph.yaml") -> tuple[Path, GraphSpec]:
    pkg = event_package_dir(project, event_id)
    graph_file = package_file(pkg, relative_path)
    raw = yaml.safe_load(graph_file.read_text("utf-8"))
    if not isinstance(raw, dict):
        raise TypeError(f"invalid graph YAML in {graph_file}")
    return pkg, GraphSpec.model_validate(raw)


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

    async def observe(self) -> Image.Image:
        self.frame, _ = await self._capture_fn()
        return self.frame

    def find_template(self, name: str, search_xywh: list[int], threshold: float = 0.92) -> dict[str, Any]:
        return find_template(self.project, self.event_id, name, self.frame, search_xywh, threshold)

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


def _load_skill_callable(pkg: Path, spec: str):
    mod_rel, func_name = spec.split(":", 1)
    script_path = package_file(pkg, mod_rel.strip())
    mod_name = f"savemyliver_skill_{uuid.uuid4().hex[:10]}"
    module_spec = importlib.util.spec_from_file_location(mod_name, script_path)
    if module_spec is None or module_spec.loader is None:
        raise RuntimeError(f"cannot load skill module: {mod_rel}")
    module = importlib.util.module_from_spec(module_spec)
    module_spec.loader.exec_module(module)
    fn = getattr(module, func_name.strip(), None)
    if not callable(fn):
        raise TypeError(f"skill callable '{func_name}' not found in {mod_rel}")
    return fn


async def run_event_graph(
    project: Path,
    event_id: str,
    capture_fn,
    act_fn,
    *,
    start_node: str = "",
    max_steps: int = 0,
) -> tuple[dict[str, Any], Image.Image, bytes]:
    pkg, graph = load_graph(project, event_id)
    if start_node and start_node not in graph.nodes:
        raise ValueError(f"unknown start_node '{start_node}'")

    matchers = {
        node_name: load_matcher(project, event_id, node.match.template)
        for node_name, node in graph.nodes.items()
    }
    skill_cache: dict[str, Any] = {}
    shared_state: dict[str, Any] = {}
    triggers: dict[str, int] = {}
    history: list[dict[str, Any]] = []

    current: str | None = None
    forced_next: str | None = start_node or None
    budget = max_steps if max_steps > 0 else graph.max_steps
    stalls = 0
    steps = 0
    last_img: Image.Image | None = None
    last_png: bytes = b""

    while steps < budget:
        last_img, last_png = await capture_fn()
        if forced_next:
            candidates = [forced_next, *[c for c in graph.candidates_always if c != forced_next]]
        elif current is None:
            candidates = [graph.entry, *[c for c in graph.candidates_always if c != graph.entry]]
        else:
            nxt = graph.nodes[current].next
            candidates = [*nxt, *[c for c in graph.candidates_always if c not in nxt]]

        matched_name: str | None = None
        matched_box: list[int] = [0, 0, 0, 0]
        for cand in candidates:
            spec = graph.nodes[cand]
            hit = matchers[cand](last_img, spec.match.search_xywh, spec.match.threshold)
            if hit["status"] == "unique":
                matched_name = cand
                matched_box = hit["xywh"]
                break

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
                        "steps": steps,
                        "history": history[-10:],
                    },
                    last_img,
                    last_png,
                )
            if graph.step_interval_ms > 0:
                await asyncio.sleep(graph.step_interval_ms / 1000)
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
                    "history": history[-10:],
                },
                last_img,
                last_png,
            )
        triggers[matched_name] = count
        steps += 1
        act = node.action
        jump_to: str | None = None

        try:
            if act.kind == "click_match":
                cx = matched_box[0] + matched_box[2] // 2 + act.offset_xy[0]
                cy = matched_box[1] + matched_box[3] // 2 + act.offset_xy[1]
                await act_fn("click", x=cx, y=cy, button=act.button, hold_ms=act.hold_ms)
            elif act.kind in {"click", "double_click"}:
                await act_fn(act.kind, x=act.x, y=act.y, button=act.button, hold_ms=act.hold_ms)
            elif act.kind == "drag":
                await act_fn("drag", x=act.x, y=act.y, end_x=act.end_x, end_y=act.end_y, button=act.button, hold_ms=act.hold_ms or 180)
            elif act.kind == "wheel":
                await act_fn("wheel", x=act.x, y=act.y, delta=act.delta)
            elif act.kind == "key":
                await act_fn("key", key=act.key, hold_ms=act.hold_ms)
            elif act.kind == "skill":
                fn = skill_cache.get(act.call)
                if fn is None:
                    fn = _load_skill_callable(pkg, act.call)
                    skill_cache[act.call] = fn
                ctx = SkillContext(project, event_id, matched_name, last_img, matched_box, capture_fn, act_fn, shared_state)
                res = fn(ctx)
                if inspect.isawaitable(res):
                    res = await res
                if isinstance(res, str) and res in graph.nodes:
                    jump_to = res
                last_img = ctx.frame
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
                    "history": history[-10:],
                },
                last_img,
                last_png,
            )

        history.append({"step": steps, "node": matched_name, "action": act.kind, "xywh": matched_box})
        if node.terminal:
            last_img, last_png = await capture_fn()
            return (
                {
                    "status": "completed",
                    "event_id": event_id,
                    "terminal_node": matched_name,
                    "steps": steps,
                    "history": history[-10:],
                },
                last_img,
                last_png,
            )

        current = matched_name
        if jump_to:
            forced_next = jump_to
        if graph.step_interval_ms > 0:
            await asyncio.sleep(graph.step_interval_ms / 1000)

    last_img, last_png = await capture_fn()
    return (
        {
            "status": "handoff",
            "reason": f"max_steps ({budget}) reached without hitting a terminal node",
            "event_id": event_id,
            "stuck_after_node": current,
            "candidates_checked": [],
            "steps": steps,
            "history": history[-10:],
        },
        last_img,
        last_png,
    )
