"""Candidate UI templates, stability checks, and UID privacy masking."""

import hashlib
import io
import json
from collections.abc import Callable, Sequence
from dataclasses import dataclass
from functools import lru_cache
from pathlib import Path
from typing import Any

from PIL import Image, ImageDraw, PngImagePlugin

from savemyliver.catalog.layout import pack_for_event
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
    cropped = frame.crop(roi.box)
    return cropped if getattr(cropped, "mode", None) == "RGB" else cropped.convert("RGB")


def template_path(project, event, name):
    EvidenceContext(event_id=event)
    game, slug = event.split(".", 1)
    return safe_path(Path(project), "data", "ui_templates", identifier(game), identifier(slug),
                     identifier(name) + ".png")


def pack_template_path(project, event, name):
    EvidenceContext(event_id=event)
    package = pack_for_event(project, event)
    return safe_path(package, "templates", identifier(name) + ".png")


def resolve_template_path(project, event, name):
    in_pack = pack_template_path(project, event, name)
    if in_pack.is_file():
        return in_pack
    draft = safe_path(pack_for_event(project, event, writable=True), "templates", in_pack.name)
    return draft if draft.is_file() else template_path(project, event, name)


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


def _extract_rgb_and_origin(
    frame: Any,
    xywh: tuple[int, int, int, int] | list[int] | None = None,
) -> tuple[Any, tuple[int, int]]:
    import numpy as np

    origin = (int(xywh[0]), int(xywh[1])) if xywh is not None else (0, 0)
    if isinstance(frame, np.ndarray):
        if frame.ndim != 3 or frame.shape[2] != 3 or frame.size == 0:
            raise ValueError("RGB array frame must be non-empty with shape (H, W, 3)")
        arr = frame if frame.dtype == np.uint8 else np.asarray(frame, dtype=np.uint8)
        return arr, origin
    if hasattr(frame, "image") and hasattr(frame, "origin"):
        if xywh is None:
            origin = (int(frame.origin[0]), int(frame.origin[1]))
        pil_img = frame.image
    else:
        pil_img = frame
    rgb = pil_img if getattr(pil_img, "mode", None) == "RGB" else pil_img.convert("RGB")
    arr = np.asarray(rgb, dtype=np.uint8)
    if arr.size == 0:
        raise ValueError("frame must be non-empty")
    return arr, origin


def compute_frame_diff(
    before: Any,
    after: Any,
    *,
    before_xywh: tuple[int, int, int, int] | list[int] | None = None,
    after_xywh: tuple[int, int, int, int] | list[int] | None = None,
    focus_points: Sequence[tuple[int, int]] | None = None,
    focus_radius: int = 60,
    channel_tol: int = 12,
    unchanged_threshold: float = 0.002,
) -> dict[str, Any]:
    """Measure pixel change between before/after observations to flag likely no-effect actions.

    Diagnostic only: non-zero pixel change does not verify game-goal completion.
    """
    import numpy as np

    if type(focus_radius) is not int or focus_radius <= 0:
        raise ValueError("focus_radius must be a positive integer")
    if type(channel_tol) is not int or not (0 <= channel_tol <= 255):
        raise ValueError("channel_tol must be an integer in [0, 255]")
    if (
        isinstance(unchanged_threshold, bool)
        or not isinstance(unchanged_threshold, (int, float))
        or not (0.0 <= float(unchanged_threshold) <= 1.0)
    ):
        raise ValueError("unchanged_threshold must be in [0.0, 1.0]")

    a, origin_a = _extract_rgb_and_origin(before, before_xywh)
    b, origin_b = _extract_rgb_and_origin(after, after_xywh)
    if a.shape != b.shape or origin_a != origin_b or (
        before_xywh is not None and after_xywh is not None and tuple(before_xywh) != tuple(after_xywh)
    ):
        return {
            "comparable": False,
            "reason": "frame_dimensions_or_region_changed",
            "likely_no_effect": False,
        }

    # uint8 max-min computes exact |a - b| without overflow or allocating int16 copies.
    diff_mask = (np.maximum(a, b) - np.minimum(a, b)).max(axis=2) > channel_tol
    full_diff_ratio = round(float(diff_mask.mean()), 6)

    action_roi_diff_ratio: float | None = None
    if focus_points:
        height, width = diff_mask.shape
        ox, oy = origin_a
        roi_selector = np.zeros((height, width), dtype=bool)
        for px, py in focus_points:
            lx = int(px) - ox
            ly = int(py) - oy
            x1 = max(0, lx - focus_radius)
            y1 = max(0, ly - focus_radius)
            x2 = min(width, lx + focus_radius + 1)
            y2 = min(height, ly + focus_radius + 1)
            if x1 < x2 and y1 < y2:
                roi_selector[y1:y2, x1:x2] = True
        if roi_selector.any():
            action_roi_diff_ratio = round(float(diff_mask[roi_selector].mean()), 6)

    thresh = float(unchanged_threshold)
    likely_no_effect = full_diff_ratio <= thresh and (
        action_roi_diff_ratio is None or action_roi_diff_ratio <= thresh
    )
    result: dict[str, Any] = {
        "comparable": True,
        "full_diff_ratio": full_diff_ratio,
        "likely_no_effect": likely_no_effect,
    }
    if action_roi_diff_ratio is not None:
        result["action_roi_diff_ratio"] = action_roi_diff_ratio
    return result


_PRIVATE_SOURCE_KEYS = frozenset({"peer_id", "channel_id", "channel_name", "frame_id"})


def _uid_boxes(full_size: tuple[int, int]) -> tuple[tuple[int, int, int, int], tuple[int, int, int, int]]:
    w, h = full_size
    return (
        (int(w * 0.78), int(h * 0.93), w, h),
        (0, int(h * 0.94), int(w * 0.24), h),
    )


def overlaps_uid_strip(full_size: tuple[int, int], xywh: list[int] | tuple[int, int, int, int]) -> bool:
    """Return True if a full-frame xywh crop intersects the standard UID/version strips."""
    x, y, w, h = xywh
    x2, y2 = x + w, y + h
    for bx1, by1, bx2, by2 in _uid_boxes(full_size):
        if x < bx2 and x2 > bx1 and y < by2 and y2 > by1:
            return True
    return False


def _scrub_pack_source(source: dict) -> dict:
    return {k: v for k, v in source.items() if k not in _PRIVATE_SOURCE_KEYS}


def mask_uid(
    frame,
    *,
    origin: tuple[int, int] | None = None,
    full_size: tuple[int, int] | None = None,
) -> Image.Image:
    """Mask bottom-left and bottom-right full-frame UID/version strips (also works on RegionFrame ROIs)."""
    if hasattr(frame, "image") and hasattr(frame, "origin") and hasattr(frame, "size"):
        if origin is None:
            origin = tuple(frame.origin)
        if full_size is None:
            full_size = tuple(frame.size)
        pil_frame = frame.image
    else:
        pil_frame = frame
        if origin is None:
            origin = (0, 0)
        if full_size is None:
            full_size = pil_frame.size

    copy = pil_frame.convert("RGB").copy()
    ox, oy = origin
    pw, ph = copy.size
    draw = ImageDraw.Draw(copy)
    for bx1, by1, bx2, by2 in _uid_boxes(full_size):
        lx1 = max(0, bx1 - ox)
        ly1 = max(0, by1 - oy)
        lx2 = min(pw, bx2 - ox)
        ly2 = min(ph, by2 - oy)
        if lx1 < lx2 and ly1 < ly2:
            draw.rectangle((lx1, ly1, lx2, ly2), fill=(24, 24, 28))
    return copy


def save_candidate(project, event, name, frame, xywh, source, *, in_pack: bool = False, second_patch: Image.Image | None = None):
    if in_pack:
        original = pack_template_path(project, event, name)
        if not (original.parent.parent / "event.yaml").is_file():
            raise FileNotFoundError(f"event package manifest not found for {event!r}; create the event pack first")
        if original.exists():
            raise FileExistsError("template already exists; use a new name")
        path = safe_path(pack_for_event(project, event, writable=True), "templates", original.name)
    else:
        path = template_path(project, event, name)
    patch = crop(frame, xywh)
    if min(patch.size) < 4 or max(patch.size) > 512:
        raise ValueError("template dimensions must be 4..512 pixels")
    if in_pack and overlaps_uid_strip(frame.size, xywh):
        raise ValueError("shared pack template overlaps UID/version strip; choose another region")
    if all(high - low < 8 for low, high in patch.getextrema()):
        raise ValueError("template has insufficient contrast")
    changed_ratio = check_patch_stability(patch, second_patch) if second_patch is not None else None
    stored_source = _scrub_pack_source(source) if in_pack and isinstance(source, dict) else source
    meta = {
        "schema": 1,
        "event": event,
        "name": name,
        "size": list(frame.size),
        "xywh": list(xywh),
        "source": stored_source,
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
    lock_root = safe_path(Path(project), "runs")
    lock_root.mkdir(parents=True, exist_ok=True)
    with store_lock(lock_root, f"templates:{event}:{int(in_pack)}"):
        if path.exists():
            raise FileExistsError("template already exists; use a new name")
        atomic_write(path, buf.getvalue())
    return meta


def template_matching_backend() -> str:
    """Return active template matching backend ('cv2' when OpenCV is installed, else 'numpy')."""
    try:
        import cv2  # noqa: F401
    except ImportError:
        return "numpy"
    return "cv2"


def _next_fast_fft_len(n: int) -> int:
    """Return a small 2/3/5-smooth integer >= n for fast NumPy 2D FFT."""
    if n <= 1:
        return 1
    candidate = n
    while True:
        m = candidate
        for factor in (2, 3, 5):
            while m % factor == 0:
                m //= factor
        if m == 1:
            return candidate
        candidate += 1


def _box_sum_rgb(arr: Any, h: int, w: int) -> Any:
    import numpy as np

    dtype = np.int64 if np.issubdtype(arr.dtype, np.integer) else np.float64
    padded = np.zeros((arr.shape[0] + 1, arr.shape[1] + 1, arr.shape[2]), dtype=dtype)
    padded[1:, 1:, :] = arr
    cs = padded.cumsum(axis=0).cumsum(axis=1)
    return cs[h:, w:, :] - cs[:-h, w:, :] - cs[h:, :-w, :] + cs[:-h, :-w, :]


def _match_template_numpy(area_arr: Any, pixels: Any) -> Any:
    """Pure-NumPy 3-channel TM_CCOEFF_NORMED fallback for non-degenerate templates.

    Matches cv2.matchTemplate on non-constant templates; constant/zero-variance
    templates or search patches deterministically return 0.0 (whereas OpenCV's
    TM_CCOEFF_NORMED returns 1.0 for constant templates).
    """
    import numpy as np

    area_h, area_w = area_arr.shape[:2]
    tpl_h, tpl_w = pixels.shape[:2]
    out_h = area_h - tpl_h + 1
    out_w = area_w - tpl_w + 1

    tpl = np.asarray(pixels, dtype=np.float64)
    tpl_centered = tpl - tpl.mean(axis=(0, 1), keepdims=True)
    tpl_norm_sq = float(np.sum(tpl_centered * tpl_centered))
    if tpl_norm_sq <= 1e-12:
        return np.zeros((out_h, out_w), dtype=np.float32)

    img_f = np.asarray(area_arr, dtype=np.float64)
    if out_h * out_w <= 64:
        windows = np.lib.stride_tricks.sliding_window_view(img_f, (tpl_h, tpl_w), axis=(0, 1))
        num = np.einsum("ijchw,hwc->ij", windows, tpl_centered, optimize=True)
    else:
        fft_h = _next_fast_fft_len(area_h)
        fft_w = _next_fast_fft_len(area_w)
        tpl_rev = tpl_centered[::-1, ::-1, :]
        acc_fft = np.zeros((fft_h, fft_w // 2 + 1), dtype=np.complex128)
        for ch in range(3):
            acc_fft += np.fft.rfft2(img_f[:, :, ch], s=(fft_h, fft_w)) * np.fft.rfft2(
                tpl_rev[:, :, ch], s=(fft_h, fft_w)
            )
        num = np.fft.irfft2(acc_fft, s=(fft_h, fft_w))[tpl_h - 1 : area_h, tpl_w - 1 : area_w]

    pixel_count = tpl_h * tpl_w
    if area_arr.dtype == np.uint8 and pixel_count <= 262_144:
        arr_i64 = area_arr.astype(np.int64, copy=False)
        sum_val_i = _box_sum_rgb(arr_i64, tpl_h, tpl_w)
        sum_sq_i = _box_sum_rgb(arr_i64 * arr_i64, tpl_h, tpl_w)
        # Exact int64 variance numerator avoids float64 catastrophic cancellation on large flat patches.
        chan_var = (sum_sq_i * pixel_count - sum_val_i * sum_val_i).astype(np.float64) / float(pixel_count)
    else:
        sum_val = _box_sum_rgb(img_f, tpl_h, tpl_w)
        sum_sq = _box_sum_rgb(img_f * img_f, tpl_h, tpl_w)
        chan_var = sum_sq - (sum_val * sum_val) / float(pixel_count)
    img_var = np.maximum(chan_var, 0.0).sum(axis=2)
    denom = np.sqrt(tpl_norm_sq * img_var)
    valid = (img_var > 1e-6) & (denom > 1e-6)
    safe_denom = np.where(valid, denom, 1.0)
    scores = np.where(valid, num / safe_denom, 0.0)
    return np.clip(scores, -1.0, 1.0).astype(np.float32, copy=False)


@dataclass(frozen=True)
class TemplateMatcher:
    """Callable matcher with dimensions from the same validated template bytes."""

    template_size: tuple[int, int]
    source_size: tuple[int, int]
    match: Callable

    def __call__(self, frame, search_xywh, threshold=0.95):
        return self.match(frame, search_xywh, threshold)


def load_matcher_from_path(path: Path, event: str, name: str):
    """Load one validated template matcher directly from an explicit template PNG path."""
    try:
        import cv2
    except ImportError:
        cv2 = None

    limit = 2 * 1024 * 1024
    with Path(path).open('rb') as stream:
        raw = stream.read(limit + 1)
    if len(raw) > limit:
        raise ValueError('template file too large')
    return _compile_matcher(event, name, raw, cv2)


@lru_cache(maxsize=32)
def _compile_matcher(event, name, raw, cv2):
    import numpy as np

    with Image.open(io.BytesIO(raw)) as image:
        if image.format != "PNG" or min(image.size) < 4 or max(image.size) > 512:
            raise ValueError("invalid template image")
        meta = json.loads(image.info["savemyliver"])
        template = image.convert("RGB")
    if (meta["schema"] != 1 or meta["event"] != event or meta["name"] != name
            or hashlib.sha256(template.tobytes()).hexdigest() != meta["rgb_sha256"]):
        raise ValueError("template identity or pixels changed")
    pixels = np.asarray(template)
    dimensions = meta.get("size")
    if (not isinstance(dimensions, list) or len(dimensions) != 2
            or any(type(n) is not int or n <= 0 for n in dimensions)):
        raise ValueError("invalid template source resolution")
    source_size = tuple(dimensions)
    w, h = template.size
    rx = max(2, w // 2)
    ry = max(2, h // 2)

    def match(frame, search_xywh, threshold=0.95):
        if not 0 < threshold <= 1:
            raise ValueError("threshold must be in (0,1]")
        if isinstance(frame, np.ndarray):
            if frame.ndim != 3 or frame.shape[2] != 3:
                raise ValueError("RGB array frame must have shape (H, W, 3)")
            frame_size = (frame.shape[1], frame.shape[0])
            if frame_size != source_size:
                return {"status": "incompatible_resolution"}
            if len(search_xywh) != 4 or any(type(v) is not int for v in search_xywh):
                raise ValueError("ROI must be four native pixel integers: x,y,width,height")
            roi = CropRegion(*search_xywh)
            roi.validate(frame_size)
            area_arr = frame[roi.y : roi.y + roi.height, roi.x : roi.x + roi.width]
            area_w, area_h = roi.width, roi.height
        else:
            if frame.size != source_size:
                return {"status": "incompatible_resolution"}
            area = crop(frame, search_xywh)
            area_w, area_h = area.width, area.height
            area_arr = np.asarray(area)
        if area_w < w or area_h < h:
            raise ValueError("search area smaller than template")
        if cv2 is not None:
            scores = cv2.matchTemplate(area_arr, pixels, cv2.TM_CCOEFF_NORMED)
            _, best, _, (x, y) = cv2.minMaxLoc(scores)
        else:
            scores = _match_template_numpy(area_arr, pixels)
            flat_idx = int(np.argmax(scores))
            y, x = divmod(flat_idx, scores.shape[1])
            best = float(scores[y, x])
        if best < threshold:
            return {"status": "not_found", "score": best}
        scores[max(0, y - ry):y + ry + 1, max(0, x - rx):x + rx + 1] = -1
        if float(scores.max()) >= threshold:
            return {"status": "ambiguous", "score": best}
        return {"status": "unique", "score": best,
                "xywh": [search_xywh[0] + x, search_xywh[1] + y, w, h]}

    return TemplateMatcher((w, h), source_size, match)


def load_matcher(project, event, name):
    """Pin one validated template for one script run; reload after changing the asset."""
    return load_matcher_from_path(resolve_template_path(project, event, name), event, name)


def find_template(project, event, name, frame, search_xywh, threshold=0.95):
    """One-shot lookup; repeated callers can use load_matcher instead."""
    return load_matcher(project, event, name)(frame, search_xywh, threshold)
