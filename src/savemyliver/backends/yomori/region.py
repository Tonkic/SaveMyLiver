"""Read a Yomori ROI without losing its origin in the native frame."""

import io
from dataclasses import dataclass

from PIL import Image

from savemyliver.backends.yomori.observe import DEFAULT_YOMORI_MCP_URL, observe_channel
from savemyliver.knowledge.geometry import CropRegion

MAX_OBSERVATION_PNG_BYTES = 16 * 1024 * 1024


@dataclass(frozen=True)
class RegionFrame:
    image: Image.Image
    origin: tuple[int, int]
    size: tuple[int, int]

    def crop(self, box):
        x, y = self.origin
        left, top, right, bottom = box
        if not (x <= left < right <= x + self.image.width and y <= top < bottom <= y + self.image.height):
            raise ValueError("requested pixels are outside the observed region")
        return self.image.crop((left - x, top - y, right - x, bottom - y))


def verify_channel_identity(channel: str, meta: dict) -> None:
    """Fail closed when a specific channel was requested and metadata does not confirm it."""
    needle = channel.strip().casefold()
    if not needle:
        return
    candidates = {
        str(meta.get(field, "")).strip().casefold()
        for field in ("channelId", "channelName", "channelUser", "user")
        if meta.get(field)
    }
    if not candidates or needle not in candidates:
        raise ValueError("unexpected observation channel")


def observe_pixels(channel: str, xywh, *, url: str = DEFAULT_YOMORI_MCP_URL):
    """Return a coordinate-aware frame, preview PNG bytes, and source metadata."""
    if len(xywh) != 4 or any(type(n) is not int for n in xywh):
        raise ValueError("xywh must contain four integers")
    roi = CropRegion(*xywh)
    raw, meta = observe_channel(channel, xywh=list(xywh), url=url)
    verify_channel_identity(channel, meta)
    if len(raw) > MAX_OBSERVATION_PNG_BYTES:
        raise ValueError("observation PNG exceeds byte limit")
    remote = "frameSize" in meta or "xywh" in meta
    size = meta.get("frameSize") if remote else [meta.get("width"), meta.get("height")]
    if not isinstance(size, list) or len(size) != 2 or any(type(n) is not int or n <= 0 for n in size) or size[0] * size[1] > 16_000_000:
        raise ValueError("invalid source dimensions")
    roi.validate(tuple(size))
    with Image.open(io.BytesIO(raw)) as opened:
        if opened.format != "PNG" or opened.size != (meta.get("width"), meta.get("height")):
            raise ValueError("invalid observation PNG")
        if remote:
            if meta.get("xywh") != list(xywh) or opened.size != (roi.width, roi.height):
                raise ValueError("server returned a different region")
            patch = opened.convert("RGB")
        else:
            patch = opened.crop(roi.box).convert("RGB")
            out = io.BytesIO()
            patch.save(out, format="PNG")
            raw = out.getvalue()
    return RegionFrame(patch, (roi.x, roi.y), tuple(size)), raw, meta
