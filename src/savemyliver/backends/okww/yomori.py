"""Window-bound Yomori capture and leased input for the local OKWW executor."""
from __future__ import annotations

import io
import logging
import time
from uuid import UUID

from PIL import Image

from savemyliver.backends.okww.combat import OBSERVATION_REFRESH_SECONDS, CombatDevice
from savemyliver.backends.yomori.frames import (
    WindowFrameTimeout,
    WindowStream,
    local_frame_rpc,
    supports_frame_format,
)
from savemyliver.backends.yomori.observe import (
    DEFAULT_YOMORI_MCP_URL,
    _observe_image,
    call_mcp,
    extract_structured,
)
from savemyliver.execution.pointer_flags import PTR_MOVE

_log = logging.getLogger(__name__)
# Only this rejection proves that no frame was produced. Never retry transport errors.
_NO_GPU_FRAME = "MCP rejected yomori_window_screenshot: 显存取帧失败，请核对代理版本和窗口：未等到新的窗口 GPU 帧"
_FRAME_ATTEMPTS = 9
_GPU_WAIT_SECONDS = 1.2


class YomoriOkwwControl:
    """Pin one controller, channel, original connection, window and native size for a run."""

    expected_size = (1920, 1080)
    supports_desktop_input = True
    supports_held_mouse = True
    process_exe = "Client-Win64-Shipping.exe"

    def __init__(self, channel_id, permit, *, url=DEFAULT_YOMORI_MCP_URL, execute=False, rpc=call_mcp):
        if not channel_id or channel_id != channel_id.strip():
            raise ValueError("an explicit Yomori channel ID is required")
        self.channel_id, self.url, self.permit = channel_id, url, permit
        self._rpc, self._execute = rpc, execute
        self._identity = None
        self._frame = None
        self._stream = None
        self._protocol = None
        self.frame_generation = None
        self._observed_at = None
        self._lease = None
        self._expires = 0.0
        self._expires_latest = 0.0
        self._held = set()
        self._point = None
        self.fault = None
        self.idle_lease_waits = 0
        self.closed = False
        self.capture_retries = 0

    def configure_frames(self, status):
        self._check()
        if self._identity is not None or self._protocol is not None:
            raise RuntimeError("cannot change frame delivery during an OKWW run")
        self._protocol = status.get("frameProtocol", "legacy")
        if supports_frame_format(status, 'bgra8'):
            if self._rpc is call_mcp:
                self._rpc = local_frame_rpc()
            self._stream = WindowStream(self._rpc, self.url, self.channel_id, self.process_exe,
                                        self.expected_size, control=self._execute)
            return "bgra8"
        return "png"

    @property
    def shared_frames(self):
        return self._stream is not None

    @property
    def remote_size(self):
        return self.expected_size

    @property
    def connected(self):
        return not self.closed and self.fault is None

    def __enter__(self):
        return self

    def __exit__(self, _type, exc, _traceback):
        try:
            self.close()
        except Exception as cleanup:
            if exc is None:
                raise
            exc.add_note(f"Yomori lease release not confirmed: {cleanup}")

    def _check(self):
        if not self.connected:
            raise RuntimeError(self.fault or "Yomori OKWW control is closed")

    def _wait_out_idle_lease(self, deadline):
        # The watchdog invalidates both in-flight GPU delivery and its pending
        # confirmation. Never renew from an old frame or retry a cancellation.
        if self._held:
            raise RuntimeError('cannot retire a lease with held input')
        now = time.monotonic()
        if now < self._expires_latest:
            if deadline is not None and self._expires_latest >= deadline:
                raise RuntimeError('insufficient capture budget for idle lease expiry')
            self.idle_lease_waits += 1
            while now < self._expires_latest:
                time.sleep(min(0.1, self._expires_latest - now))
                self.permit()
                now = time.monotonic()
        if deadline is not None and now >= deadline:
            raise RuntimeError('capture budget exhausted during idle lease expiry')
        self._lease = None
        return now

    def _window_frame(self, began, deadline):
        for attempt in range(1, _FRAME_ATTEMPTS + 1):
            try:
                if self._stream is not None:
                    remaining = None if deadline is None else deadline - began
                    frame, meta = self._stream.read(self.permit, remaining)
                else:
                    args = {"channel_id": self.channel_id, "process_exe": self.process_exe}
                    if self._protocol == "direct_gpu_v1" and self._lease is not None:
                        args["lease_id"] = self._lease
                    result = self._rpc("yomori_window_screenshot", args, url=self.url)
                    frame, meta = _observe_image(result)
                    if meta != extract_structured(result) or meta.get("channelId") != self.channel_id:
                        raise RuntimeError("window frame does not match the requested channel and metadata")
                return frame, meta, began, attempt
            except RuntimeError as exc:
                missing = (isinstance(exc, WindowFrameTimeout) if self.shared_frames else str(exc) == _NO_GPU_FRAME)
                if (not missing or self._protocol != "direct_gpu_v1"
                        or self._identity is None or self._held or deadline is None or attempt == _FRAME_ATTEMPTS):
                    raise
                self.permit()
                now = time.monotonic()
                if now + _GPU_WAIT_SECONDS >= deadline:
                    raise
                # Do not span an idle lease expiry: the watchdog changes the input epoch.
                # No renewals or input here. The next input must acquire on a verified frame.
                # A new shared slot is a new input owner; never reuse the old lease on it.
                if self._lease is not None and (self.shared_frames or self._expires - now <= _GPU_WAIT_SECONDS + 0.3):
                    if self._expires_latest + _GPU_WAIT_SECONDS >= deadline:
                        raise
                    self._wait_out_idle_lease(deadline)
                if self._stream is not None:
                    self._stream.reopen(self.permit)
                _log.warning("OKWW window GPU frame unavailable; retrying capture only (%d/%d)",
                             attempt + 1, _FRAME_ATTEMPTS)
                self.permit()
                began = time.monotonic()
                if began + _GPU_WAIT_SECONDS >= deadline:
                    raise
                self.capture_retries += 1

    def wait_for_new_frame(self, previous, timeout=None):
        self._check()
        try:
            self.permit()
            began = time.monotonic()
            deadline = began + min(timeout, 12) if timeout is not None else None
            if (self.shared_frames and self._lease is not None and not self._held
                    and self._expires - began <= _GPU_WAIT_SECONDS + 0.3):
                began = self._wait_out_idle_lease(deadline)
            frame, meta, began, attempt = self._window_frame(began, deadline)
            generation, binding = meta.get("sessionGeneration"), meta.get("windowBinding")
            if (not isinstance(generation, str) or len(generation) != 32 or UUID(hex=generation).hex != generation
                    or not isinstance(binding, str) or not binding):
                raise RuntimeError("window frame is missing a connection generation or binding")
            size = (meta.get("width"), meta.get("height"))
            if size != self.expected_size or "xywh" in meta:
                raise RuntimeError("OKWW requires the native 1920×1080 window client area")
            identity = generation, binding
            if self._identity is not None and identity != self._identity:
                raise RuntimeError("Yomori connection or window changed during the OKWW run")
            seq, timestamp = meta.get("frameSeq"), meta.get("capturedAtMs")
            if type(seq) is not int or seq <= max(self.frame_generation or 0, previous or 0):
                raise RuntimeError("Yomori window frame sequence is obsolete")
            if type(timestamp) is not int or not 0 <= time.time_ns() // 1_000_000 - timestamp < 5000:
                raise RuntimeError("Yomori window frame is stale or missing its timestamp")
            if self._stream is None:
                with Image.open(io.BytesIO(frame)) as image:
                    if image.format != "PNG" or image.size != size:
                        raise RuntimeError("PNG dimensions disagree with the Yomori window frame")
                    frame = image.convert("RGB")
            now = time.monotonic()
            if now - began >= 5 or (deadline is not None and now >= deadline):
                raise RuntimeError("Yomori window frame arrived too late for input")
            self.permit()
            if attempt > 1:
                _log.info("OKWW verified fresh window frame %d after %d capture retries", seq, attempt - 1)
            self._identity, self._frame = identity, frame
            self.frame_generation, self._observed_at = seq, began
            return True
        except Exception as exc:
            self.fault = f"Yomori capture failed; no fallback: {exc}"
            raise

    def capture_image(self):
        self._check()
        if self._frame is None:
            raise RuntimeError("no verified Yomori window frame")
        started = time.monotonic()
        if self._stream is None:
            image = self._frame.copy()
        else:

            image = Image.fromarray(self._frame[:, :, ::-1].copy())
        return image, (time.monotonic() - started) * 1000

    def _input(self, action, *, frame=False, **fields):
        assert self._identity is not None
        generation, binding = self._identity
        args = {"action": action, "channel_id": self.channel_id, "session_generation": generation, **fields}
        if self._lease is not None:
            args["lease_id"] = self._lease
        if frame:
            args.update(window_binding=binding, frame_seq=self.frame_generation)
        began = time.monotonic()
        meta = extract_structured(self._rpc("yomori_window_input", args, url=self.url))
        if (meta.get("action") != action or meta.get("channelId") != self.channel_id
                or meta.get("sessionGeneration") != generation):
            raise RuntimeError("Yomori input reply does not match the original request")
        if action == "acquire":
            lease = meta.get("leaseId")
            if not isinstance(lease, str) or not lease:
                raise RuntimeError("Yomori did not return a lease ID")
            self._lease = lease
        if action in {"acquire", "renew"}:
            duration = meta.get("leaseMs")
            if type(duration) is not int or not 0 < duration <= 5000:
                raise RuntimeError("Yomori did not return a valid lease duration")
            self._expires = began + duration / 1000
            self._expires_latest = time.monotonic() + duration / 1000 + 0.15
        return (time.monotonic() - began) * 1000

    def _lease_for_input(self):
        if self._observed_at is None:
            raise RuntimeError("input requires a verified Yomori window frame")
        now = time.monotonic()
        if self._lease is not None and now >= self._expires:
            if self._held or now < self._expires_latest:
                raise RuntimeError("Yomori lease elapsed; current input ownership cannot be confirmed")
            # No inputs are held and the old idle lease has expired. Observe before acquiring again.
            self._lease = None
            self.wait_for_new_frame(self.frame_generation)
        elif now - self._observed_at >= OBSERVATION_REFRESH_SECONDS:
            self.wait_for_new_frame(self.frame_generation)
        now = time.monotonic()
        if self._lease is not None and now >= self._expires:
            raise RuntimeError("Yomori lease elapsed while refreshing the window frame")
        if self._lease is None:
            self._input("acquire", frame=True)
        elif self._expires - now <= 2:
            self._input("renew", frame=True)
        if time.monotonic() >= self._expires:
            raise RuntimeError("the Yomori lease expired before input dispatch")

    def _dispatch(self, action, **fields):
        self._check()
        if not self._execute:
            raise RuntimeError("Yomori OKWW control is observation-only")
        try:
            self.permit()
            self._lease_for_input()
            self.permit()
            return self._input(action, frame=True, **fields)
        except Exception as exc:
            self.fault = f"Yomori input failed; do not retry: {exc}"
            raise

    def renew_if_needed(self):
        if self._lease is None or self._expires - time.monotonic() > 2:
            return
        self._check()
        try:
            self.permit()
            self._lease_for_input()
        except Exception as exc:
            self.fault = f"Yomori lease renewal failed; do not retry: {exc}"
            raise

    def _release(self, action, held, **fields):
        self._check()
        if held not in self._held:
            return 0.0
        try:
            ms = self._input(action, **fields)
        except Exception as exc:
            self.fault = f"Yomori release failed; original lease requires cleanup: {exc}"
            raise
        self._held.discard(held)
        return ms

    def send_key_down(self, key):
        ms = self._dispatch("key_down", key=key)
        self._held.add(("key", key))
        return ms

    def send_key_up(self, key):
        return self._release("key_up", ("key", key), key=key)

    def send_mouse(self, flags, x, y):
        if flags != PTR_MOVE:
            raise ValueError("use the paired Yomori mouse actions for button state")
        ms = self._dispatch("move", x=x, y=y)
        self._point = x, y
        return ms

    def button_down(self, button):
        if self._point is None:
            raise RuntimeError("mouse down requires a previously verified Yomori pointer position")
        x, y = self._point
        ms = self._dispatch("mouse_down", button=button, x=x, y=y)
        self._held.add(("button", button))
        return ms

    def button_up(self, button):
        return self._release("mouse_up", ("button", button), button=button)

    def send_scroll(self, x, y, amount):
        if type(amount) is not int or not -100 <= amount <= 100:
            raise ValueError("OKWW scroll count out of bounds")
        ms = 0.0
        while amount:
            step = max(-24, min(24, amount))
            ms += self._dispatch("wheel", x=x, y=y, delta=step)
            amount -= step
        self._point = x, y
        return ms

    def close(self):
        if self.closed:
            return
        self.closed = True
        try:
            if self._lease is not None and (self._held or time.monotonic() < self._expires_latest):
                # Clean up by original lease ID before releasing any frame resources.
                self._input("close")
            self._lease = None
            self._held.clear()
        except Exception as exc:
            if self._stream is not None:
                try:
                    self._stream.close()
                except (OSError, RuntimeError, TypeError, ValueError) as cleanup:
                    exc.add_note(f"Frame stream cleanup also failed: {cleanup}")
            raise
        finally:
            self._frame = None
        if self._stream is not None:
            self._stream.close()


class YomoriOkwwDevice(CombatDevice):
    name = "SaveMyLiver Yomori window"

    def get_frame(self, busy_wait=0):
        if self.rdp.shared_frames:
            self._check()
            try:
                self.permit()
                self.rdp.wait_for_new_frame(self.last_frame_generation, timeout=self.frame_timeout)
                self.permit()
                started = time.monotonic()
                bgr = self.rdp._frame.copy()  # Keep the verified checkpoint independent of callers.
                if bgr.shape != (self.height, self.width, 3):
                    raise RuntimeError("Yomori client size changed")
                self.permit()
                self.last_frame_generation = self.rdp.frame_generation
                self.last_observation = started
                self.copy_ms.append((time.monotonic() - started) * 1000)
            except Exception:
                self.stop("shared capture or target verification failed; no retry")
                raise
            self._renew_holds()
            return bgr

        import numpy as np

        # read_image verifies the next window frame and renews held inputs. Convert
        # into independent BGR storage without a negative-stride NumPy copy.
        return np.asarray(self.read_image())[:, :, ::-1].copy()

    def mouse_down(self, x=-1, y=-1, name=None, key="left"):
        if (x, y) == (-1, -1) and self.point is None:
            # An unpositioned combat click cannot borrow the Windows desktop cursor.
            x, y = self.width // 2, self.height // 2
        super().mouse_down(x, y, name=name, key=key)

    def _renew_holds(self):
        if self.armed:
            # Keep the lease alive without key-up/key-down pulses.
            self.rdp.renew_if_needed()
