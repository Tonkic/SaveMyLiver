"""Single-use observation receipts. Only the event loop may publish or revoke them."""

import asyncio
import uuid
from dataclasses import dataclass
from typing import Any

from savemyliver.knowledge.preview import MAX_FULL_PNG_BYTES

MAX_ROI_BASE64_BYTES = 256 * 1024


@dataclass(frozen=True)
class ObservedFrame:
    image: Any  # PIL.Image.Image or RegionFrame
    source: dict[str, Any]
    preview_xywh: tuple[int, int, int, int]
    full_size: tuple[int, int]
    captured_monotonic: float
    backend: str  # "yomori" | "evidence"
    target_id: str
    window_id: str
    requested_xywh: list[int] | None
    yomori_queue_epoch: int = 0
    yomori_queue_idle_at_capture: bool = True


class FrameSession:
    def __init__(self):
        self.frames: dict[str, ObservedFrame] = {}
        self.generation = 0
        self.stop_epoch = 0
        self.pending = 0

    def invalidate(self):
        self.frames.clear()
        self.generation += 1
        return self.generation

    def stop(self):
        self.stop_epoch += 1
        self.invalidate()

    def check_stop(self, epoch):
        if epoch != self.stop_epoch:
            raise RuntimeError("operation stopped; observe again")

    def check_current(self, generation):
        if generation != self.generation or self.pending:
            raise RuntimeError("observation superseded or stopped; observe again")

    async def dispatch(self, fn):
        # Cancellation cannot interrupt a blocking HTTP call. Keep the lease until it drains.
        self.pending += 1
        self.invalidate()
        try:
            task = asyncio.create_task(asyncio.to_thread(fn))
            try:
                return await asyncio.shield(task)
            except asyncio.CancelledError:
                while not task.done():
                    try:
                        await asyncio.shield(task)
                    except asyncio.CancelledError:
                        continue
                    except Exception:
                        break
                if not task.cancelled():
                    task.exception()
                raise
        finally:
            self.pending -= 1
            self.invalidate()

    def publish(
        self, generation: int,
        obs: ObservedFrame,
        preview_bytes: bytes,
        preview_mime: str = "image/png",
    ) -> tuple[str, dict[str, Any]]:
        self.check_current(generation)
        if obs.requested_xywh is not None and 4 * ((len(preview_bytes) + 2) // 3) > MAX_ROI_BASE64_BYTES:
            self.frames.clear()
            raise ValueError("preview exceeds 256 KiB in base64; request a smaller ROI")
        if len(preview_bytes) > MAX_FULL_PNG_BYTES:
            self.frames.clear()
            raise ValueError("frame exceeds 8 MiB; request an xywh ROI")
        frame_id = uuid.uuid4().hex
        self.frames.clear()
        self.frames[frame_id] = obs
        receipt = {
            "frame_id": frame_id,
            "xywh": list(obs.preview_xywh),
            "frame_size": list(obs.full_size),
            "window_id": obs.window_id,
            "action_authorized": obs.backend != "evidence",
            "preview_mime": preview_mime,
            "preview_bytes": len(preview_bytes),
            "source": obs.source,
        }
        return frame_id, receipt

    def reviewed(self, ref: str, event: str, xywh: list[int]) -> ObservedFrame:
        obs = self.frames.get(ref)
        if obs is None:
            raise ValueError("unknown or expired observation; observe again")
        if obs.source.get("context", {}).get("event_id") not in (None, event):
            raise ValueError("evidence belongs to another event")
        if len(xywh) != 4:
            raise ValueError("expected x,y,width,height")
        x, y, w, h = xywh
        px, py, pw, ph = obs.preview_xywh
        if not (px <= x < x + w <= px + pw and py <= y < y + h <= py + ph):
            raise ValueError("region outside the preview; observe that region first")
        return obs
