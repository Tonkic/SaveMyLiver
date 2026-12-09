"""Beta.127 combat, daily and event device on a pinned CombatControl, without local input."""

import math
import time

from savemyliver.backends.okww.remote_device import BUTTONS, KEYS, OkwwRemoteDevice

DESKTOP_KEYS = set(KEYS) | {
    "alt", "backspace", "f11", "f12", "delete", "insert", "home", "end", "pageup", "pagedown",
}
KEY_ALIASES = {
    "escape": "esc", "return": "enter",
    "lshift": "shift", "rshift": "shift", "shift_l": "shift", "shift_r": "shift",
    "lctrl": "ctrl", "rctrl": "ctrl", "ctrl_l": "ctrl", "ctrl_r": "ctrl",
    "control": "ctrl", "lcontrol": "ctrl", "rcontrol": "ctrl",
    "lalt": "alt", "ralt": "alt", "alt_l": "alt", "alt_r": "alt",
    "del": "delete", "ins": "insert", "page_up": "pageup", "page_down": "pagedown",
}
HOLD_RENEW_SECONDS = 3.5
OBSERVATION_REFRESH_SECONDS = 3.5
UI_MOVE_SETTLE_SECONDS = 0.05
MIDDLE_CLICK_MIN_SECONDS = 0.15
UI_CLICK_MIN_SECONDS = 0.06
COMBAT_CLICK_MIN_SECONDS = 0.04


class _CombatClientFacade:
    """Minimal client facade for tasks that call interaction.client.release_all()."""

    def __init__(self, device: "CombatDevice") -> None:
        self._device = device

    def release_all(self) -> None:
        self._device.release_all()


class CombatDevice(OkwwRemoteDevice):
    is_remote = True
    name = "SaveMyLiver RustDeskMCP combat"

    def __init__(self, control, permit, *, timeout=300):
        super().__init__(control, permit, control.expected_size, timeout=timeout, frame_timeout=12)
        self.size = control.expected_size
        self._size = control.expected_size
        self.reader = control
        self.client = _CombatClientFacade(self)
        self.exit_event = None
        self.armed = False
        self.attempts = 0
        self._key_held_since: dict[str, float] = {}
        self._button_held_since: dict[str, float] = {}

    def clickable(self) -> bool:
        if not self.armed or not self.connected() or self.fault is not None:
            return False
        try:
            self.permit()
            self._check()
        except (RuntimeError, ValueError, OSError):
            return False
        return True

    def release_all(self) -> None:
        for button in list(self.buttons):
            self.mouse_up(key=button)
        for key in list(self.keys):
            self.send_key_up(key)

    def close(self):
        self.on_destroy()

    def _dispatch(self, send, *args, **kwargs):
        if not self.armed:
            raise RuntimeError("combat device is not armed")
        if (
            self.last_observation is not None
            and time.monotonic() - self.last_observation > OBSERVATION_REFRESH_SECONDS
        ):
            self._refresh_observation()
        def checked(*a, **kw):
            self.attempts += 1
            return send(*a, **kw)
        super()._dispatch(checked, *args, **kwargs)

    def _refresh_observation(self):
        self._check()
        try:
            self.permit()
            previous = self.last_frame_generation
            if not self.rdp.wait_for_new_frame(previous, timeout=self.frame_timeout):
                raise RuntimeError("fresh remote frame did not arrive before timeout")
            captured_generation = self.rdp.frame_generation
            self.permit()
            started = time.monotonic()
            adapter = getattr(self.rdp, "adapter", None)
            cached = getattr(adapter, "last_frame", None) if adapter is not None else None
            if cached is not None:
                size = (cached.width, cached.height)
            else:
                image, copy_ms = self.rdp.capture_image()
                size = image.size
                self.copy_ms.append(copy_ms)
            if size != (self.width, self.height):
                raise RuntimeError("remote desktop size changed")
            self.permit()
            self.last_frame_generation = captured_generation
            self.last_observation = started
        except Exception:
            self.stop("remote capture or target verification failed; no retry")
            raise

    @staticmethod
    def _key(key):
        normalized = KEY_ALIASES.get(str(key).lower(), str(key).lower())
        if normalized not in DESKTOP_KEYS:
            raise ValueError(f"unsupported OKWW combat key: {key}")
        return normalized

    def _renew_holds(self):
        if not self.armed or (not self._key_held_since and not self._button_held_since):
            return
        now = time.monotonic()
        if not any(now - since >= HOLD_RENEW_SECONDS
                   for since in (*self._key_held_since.values(), *self._button_held_since.values())):
            return
        self.permit()
        self._check()
        for key, since in list(self._key_held_since.items()):
            if key in self.keys and now - since >= HOLD_RENEW_SECONDS:
                self._key_held_since.pop(key, None)
                self.rdp.send_key_up(key)
                self.keys.discard(key)
                self._dispatch(self.rdp.send_key_down, key)
                self.keys.add(key)
                self._key_held_since[key] = time.monotonic()
        for button, since in list(self._button_held_since.items()):
            if button in self.buttons and now - since >= HOLD_RENEW_SECONDS:
                self._button_held_since.pop(button, None)
                self.rdp.button_up(button)
                self.buttons.discard(button)
                self._dispatch(self.rdp.button_down, button)
                self.buttons.add(button)
                self._button_held_since[button] = time.monotonic()

    def read_image(self):
        image = super().read_image()
        self._renew_holds()
        return image

    def get_frame(self, busy_wait=0):
        import numpy as np

        adapter = getattr(self.rdp, "adapter", None)
        if adapter is None or not hasattr(adapter, "last_frame"):
            return super().get_frame(busy_wait=busy_wait)
        self._check()
        try:
            self.permit()
            previous = self.last_frame_generation
            if not self.rdp.wait_for_new_frame(previous, timeout=self.frame_timeout):
                raise RuntimeError("fresh remote frame did not arrive before timeout")
            captured_generation = self.rdp.frame_generation
            self.permit()
            started = time.monotonic()
            cached = adapter.last_frame
            if cached is None or (cached.width, cached.height) != (self.width, self.height):
                raise RuntimeError("remote desktop size changed")
            rgb_view = np.asarray(cached._rgb)
            try:
                import cv2

                bgr = cv2.cvtColor(rgb_view, cv2.COLOR_RGB2BGR)
            except ImportError:
                bgr = rgb_view[:, :, ::-1].copy()
            copy_ms = (time.monotonic() - started) * 1000
            self.permit()
            self.last_frame_generation = captured_generation
            self.last_observation = started
            self.copy_ms.append(copy_ms)
        except Exception:
            self.stop("remote capture or target verification failed; no retry")
            raise
        self._renew_holds()
        return bgr

    def send_key_down(self, key):
        key = self._key(key)
        if (key == "alt" and self.keys - {"alt"}) or ("alt" in self.keys and key != "alt"):
            raise ValueError("Alt is supported only for a remote pointer action")
        was_held = key in self.keys
        if not was_held and not getattr(self.input_transport, "supports_desktop_input", False) and key not in KEYS:
            raise ValueError(f"unsupported OKWW remote key: {key}")
        super().send_key_down(key)
        if not was_held and key in self.keys:
            self._key_held_since[key] = time.monotonic()

    def mouse_down(self, x=-1, y=-1, name=None, key="left"):
        if key not in BUTTONS or key in self.buttons:
            raise ValueError("unsupported or overlapping combat button")
        if (x, y) != (-1, -1):
            self.move(x, y)
            self._pause(UI_MOVE_SETTLE_SECONDS)
        self._dispatch(self.rdp.button_down, key)
        self.buttons.add(key)
        self._button_held_since[key] = time.monotonic()

    def mouse_up(self, name=None, key="left"):
        if key in self.buttons:
            self._button_held_since.pop(key, None)
            self.rdp.button_up(key)  # A release targets the original press even after STOP.
            self.buttons.remove(key)

    def click(self, x=-1, y=-1, move_back=False, name=None, move=True, down_time=.05, key="left"):
        duration = self._duration(down_time, 2)
        positioned = move and (x, y) != (-1, -1)
        if key == "middle":
            minimum = MIDDLE_CLICK_MIN_SECONDS
        else:
            minimum = UI_CLICK_MIN_SECONDS if positioned else COMBAT_CLICK_MIN_SECONDS
        if duration > 0:
            duration = max(minimum, duration)
        former = self.point
        if move_back and move and former is None:
            raise RuntimeError("cannot restore an unknown pointer position")
        self.mouse_down(x if move else -1, y if move else -1, key=key)
        try:
            self._pause(duration)
        finally:
            self.mouse_up(key=key)
        if move and move_back and former is not None:
            self.move(*former)

    def swipe(self, from_x, from_y, to_x, to_y, duration, settle_time=0):
        # Task.swipe converts seconds to integer ms (>=10); NativeActivity tasks pass float seconds (<10).
        raw_seconds = duration / 1000.0 if duration >= 10 else float(duration)
        seconds = self._duration(raw_seconds, 5)
        settle = self._duration(settle_time, 2)
        start_x, start_y = self._locate(from_x, from_y)
        end_x, end_y = self._locate(to_x, to_y)
        self.mouse_down(start_x, start_y)
        steps = max(1, math.ceil(seconds / 0.04))
        started = time.monotonic()
        try:
            for i in range(1, steps + 1):
                remaining = started + seconds * i / steps - time.monotonic()
                if remaining > 0:
                    self._pause(remaining)
                self.move(
                    round(start_x + (end_x - start_x) * i / steps),
                    round(start_y + (end_y - start_y) * i / steps),
                )
            if settle > 0:
                self._pause(settle)
        finally:
            self.mouse_up()

    def _pause(self, duration):
        until = time.monotonic() + duration
        while (remaining := until - time.monotonic()) > 0:
            self.permit()
            self._check()
            self._renew_holds()
            time.sleep(min(.025, remaining))

    def send_key_up(self, key):
        key = self._key(key)
        if key in self.keys:
            self._key_held_since.pop(key, None)
            self.rdp.send_key_up(key)
            self.keys.remove(key)

    def send_key(self, key, down_time=.02):
        duration = self._duration(down_time, 3)
        if duration > 0:
            duration = max(COMBAT_CLICK_MIN_SECONDS, duration)
        self.send_key_down(key)
        try:
            self._pause(duration)
        finally:
            self.send_key_up(key)

    def on_destroy(self):
        # The control's outer context owns final release_all and unlock, even on exception.
        self.armed = False
        self._key_held_since.clear()
        self._button_held_since.clear()


def single_battle(task, device, checkpoint, *, execute=False):
    """Begin only at a recognized enemy; never call a farming or reward loop."""
    task.next_frame()
    party = bool(task.in_team()[0])
    enemy = party and bool(task.has_target() or task.check_health_bar())
    old_reward = party and bool(task.find_treasure_icon() or task.find_f_with_claim_text())
    checkpoint("before")
    if not execute:
        return {"party": party, "enemy": enemy, "reward_present": old_reward, "input_attempts": device.attempts}
    if not party or not enemy or old_reward:
        raise RuntimeError("single battle requires an active party, enemy and no pre-existing reward")
    device.permit()
    device.armed = True
    try:
        entered = task.combat_once(wait_combat_time=8, raise_if_not_found=True, target=False)
    finally:
        device.armed = False
    task.next_frame()
    checkpoint("after")
    reward = bool(task.find_treasure_icon() or task.find_f_with_claim_text())
    return {"entered": bool(entered), "input_attempts": device.attempts, "new_reward_visible": reward,
            "outcome": "reward_visible" if entered and device.attempts and reward else "unconfirmed"}
