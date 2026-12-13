"""The package contract is independent of each upstream runtime."""

import hashlib
import stat
from functools import lru_cache
from pathlib import Path, PurePosixPath
from typing import Literal

import yaml
from pydantic import BaseModel, ConfigDict, Field, model_validator

Game = Literal["zzz", "ww", "ef", "hsr"]
Backend = Literal["savemyliver", "maa", "sra", "onedragon", "ok-ww", "ok-ef", "mock"]
Status = Literal["draft", "candidate", "verified", "stale"]


class StrictModel(BaseModel):
    model_config = ConfigDict(extra="forbid", strict=True)


class Compatibility(StrictModel):
    resolution: list[int] = Field(min_length=2, max_length=2)
    game_version: str = Field(min_length=1)

    @model_validator(mode="after")
    def positive_resolution(self):
        if any(n <= 0 for n in self.resolution):
            raise ValueError("resolution must contain positive width and height")
        return self


class Execution(StrictModel):
    preferred_backend: Backend
    supported_backends: list[Backend] = Field(min_length=1)


class Entrypoint(StrictModel):
    type: Literal["graph", "pipeline", "python", "native"]
    path: str = Field(min_length=1)


class Verification(StrictModel):
    required_scene: str = Field(min_length=1)
    fresh_screenshot: Literal[True] = True


class Limits(StrictModel):
    max_retries: int = Field(default=0, ge=0, le=10)
    timeout_seconds: int = Field(default=60, ge=1, le=3600)
    max_actions: int = Field(default=20, ge=1, le=1000)


class EventManifest(StrictModel):
    id: str = Field(pattern=r"^(zzz|ww|ef|hsr)\.[a-z0-9][a-z0-9-]*$")
    game: Game
    name: str = Field(min_length=1)
    gameplay: str = Field(min_length=1)
    version: str = Field(pattern=r"^\d+\.\d+\.\d+$")
    status: Status = "draft"
    compatibility: Compatibility
    execution: Execution
    entrypoints: dict[Backend, Entrypoint]
    verification: Verification
    limits: Limits = Field(default_factory=Limits)

    @model_validator(mode="after")
    def coherent(self):
        if self.id.split(".")[0] != self.game:
            raise ValueError("event id must start with its game")
        supported = self.execution.supported_backends
        if len(supported) != len(set(supported)):
            raise ValueError("duplicate supported backend")
        if self.execution.preferred_backend not in supported:
            raise ValueError("preferred backend is not supported")
        if set(supported) != set(self.entrypoints):
            raise ValueError("every supported backend requires exactly one entrypoint")
        return self


class MatchSpec(StrictModel):
    template: str = Field(min_length=1)
    search_xywh: list[int] = Field(min_length=4, max_length=4)
    threshold: float = Field(default=0.92, gt=0.0, le=1.0)

    @model_validator(mode="after")
    def valid_search_box(self):
        x, y, w, h = self.search_xywh
        if x < 0 or y < 0 or w <= 0 or h <= 0:
            raise ValueError("search_xywh must have x>=0, y>=0, width>0, height>0")
        return self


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
        if self.kind == "skill":
            if ":" not in self.call:
                raise ValueError("skill action requires 'skills/<module>.py:<function>'")
            mod_rel, func_name = self.call.split(":", 1)
            posix = PurePosixPath(mod_rel.strip())
            if (
                "\\" in mod_rel
                or posix.is_absolute()
                or ".." in posix.parts
                or len(posix.parts) < 2
                or posix.parts[0] != "skills"
                or posix.suffix != ".py"
                or not func_name.strip()
            ):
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
    max_unchanged_actions: int = Field(default=0, ge=0, le=50)
    unchanged_diff_threshold: float = Field(default=0.002, ge=0.0, le=1.0)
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


@lru_cache(maxsize=48)
def _parsed_yaml(text: str):
    # Revalidate paths and construct fresh models on every request.
    return yaml.safe_load(text)


def validate_graph_file(root: Path, relative: str) -> GraphSpec:
    graph_file = package_file(root, relative)
    try:
        raw = _parsed_yaml(graph_file.read_text("utf-8"))
    except yaml.YAMLError as exc:
        raise ValueError(f"invalid graph YAML: {graph_file}") from exc
    if not isinstance(raw, dict):
        raise ValueError(f"invalid graph YAML in {graph_file}")
    spec = GraphSpec.model_validate(raw)
    for node in spec.nodes.values():
        if node.action.kind == "skill":
            mod_rel = node.action.call.split(":", 1)[0].strip()
            package_file(root, mod_rel)
    return spec


def package_file(root: Path, relative: str) -> Path:
    # Reject Windows paths on POSIX as well as on Windows.
    if "\\" in relative or ":" in relative or PurePosixPath(relative).is_absolute():
        raise ValueError("package paths must use relative POSIX paths")
    path = (root / relative).resolve()
    if not path.is_relative_to(root.resolve()) or not path.is_file():
        raise ValueError(f"missing file or path outside package: {relative}")
    return path


def is_redirect(path: Path) -> bool:
    # Windows directory junctions are reparse points, not necessarily symlinks.
    return path.is_symlink() or bool(
        getattr(path.lstat(), "st_file_attributes", 0) & stat.FILE_ATTRIBUTE_REPARSE_POINT
    )


def load_package(root: Path) -> tuple[EventManifest, str]:
    if is_redirect(root):
        raise ValueError(f"linked package roots are not allowed: {root}")
    root = root.resolve()
    manifest_path = package_file(root, "event.yaml")
    try:
        data = _parsed_yaml(manifest_path.read_text("utf-8"))
    except yaml.YAMLError as exc:
        raise ValueError(f"invalid event YAML: {manifest_path}") from exc
    manifest = EventManifest.model_validate(data)
    package_file(root, "SKILL.md")
    for entry in manifest.entrypoints.values():
        package_file(root, entry.path)
        if entry.type == "graph":
            validate_graph_file(root, entry.path)
    digest = hashlib.sha256()
    # Rules, assets and tests are all part of the reviewed version.
    for file in sorted(root.rglob("*"), key=lambda p: p.relative_to(root).as_posix()):
        if "__pycache__" in file.parts or ".locks" in file.parts or file.suffix == ".pyc":
            continue
        if is_redirect(file):
            raise ValueError(f"links are not allowed in event packages: {file}")
        if file.is_file():
            relative = file.relative_to(root).as_posix()
            digest.update(relative.encode() + b"\0" + file.read_bytes() + b"\0")
    return manifest, digest.hexdigest()
