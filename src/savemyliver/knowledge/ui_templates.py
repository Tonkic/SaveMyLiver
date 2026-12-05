"""Candidate UI templates, stability checks, and UID privacy masking."""

import hashlib
import io
import json
from dataclasses import dataclass
from pathlib import Path

from PIL import Image, ImageDraw, PngImagePlugin

from savemyliver.knowledge.evidence import atomic_write, identifier, store_lock

from .records import EvidenceContext
from .storage import safe_path


@dataclass(frozen=True)
class CropRegion:
    x: int
    y: int
    width: int
    height: int

    def validate(self, source_size: tuple[int, int]) -> None:
        source_width, source_height = source_size
        if self.x < 0 or self.y < 0 or self.width <= 0 or self.height <= 0:
            raise ValueError("crop coordinates and dimensions must be positive")
        if self.x + self.width > source_width or self.y + self.height > source_height:
            raise ValueError("crop is outside source image")

    @property
    def box(self) -> tuple[int, int, int, int]:
        return (self.x, self.y, self.x + self.width, self.y + self.height)


def crop(frame, xywh):
    if len(xywh) != 4 or any(type(v) is not int for v in xywh):
        raise ValueError("ROI must be four native pixel integers: x,y,width,height")
    roi = CropRegion(*xywh)
    roi.validate(frame.size)
    return frame.crop(roi.box).convert("RGB")


def template_path(project, event, name):
    EvidenceContext(event_id=event)
    game, slug = event.split(".", 1)
    return safe_path(Path(project), "data", "ui_templates", identifier(game), identifier(slug),
                     identifier(name) + ".png")


def pack_template_path(project, event, name):
    EvidenceContext(event_id=event)
    game, slug = event.split(".", 1)
    return safe_path(Path(project), "event_packs", identifier(game), identifier(slug),
                     "templates", identifier(name) + ".png")


def resolve_template_path(project, event, name):
    in_pack = pack_template_path(project, event, name)
    return in_pack if in_pack.is_file() else template_path(project, event, name)


def check_patch_stability(first: Image.Image, second: Image.Image, *, max_changed_ratio: float = 0.15, channel_tol: int = 20) -> float:
    """Return changed-pixel ratio between two crops; raise ValueError if flickering exceeds budget."""
    import numpy as np

    if first.size != second.size:
        raise ValueError("stability check patches have different dimensions")
    a = np.asarray(first.convert("RGB"), dtype=np.int16)
    b = np.asarray(second.convert("RGB"), dtype=np.int16)
    changed = float((np.abs(a - b).max(axis=2) > channel_tol).mean())
    if changed > max_changed_ratio:
        raise ValueError(
            f"template region has {changed:.0%} dynamic/flickering pixels (limit {max_changed_ratio:.0%}); choose a static anchor"
        )
    return changed


def mask_uid(frame: Image.Image) -> Image.Image:
    """Mask bottom-left and bottom-right UID/version strips before sharing snapshots."""
    copy = frame.convert("RGB").copy()
    w, h = copy.size
    draw = ImageDraw.Draw(copy)
    draw.rectangle((int(w * 0.78), int(h * 0.93), w, h), fill=(24, 24, 28))
    draw.rectangle((0, int(h * 0.94), int(w * 0.24), h), fill=(24, 24, 28))
    return copy


def save_candidate(project, event, name, frame, xywh, source, *, in_pack: bool = False, second_patch: Image.Image | None = None):
    path = pack_template_path(project, event, name) if in_pack else template_path(project, event, name)
    patch = crop(frame, xywh)
    if min(patch.size) < 4 or max(patch.size) > 512:
        raise ValueError("template dimensions must be 4..512 pixels")
    if all(high - low < 8 for low, high in patch.getextrema()):
        raise ValueError("template has insufficient contrast")
    changed_ratio = check_patch_stability(patch, second_patch) if second_patch is not None else None
    meta = {
        "schema": 1,
        "event": event,
        "name": name,
        "size": list(frame.size),
        "xywh": list(xywh),
        "source": source,
        "status": "candidate",
        "in_pack": in_pack,
        "rgb_sha256": hashlib.sha256(patch.tobytes()).hexdigest(),
    }
    if changed_ratio is not None:
        meta["flicker_ratio"] = round(changed_ratio, 4)
    tags = PngImagePlugin.PngInfo()
    tags.add_text("savemyliver", json.dumps(meta, ensure_ascii=True))
    buf = io.BytesIO()
    patch.save(buf, format="PNG", pnginfo=tags)
    path.parent.mkdir(parents=True, exist_ok=True)
    with store_lock(path.parent, "templates"):
        if path.exists():
            raise FileExistsError("template already exists; use a new name")
        atomic_write(path, buf.getvalue())
    return meta


def load_matcher(project, event, name):
    """Pin one validated template for one script run; reload after changing the asset."""
    import cv2
    import numpy as np

    path = resolve_template_path(project, event, name)
    if path.stat().st_size > 2 * 1024 * 1024:
        raise ValueError("template file too large")
    with Image.open(path) as image:
        if image.format != "PNG" or min(image.size) < 4 or max(image.size) > 512:
            raise ValueError("invalid template image")
        meta = json.loads(image.info["savemyliver"])
        template = image.convert("RGB")
    if (meta["schema"] != 1 or meta["event"] != event or meta["name"] != name
            or hashlib.sha256(template.tobytes()).hexdigest() != meta["rgb_sha256"]):
        raise ValueError("template identity or pixels changed")
    pixels = np.asarray(template)
    source_size = tuple(meta["size"])
    w, h = template.size

    def match(frame, search_xywh, threshold=0.95):
        if not 0 < threshold <= 1:
            raise ValueError("threshold must be in (0,1]")
        if frame.size != source_size:
            return {"status": "incompatible_resolution"}
        area = crop(frame, search_xywh)
        if area.width < w or area.height < h:
            raise ValueError("search area smaller than template")
        scores = cv2.matchTemplate(np.asarray(area), pixels, cv2.TM_CCOEFF_NORMED)
        _, best, _, (x, y) = cv2.minMaxLoc(scores)
        if best < threshold:
            return {"status": "not_found", "score": best}
        scores[max(0, y - 2):y + 3, max(0, x - 2):x + 3] = -1
        if float(scores.max()) >= threshold:
            return {"status": "ambiguous", "score": best}
        return {"status": "unique", "score": best,
                "xywh": [search_xywh[0] + x, search_xywh[1] + y, w, h]}

    return match


def find_template(project, event, name, frame, search_xywh, threshold=0.95):
    """One-shot lookup; repeated callers can use load_matcher instead."""
    return load_matcher(project, event, name)(frame, search_xywh, threshold)
