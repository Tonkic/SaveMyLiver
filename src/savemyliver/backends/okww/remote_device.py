"""Process-local remote device override for one OKWW task; never sends local input."""

from __future__ import annotations

import math
import time

from savemyliver.execution.pointer_flags import (
    PTR_BUTTON1,
    PTR_BUTTON2,
    PTR_BUTTON3,
    PTR_DOWN,
    PTR_MOVE,
    PTR_WHEEL,
)

KEY_ROWS = (("1234567890", 0x02), ("qwertyuiop", 0x10), ("asdfghjkl", 0x1E), ("zxcvbnm", 0x2C))
KEYS = {key: (start + index, False) for row, start in KEY_ROWS for index, key in enumerate(row)}
KEYS.update({f"f{index}": (0x3A + index, False) for index in range(1, 11)})
KEYS.update({
    "esc": (0x01, False), "space": (0x39, False), "enter": (0x1C, False),
    "tab": (0x0F, False), "shift": (0x2A, False), "ctrl": (0x1D, False),
    "up": (0x48, True), "down": (0x50, True), "left": (0x4B, True), "right": (0x4D, True),
})
BUTTONS = {"left": PTR_BUTTON1, "right": PTR_BUTTON2, "middle": PTR_BUTTON3}


class OkwwRemoteDevice:
    """Duck-type OKWW's capture and interaction for the executor thread."""

    name = "SaveMyLiver Remote Device"

    def __init__(self, rdp, permit, size, *, timeout=900.0, frame_timeout=5.0, input_transport=None):
        if timeout <= 0 or frame_timeout <= 0:
            raise ValueError("OKWW remote timeouts must be positive")
        self.rdp, self.permit = rdp, permit
        self.input_transport = input_transport or rdp
        self.width, self.height = size
        self.deadline = time.monotonic() + timeout
        self.frame_timeout = frame_timeout
        self.last_observation = None
        self.last_frame_generation = None
        self.fault = None
        self.point = None
        self.keys = set()
        self.buttons = set()
        self.capture = self
        self.native_submit_ms = []
        self.copy_ms = []

    def get_name(self):
        return self.name

    def stop(self, reason):
        if self.fault is None:
            self.fault = reason

    def _check(self):
        if self.fault is not None:
            raise RuntimeError(self.fault)
        if time.monotonic() >= self.deadline or not self.rdp.connected:
            self.stop("remote transport disconnected or OKWW run exceeded its deadline")
            raise RuntimeError(self.fault)

    def connected(self):
        self._check()
        return True

    def should_capture(self):
        return self.connected()

    def clickable(self):
        return self.connected()

    def read_image(self):
        self._check()
        try:
            self.permit()
            previous = self.last_frame_generation
            if not self.rdp.wait_for_new_frame(previous, timeout=self.frame_timeout):
                raise RuntimeError("fresh remote frame did not arrive before timeout")
            captured_generation = self.rdp.frame_generation
            self.permit()
            started = time.monotonic()
            image, copy_ms = self.rdp.capture_image()
            self.permit()
            if image.size != (self.width, self.height):
                raise RuntimeError("remote desktop size changed")
            self.last_frame_generation = captured_generation
            self.last_observation = started
            self.copy_ms.append(copy_ms)
            return image
        except Exception:
            self.stop("remote capture or target verification failed; no retry")
            raise

    def get_frame(self, busy_wait=0):
        import numpy as np

        return np.asarray(self.read_image())[:, :, ::-1].copy()

    def _dispatch(self, send, *args, **kwargs):
        self.permit()
        self._check()
        if self.rdp.remote_size != (self.width, self.height):
            self.stop("remote desktop size changed before input")
            raise RuntimeError(self.fault)
        if self.last_observation is None or time.monotonic() - self.last_observation > 5:
            self.stop("latest OKWW remote observation is missing or expired")
            raise RuntimeError(self.fault)
        try:
            self.native_submit_ms.append(send(*args, **kwargs))
        except Exception:
            self.stop("remote input failed; inspect the target before retrying")
            raise

    def _locate(self, x, y):
        if isinstance(x, bool) or isinstance(y, bool) or not (0 <= x <= self.width and 0 <= y <= self.height):
            raise ValueError(
                f"OKWW pointer coordinates are outside the pinned game frame: "
                f"x={x!r}, y={y!r}, frame={self.width}x{self.height}"
            )
        return min(int(x), self.width - 1), min(int(y), self.height - 1)

    def _mouse(self, flags, point):
        self._dispatch(self.input_transport.send_mouse, flags, *point)
        self.point = point

    def move(self, x, y):
        self._mouse(PTR_MOVE, self._locate(x, y))

    def mouse_down(self, x=-1, y=-1, name=None, key="left"):
        if key not in BUTTONS or self.buttons:
            raise ValueError("unsupported or overlapping OKWW mouse button")
        if not getattr(self.input_transport, "supports_held_mouse", True):
            self.stop("OKWW input transport does not support mouse hold (separate press and release)")
            raise RuntimeError(self.fault)
        if x == y == -1:
            if self.point is None:
                raise ValueError("OKWW mouse_down has no known remote pointer position")
        else:
            self.move(x, y)
        self._mouse(BUTTONS[key] | PTR_DOWN, self.point)
        self.buttons.add(key)

    def _dispatch_release(self, send, *args, check_permit: bool = True, **kwargs):
        """Release a previously pressed input even after fault, timeout, or stale observation."""
        if check_permit:
            try:
                self.permit()
            except (RuntimeError, ValueError, OSError):
                pass
        self.native_submit_ms.append(send(*args, **kwargs))

    def mouse_up(self, key="left"):
        if key in self.buttons:
            point = self.point or (0, 0)
            self._dispatch_release(self.input_transport.send_mouse, BUTTONS[key], *point)
            self.buttons.remove(key)

    @staticmethod
    def _duration(value, maximum):
        if not math.isfinite(value) or not 0 <= value <= maximum:
            raise ValueError("OKWW gesture duration is out of bounds")
        return value

    def click(self, x=-1, y=-1, move_back=False, name=None, move=True, down_time=0.05, key="left"):
        duration = self._duration(down_time, 2)
        former = self.point
        if x == y == -1 and former is not None:
            x, y = former
        point = self._locate(x, y)
        if key not in BUTTONS:
            raise ValueError("unsupported OKWW mouse button")
        high_level = getattr(self.input_transport, "send_click", None)
        if high_level is not None:
            if key == "middle" and getattr(self.input_transport, "supports_timed_middle", False):
                self._dispatch(self.input_transport.send_timed_middle_click, *point, max(150, round(duration * 1000)))
            elif duration > 0.05:
                if not getattr(self.input_transport, "supports_held_mouse", False):
                    self.stop("OKWW timed click requires a held mouse button; ordinary click refused")
                    raise RuntimeError(self.fault)
                self.mouse_down(*point, name=name, key=key)
                try:
                    time.sleep(duration)
                finally:
                    self.mouse_up(key)
            else:
                self._dispatch(high_level, *point, button=key)
            self.point = point
            if move_back and former is not None:
                self._dispatch(self.input_transport.send_mouse, PTR_MOVE, *former)
                self.point = former
            return
        self.mouse_down(*point, name=name, key=key)
        try:
            time.sleep(duration)
        finally:
            self.mouse_up(key)
        if move_back and former is not None:
            self._mouse(PTR_MOVE, former)

    def swipe(self, from_x, from_y, to_x, to_y, duration, settle_time=0):
        duration = self._duration(duration / 1000, 3)
        settle_time = self._duration(settle_time, 1)
        end_x, end_y = self._locate(to_x, to_y)
        self.mouse_down(from_x, from_y)
        steps = max(1, math.ceil(duration / 0.05))
        started = time.monotonic()
        try:
            for i in range(1, steps + 1):
                time.sleep(max(0, started + duration * i / steps - time.monotonic()))
                self.move(round(from_x + (end_x - from_x) * i / steps),
                          round(from_y + (end_y - from_y) * i / steps))
            time.sleep(settle_time)
        finally:
            self.mouse_up()

    def scroll(self, x, y, scroll_amount):
        amount = int(scroll_amount)
        if getattr(self.input_transport, "supports_desktop_input", False):
            if amount != scroll_amount or not -100 <= amount <= 100:
                raise ValueError("OKWW scroll count out of bounds")
            if amount:
                point = self._locate(x, y)
                self._dispatch(self.input_transport.send_scroll, *point, amount)
                self.point = point
            return
        if amount != scroll_amount or not -20 <= amount <= 20:
            raise ValueError("OKWW scroll count out of bounds")
        self.move(x, y)
        delta = (120 if amount > 0 else -120) & 0x1FF
        for _ in range(abs(amount)):
            self._mouse(PTR_WHEEL | delta, self.point)

    @staticmethod
    def _key(key):
        key = key.lower()
        key = {"escape": "esc", "return": "enter", "shift_l": "shift", "ctrl_l": "ctrl"}.get(key, key)
        if key not in KEYS:
            raise ValueError(f"unsupported OKWW remote key: {key}")
        return key

    def _send_key(self, key, down):
        if getattr(self.input_transport, "supports_desktop_input", False):
            send = self.input_transport.send_key_down if down else self.input_transport.send_key_up
            self._dispatch(send, key)
            return
        scan, extended = KEYS[key]
        self._dispatch(self.input_transport.send_key, down=down, scancode=scan, extended=extended)

    def _send_key_release(self, key, *, check_permit: bool = True):
        if getattr(self.input_transport, "supports_desktop_input", False):
            self._dispatch_release(self.input_transport.send_key_up, key, check_permit=check_permit)
            return
        scan, extended = KEYS[key]
        self._dispatch_release(
            self.input_transport.send_key, down=False, scancode=scan, extended=extended, check_permit=check_permit,
        )

    def send_key_down(self, key):
        key = self._key(key)
        if key not in self.keys:
            if self.keys & {"ctrl", "shift"} and key not in set("wasd"):
                raise ValueError("OS shortcut combinations are not supported")
            if key in {"ctrl", "shift"} and self.keys - set("wasd"):
                raise ValueError("OS shortcut combinations are not supported")
            self._send_key(key, True)
            self.keys.add(key)

    def send_key_up(self, key):
        key = self._key(key)
        if key in self.keys:
            self._send_key_release(key)
            self.keys.remove(key)

    def send_key(self, key, down_time=0.02):
        duration = self._duration(down_time, 3)
        high_level = getattr(self.input_transport, "send_key_tap", None)
        if high_level is not None and not getattr(self.input_transport, "supports_desktop_input", False):
            self._dispatch(high_level, self._key(key))
            return
        self.send_key_down(key)
        try:
            time.sleep(duration)
        finally:
            self.send_key_up(key)

    def back(self):
        self.send_key("esc")

    def on_run(self):
        self._check()

    def on_destroy(self):
        for key in tuple(self.keys):
            try:
                if getattr(self.input_transport, "supports_desktop_input", False):
                    self.input_transport.send_key_up(key)
                    continue
                scan, extended = KEYS[key]
                release = getattr(self.input_transport, "release_key", None)
                if release is None:
                    self._send_key_release(key, check_permit=False)
                else:
                    release(scancode=scan, extended=extended)
            except (OSError, RuntimeError, ValueError) as exc:
                self.fault = self.fault or f"input cleanup failed: {exc}"
            finally:
                self.keys.discard(key)
        for key in tuple(self.buttons):
            try:
                release = getattr(self.input_transport, "release_mouse", None)
                if release is None:
                    self._dispatch_release(
                        self.input_transport.send_mouse, BUTTONS[key], *(self.point or (0, 0)), check_permit=False,
                    )
                else:
                    release(BUTTONS[key], *(self.point or (0, 0)))
            except (OSError, RuntimeError, ValueError) as exc:
                self.fault = self.fault or f"input cleanup failed: {exc}"
            finally:
                self.buttons.discard(key)

    def input_text(self, _text):
        self.stop("text entry is disabled for this OKWW remote run")
        raise RuntimeError(self.fault)
