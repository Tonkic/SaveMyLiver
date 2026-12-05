"""Read a Yomori ROI without losing its origin in the native frame."""

import io
from dataclasses import dataclass

from PIL import Image

from savemyliver.backends.yomori.observe import CropRegion, observe_channel


@dataclass(frozen=True)
class RegionFrame:
    image: Image.Image
    origin: tuple[int, int]
    size: tuple[int, int]

    def crop(self, box):
        x, y = self.origin
        l, t, r, b = box
        if not (x <= l < r <= x + self.image.width and y <= t < b <= y + self.image.height):
            raise ValueError("requested pixels are outside the observed region")
        return self.image.crop((l - x, t - y, r - x, b - y))


def observe_pixels(channel: str, xywh):
    """Return a coordinate-aware frame, preview PNG bytes, and source metadata."""
    if len(xywh) != 4 or any(type(n) is not int for n in xywh):
        raise ValueError("xywh must contain four integers")
    roi = CropRegion(*xywh)
    raw, meta = observe_channel(channel, xywh=list(xywh))
    if channel and meta.get("channelId"):
        needle = channel.strip().casefold()
        candidates = {
            str(meta.get("channelId", "")).casefold(),
            str(meta.get("channelName", "")).casefold(),
        }
        if needle not in candidates and not any(c and c == needle for c in candidates):
            raise ValueError("unexpected observation channel")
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
