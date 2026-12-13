"""Pixel decoding and model previews; callers keep the original lossless frame."""

import io
from typing import Any

from PIL import Image

from savemyliver.backends.yomori.region import RegionFrame

MAX_FULL_PNG_BYTES = 8 * 1024 * 1024
MAX_OBSERVATION_PIXELS = 16_000_000
DEFAULT_PREVIEW_JPEG_QUALITY = 88


def frame_to_pil(image_obj: Any) -> Image.Image:
    return image_obj.image if isinstance(image_obj, RegionFrame) else image_obj


def decode_frame(raw, meta):
    if len(raw) > MAX_FULL_PNG_BYTES:
        raise ValueError("frame exceeds 8 MiB; request an xywh ROI")
    with Image.open(io.BytesIO(raw)) as opened:
        if opened.format != "PNG":
            raise ValueError("invalid observation PNG")
        if opened.width * opened.height > MAX_OBSERVATION_PIXELS:
            raise ValueError("observation image pixel limit exceeded")
        meta_w, meta_h = meta.get("width"), meta.get("height")
        if (meta_w is not None or meta_h is not None) and opened.size != (meta_w, meta_h):
            raise ValueError("observation PNG dimensions disagree with metadata")
        rgb = opened.convert("RGB")
    return rgb


def thumbnail(image, max_side, quality):
    small = frame_to_pil(image).copy()
    small.thumbnail((max_side, max_side), Image.Resampling.LANCZOS)
    data, mime = encode_model_preview(small, b"", is_roi=False, jpeg_quality=quality)
    return data, mime, small.size


def encode_model_preview(
    image_obj: Any,
    raw_png: bytes,
    *,
    is_roi: bool,
    lossless: bool = False,
    jpeg_quality: int = DEFAULT_PREVIEW_JPEG_QUALITY,
) -> tuple[bytes, str]:
    """Encode an AI-facing preview without degrading local lossless frames.

    Small ROI crops and explicit ``lossless=True`` requests remain pixel-exact PNG.
    Full-frame previews use native-resolution 4:4:4 JPEG (``subsampling=0``) so UI
    text stays crisp while shrinking payloads ~6-10x.
    """
    if is_roi or lossless:
        return raw_png, "image/png"
    buf = io.BytesIO()
    frame_to_pil(image_obj).convert("RGB").save(
        buf,
        format="JPEG",
        quality=jpeg_quality,
        subsampling=0,
    )
    jpeg_bytes = buf.getvalue()
    if raw_png and len(raw_png) <= len(jpeg_bytes):
        return raw_png, "image/png"
    return jpeg_bytes, "image/jpeg"
