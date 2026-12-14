"""Offline visual evidence. Historical frames never authorize live input."""

import hashlib
import io
import json
import math
import os
import re
import stat
import uuid
from contextlib import contextmanager
from datetime import UTC, datetime
from pathlib import Path

from PIL import Image, ImageChops, ImageStat

from savemyliver.knowledge.history_index import history_page
from savemyliver.knowledge.memory_files import referenced_evidence_runs
from savemyliver.knowledge.records import EvidenceContext
from savemyliver.knowledge.storage import MAX_JSON, FileLock, read_json, safe_path

MAX_IMAGE = 64 * 1024 * 1024
MAX_PIXELS = 16_000_000
DEFAULT_CAPACITY = 1024 * 1024 * 1024


def utc_now():
    return datetime.now(UTC).isoformat()


def identifier(value):
    if not isinstance(value, str) or not re.fullmatch(r"[a-z0-9][a-z0-9_-]{0,95}", value):
        raise ValueError("invalid identifier")
    if value.upper() in {"CON", "PRN", "AUX", "NUL", *[f"COM{i}" for i in range(10)],
                          *[f"LPT{i}" for i in range(10)]}:
        raise ValueError("reserved identifier")
    return value


def json_bytes(value):
    raw = (json.dumps(value, ensure_ascii=False, allow_nan=False, indent=2) + "\n").encode()
    if len(raw) > MAX_JSON:
        raise ValueError("JSON size limit exceeded")
    return raw


def atomic_write(path, raw):
    """Same-directory replace; fsync data before publication. Caller holds a lock."""
    path = Path(path)
    path.parent.mkdir(parents=True, exist_ok=True)
    temporary = path.with_name(f".{path.name}.{uuid.uuid4().hex}.tmp")
    try:
        with temporary.open("xb") as stream:
            stream.write(raw)
            stream.flush()
            os.fsync(stream.fileno())
        os.replace(temporary, path)
    finally:
        temporary.unlink(missing_ok=True)


@contextmanager
def store_lock(root, name):
    directory = safe_path(root, ".locks")
    # Use a cooperative OS file lock scoped to offline data stores (independent of WindowLease).
    lock = FileLock(directory, name)
    safe_path(root, str(lock.path.relative_to(root)))
    with lock:
        yield


def decode_image(raw):
    if len(raw) > MAX_IMAGE:
        raise ValueError("image byte limit exceeded")
    with Image.open(io.BytesIO(raw)) as image:
        if image.format not in {"PNG", "JPEG"}:
            raise ValueError("only PNG/JPEG evidence is supported")
        if image.width * image.height > MAX_PIXELS:
            raise ValueError("image pixel limit exceeded")
        image.load()
        return image.copy(), image.format


def region(image, roi):
    if roi is None:
        return (0, 0, image.width, image.height)
    if len(roi) != 4 or any(type(n) is not int for n in roi):
        raise ValueError("ROI requires four integer coordinates")
    x1, y1, x2, y2 = roi
    if not (0 <= x1 < x2 <= image.width and 0 <= y1 < y2 <= image.height):
        raise ValueError("ROI outside image")
    return tuple(roi)


class EvidenceStore:
    def __init__(self, project, capacity=None):
        self.project = Path(project).absolute()
        self.root = safe_path(self.project, "runs", "evidence")
        if capacity is None:
            settings = safe_path(self.project, "data", "evidence-settings.json")
            capacity = read_json(settings)["capacity_bytes"] if settings.exists() else DEFAULT_CAPACITY
        if type(capacity) is not int or capacity <= 0:
            raise ValueError("capacity must be positive")
        self.capacity = capacity

    def path(self, run, *parts):
        return safe_path(self.root, identifier(run), *parts)

    def _inventory(self):
        # Validate the root once, then check every child before descending. DirEntry
        # supplies size and reparse flags together on Windows. Never trust cached quota.
        root = safe_path(self.project, 'runs', 'evidence')
        pending = [root] if root.exists() else []
        while pending:
            with os.scandir(pending.pop()) as entries:
                for entry in entries:
                    info = entry.stat(follow_symlinks=False)
                    if (stat.S_ISLNK(info.st_mode) or
                            getattr(info, 'st_file_attributes', 0) & stat.FILE_ATTRIBUTE_REPARSE_POINT):
                        raise ValueError('linked paths are not allowed')
                    if stat.S_ISDIR(info.st_mode):
                        pending.append(entry.path)
                    elif stat.S_ISREG(info.st_mode):
                        yield entry.path, info.st_size

    def _stats(self, inventory):
        used = count = 0
        for _, size in inventory:
            used += size
            count += 1
        return {'bytes': used, 'files': count, 'capacity_bytes': self.capacity,
                'over_capacity': used > self.capacity, 'automatic_deletion': False}

    def stats(self):
        return self._stats(self._inventory())

    def _reserve(self, size):
        if self.stats()["bytes"] + size > self.capacity:
            raise ValueError("evidence capacity limit exceeded; nothing is automatically deleted")

    def _record_paths(self, run=None):
        safe_path(self.project, 'runs', 'evidence')
        roots = [self.path(run)] if run else sorted(self.root.glob("*"))
        for directory in roots:
            if directory.name.startswith("."):
                continue
            identifier(directory.name)
            if not _real_directory(directory):
                continue
            for kind in ('frames', 'steps'):
                folder = directory / kind
                if not _real_directory(folder):
                    continue
                with os.scandir(folder) as entries:
                    for entry in sorted(entries, key=lambda item: Path(item.name)):
                        if not Path(entry.name).match('*.json'):
                            continue
                        info = entry.stat(follow_symlinks=False)
                        if (not stat.S_ISREG(info.st_mode) or
                                getattr(info, 'st_file_attributes', 0) & stat.FILE_ATTRIBUTE_REPARSE_POINT):
                            raise ValueError('linked paths are not allowed')
                        yield Path(entry.path)

    def _records(self, run=None):
        for file in self._record_paths(run):
            value = read_json(file)
            if value.get('schema_version') != 1:
                raise ValueError('unsupported evidence schema')
            yield value

    def history(self, run=None, event_id=None, limit=100, offset=0):
        EvidenceContext(event_id=event_id)
        if not 1 <= limit <= 1000 or offset < 0:
            raise ValueError("history bounds invalid")
        return history_page(self._record_paths(run), event_id, offset, limit)

    def _base(self, run, kind, context):
        context = EvidenceContext.model_validate(context or {}).model_dump()
        sequence = max((r["sequence"] for r in self._records(run)), default=0) + 1
        return {"schema_version": 1, "kind": kind, "run_id": identifier(run),
                "sequence": sequence, "recorded_at": utc_now(), "context": context,
                "historical_only": True}

    def import_observation(self, source, run=None, context=None):
        source = Path(source)
        if not source.is_absolute():
            source = self.project / source
        # Only import existing observation stores; no arbitrary filesystem image access.
        allowed = [safe_path(self.project, "runs", name) for name in ("onedragon", "observations")]
        if not any(source.absolute().is_relative_to(base) for base in allowed):
            raise ValueError("observation must be inside runs/onedragon or runs/observations")
        source = safe_path(self.project, str(source.absolute().relative_to(self.project)))
        with source.open("rb") as stream:
            source_raw = stream.read(MAX_JSON + 1)
        if len(source_raw) > MAX_JSON:
            raise ValueError("JSON size limit exceeded")
        record = json.loads(source_raw.decode("utf-8"))
        if not isinstance(record, dict):
            raise TypeError("expected a JSON object")
        source_digest = hashlib.sha256(source_raw).hexdigest()
        observation_digest = hashlib.sha256(json.dumps(
            record, sort_keys=True, separators=(",", ":"), allow_nan=False,
        ).encode()).hexdigest()
        backend = record.get("backend", record.get("source"))
        if backend == "onedragon":
            images = [{"path": record["screenshot"]}]
        elif backend in ("sra", "rustdesk_mcp"):
            images = record["images"]
        else:
            raise ValueError("unsupported observation source")
        if not isinstance(images, list) or not 1 <= len(images) <= 16:
            raise ValueError("observation image count limit")
        run = identifier(run or uuid.uuid4().hex)
        context = EvidenceContext.model_validate(context or {}).model_dump()
        prepared = []
        captured = record.get("captured_at")
        if captured is not None:
            if type(captured) not in (int, float) or not math.isfinite(captured):
                raise ValueError("invalid Unix capture time")
            captured = datetime.fromtimestamp(captured, UTC).isoformat()
        for item in images:
            image_path = Path(item["path"])
            if not image_path.is_absolute():
                image_path = source.parent / image_path
            image_path = safe_path(source.parent, image_path)
            if image_path.stat().st_size > MAX_IMAGE:
                raise ValueError("image byte limit exceeded")
            raw = image_path.read_bytes()
            image, fmt = decode_image(raw)
            size = list(image.size)
            if context["resolution"] is not None and context["resolution"] != size:
                raise ValueError("context resolution differs from evidence")
            if item.get("size") is not None and item["size"] != size:
                raise ValueError("reported image size differs from evidence")
            prepared.append((raw, fmt, size))
        results = []
        with store_lock(self.root, "evidence"):
            pending = []
            base = self._base(run, "frame", context)
            for index, (raw, fmt, size) in enumerate(prepared):
                frame = uuid.uuid4().hex
                suffix = ".png" if fmt == "PNG" else ".jpg"
                name = f"frames/{frame}{suffix}"
                value = {**base, "sequence": base["sequence"] + index, "frame_id": frame,
                         "ref": f"{run}/{frame}", "backend": backend,
                         "session_id": record.get("session_id"),
                         "backend_pid": record.get("backend_pid"), "window": record.get("window"),
                         "window_identity_verified": record.get("window_identity_verified"),
                         "simulation": record.get("simulation"), "size": size,
                         "captured_at_utc": captured, "source": str(source),
                         "source_sha256": source_digest,
                         "observation_sha256": observation_digest,
                         "image": name, "sha256": hashlib.sha256(raw).hexdigest(),
                         "analysis": record.get("analysis"), "text": record.get("text"),
                         "goal_status": "not_evaluated"}
                pending.extend([(self.path(run, name), raw),
                                (self.path(run, f"frames/{frame}.json"), json_bytes(value))])
                results.append(value)
            self._reserve(sum(len(raw) for _, raw in pending))
            for index in range(0, len(pending), 2):
                image_path, image_raw = pending[index]
                metadata_path, metadata_raw = pending[index + 1]
                if image_path.exists() or metadata_path.exists():
                    raise FileExistsError("generated frame identity already exists")
                atomic_write(image_path, image_raw)
                try:
                    atomic_write(metadata_path, metadata_raw)
                except BaseException as exc:
                    # Only roll back this newly allocated, uncommitted image, never old evidence.
                    if not metadata_path.exists():
                        try:
                            image_path.unlink(missing_ok=True)
                        except OSError as cleanup_error:
                            exc.add_note(f"incomplete image retained: {image_path}: {cleanup_error}")
                    raise
        return results

    def frame(self, ref):
        parts = ref.split("/")
        if len(parts) != 2:
            raise ValueError("frame reference must be run_id/frame_id")
        run, frame = map(identifier, parts)
        value = read_json(self.path(run, f"frames/{frame}.json"))
        if (value.get("schema_version") != 1 or value.get("kind") != "frame"
                or value.get("ref") != ref or value.get("run_id") != run
                or value.get("frame_id") != frame):
            raise ValueError("invalid frame record identity")
        if value.get("image") not in {f"frames/{frame}.png", f"frames/{frame}.jpg"}:
            raise ValueError("invalid frame image path")
        path = self.path(run, value["image"])
        if path.stat().st_size > MAX_IMAGE:
            raise ValueError("image byte limit exceeded")
        raw = path.read_bytes()
        if hashlib.sha256(raw).hexdigest() != value["sha256"]:
            raise ValueError("evidence image hash mismatch")
        image, _ = decode_image(raw)
        if list(image.size) != value["size"]:
            raise ValueError("evidence size mismatch")
        return value, image, path

    def _derived(self, run, image, operation):
        output = io.BytesIO()
        image.save(output, format="PNG")
        raw = output.getvalue()
        path = self.path(run, "derived", f"{operation}-{uuid.uuid4().hex}.png")
        with store_lock(self.root, "evidence"):
            self._reserve(len(raw))
            atomic_write(path, raw)
        return str(path)

    def inspect(self, ref, roi=None):
        record, image, path = self.frame(ref)
        box = region(image, roi)
        if roi is not None:
            path = self._derived(record["run_id"], image.crop(box), "crop")
        return {"record": record, "path": str(path), "roi": box,
                "derived": roi is not None, "historical_only": True}

    def pixels(self, ref, roi=None):
        _, image, _ = self.frame(ref)
        box = region(image, roi)
        if (box[2] - box[0]) * (box[3] - box[1]) > 4096:
            raise ValueError("pixel output limit is 4096; request a smaller ROI")
        cropped = image.convert("RGB").crop(box)
        return {"ref": ref, "roi": box, "mode": "RGB", "size": list(cropped.size),
                "pixels": [cropped.getpixel((x, y)) for y in range(cropped.height)
                           for x in range(cropped.width)], "historical_only": True}

    def compare(self, first, second, roi=None):
        a, left, _ = self.frame(first)
        _, right, _ = self.frame(second)
        if left.size != right.size:
            raise ValueError("comparison requires same dimensions")
        box = region(left, roi)
        delta = ImageChops.difference(left.convert("RGB").crop(box),
                                     right.convert("RGB").crop(box))
        return {"before": first, "after": second, "roi": box,
                "mean_absolute_rgb": ImageStat.Stat(delta).mean,
                "changed_bbox": delta.getbbox(), "goal_status": "not_evaluated",
                "path": self._derived(a["run_id"], delta, "diff"), "derived": True}

    def start_step(self, run, before, tool, arguments, expected=None, reference=None):
        frame, _, _ = self.frame(before)
        if frame["run_id"] != run:
            raise ValueError("step before frame must belong to the same run")
        step = uuid.uuid4().hex
        with store_lock(self.root, "evidence"):
            value = {**self._base(run, "step", frame["context"]), "step_id": step,
                     "before": before, "after": None, "tool": tool, "arguments": arguments,
                     "reference": reference, "expected": expected,
                     "expected_status": "provided" if expected else "not_provided",
                     "status": "intent_recorded", "backend_result": None,
                     "actual": None, "visual_change": None, "goal_status": "not_evaluated"}
            raw = json_bytes(value)
            self._reserve(len(raw))
            atomic_write(self.path(run, f"steps/{step}.json"), raw)
        return value

    def update_step(self, run, step, **updates):
        if set(updates) - {"after", "status", "backend_result", "actual", "visual_change", "error"}:
            raise ValueError("unsupported step update")
        if updates.get("status") not in {
            None, "backend_returned", "observed", "incomplete", "not_dispatched",
        }:
            raise ValueError("unsupported step status")
        with store_lock(self.root, "evidence"):
            path = self.path(run, f"steps/{identifier(step)}.json")
            value = read_json(path)
            if updates.get("after") is not None:
                frame, _, _ = self.frame(updates["after"])
                if frame["run_id"] != run or frame["context"] != value["context"]:
                    raise ValueError("step after frame context mismatch")
            value.update(updates, updated_at=utc_now())
            raw = json_bytes(value)
            self._reserve(len(raw))  # includes temporary replacement space
            atomic_write(path, raw)
        return value

    def cleanup_preview(self):
        """No deletion API. Any corrupt memory makes the preview fail closed."""
        protected_runs = referenced_evidence_runs(self.project)
        list(self._records())  # Fail closed on corrupt published metadata.
        runs = {identifier(p.name) for p in self.root.glob("*")
                if p.is_dir() and not p.name.startswith(".")}
        from savemyliver.catalog.layout import catalog_roots

        references = [safe_path(root, folder) for root in catalog_roots(self.project)
                      for folder in ("event_packs", "game_packs", "docs")]
        references.append(safe_path(self.project, "local", "drafts"))
        for base in references:
            for page in base.rglob("*"):
                if page.suffix.lower() not in {".md", ".yaml", ".yml", ".json", ".jsonl"}:
                    continue
                page = safe_path(base, page.relative_to(base))
                if page.stat().st_size > MAX_JSON:
                    raise ValueError(f"reference file exceeds scan limit: {page.name}")
                text = page.read_text(encoding="utf-8-sig").replace("\\", "/")
                mentioned = re.findall(r"runs/evidence/([a-z0-9][a-z0-9_-]{0,95})\b", text)
                protected_runs.update(runs.intersection(mentioned))
        inventory = list(self._inventory())
        incomplete = [str(p) for p in (Path(name) for name, _ in inventory)
                      if p.parent.name == "frames" and p.suffix in {".png", ".jpg"}
                      and not p.with_suffix(".json").exists()]
        return {"stats": self._stats(inventory), "delete_enabled": False,
                "protected_runs": sorted(protected_runs), "incomplete_files": incomplete,
                "unreferenced_runs": sorted(runs - protected_runs),
                "note": "Preview only; unreferenced does not imply safe to delete."}


def _real_directory(path):
    # Only used for direct children of a checked parent; do not follow a junction.
    try:
        info = path.lstat()
    except FileNotFoundError:
        return False
    if (stat.S_ISLNK(info.st_mode) or
            getattr(info, 'st_file_attributes', 0) & stat.FILE_ATTRIBUTE_REPARSE_POINT):
        raise ValueError('linked paths are not allowed')
    return stat.S_ISDIR(info.st_mode)
