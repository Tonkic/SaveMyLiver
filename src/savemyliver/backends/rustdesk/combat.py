"""Pinned button edges for the beta.127 combat and daily executor."""

import asyncio
import time
import uuid

from savemyliver.backends.rustdesk.client import RustDeskMcpControl, RustDeskMcpError


class CombatControl(RustDeskMcpControl):
    """Only the unified desktop_input service may own combat inputs."""

    STATIC_SETTLE_SECONDS = 0.05
    POLL_INTERVAL_SECONDS = 0.02
    MAX_STATIC_AGE_MS = 60_000

    def __init__(self, adapter, **kwargs):
        super().__init__(adapter, enable_desktop_input=True, **kwargs)
        self.buttons = {}
        self.owner = None

    async def _observe_next(self, timeout: float) -> None:
        adapter = self.adapter
        adapter.last_frame = None
        if adapter.session is None or adapter.size is None or adapter.peer_id is None:
            raise RustDeskMcpError("RustDesk desktop session is not connected")
        started = time.monotonic()
        deadline = started + timeout
        settle_until = started + min(self.STATIC_SETTLE_SECONDS, timeout)
        while True:
            result = await adapter._request(
                "tools/call",
                {"name": "get_desktop_frame", "arguments": {"session": adapter.session, "display": 0}},
            )
            receipt = adapter._structured(result)
            if (receipt.get("success") is not True or receipt.get("session") != adapter.session
                    or receipt.get("actualSession") != adapter.actual_session or receipt.get("display") != 0):
                raise RustDeskMcpError("RustDesk frame session or display changed")
            stamp = receipt.get("capturedAtMs")
            now_ms = time.time_ns() // 1_000_000
            if type(stamp) is not int or stamp < 0 or now_ms - stamp < -250:
                raise RustDeskMcpError("RustDesk frame capture time is missing, stale or not advancing")
            if adapter._last_capture_ms is not None and stamp < adapter._last_capture_ms:
                raise RustDeskMcpError("RustDesk frame capture time regressed")
            age_ms = max(0, now_ms - stamp)
            advanced = adapter._last_capture_ms is None or stamp > adapter._last_capture_ms
            now = time.monotonic()
            # DXGI Desktop Duplication omits frames when zero pixels change on a static menu.
            static_settled = (
                not advanced
                and stamp == adapter._last_capture_ms
                and age_ms <= self.MAX_STATIC_AGE_MS
                and now >= settle_until
            )
            if (advanced and age_ms <= self.MAX_STATIC_AGE_MS) or static_settled:
                captured_at = now if static_settled else now - min(age_ms, 4000) / 1000
                frame = adapter._read_frame(result, captured_at, stamp)
                if (frame.width, frame.height) != adapter.size:
                    raise RustDeskMcpError("RustDesk desktop size changed")
                adapter._last_capture_ms = stamp
                adapter.last_frame = frame
                return
            remaining = deadline - now
            if remaining <= 0:
                raise RustDeskMcpError("RustDesk frame capture time is missing, stale or not advancing")
            await asyncio.sleep(min(self.POLL_INTERVAL_SECONDS, remaining))

    def wait_for_new_frame(self, after_generation: int | None, timeout: float = 12.0) -> bool:
        if timeout <= 0:
            raise ValueError("frame timeout must be positive")
        if after_generation is not None and after_generation > self._frame_generation:
            self.adapter.last_frame = None
            return False
        self._call(self._observe_next(timeout), timeout=timeout + 2.0)
        frame = self.adapter.last_frame
        if frame is None or (frame.width, frame.height) != self.expected_size:
            self.adapter.last_frame = None
            raise RustDeskMcpError("RustDesk desktop size changed")
        self.remote_size = (frame.width, frame.height)
        self._frame_generation += 1
        return True

    def connect(self, peer_id):
        listed = self._call(self.adapter._request("tools/list")).get("tools", [])
        tool = next((t for t in listed if t.get("name") == "desktop_input"), {})
        props = tool.get("inputSchema", {}).get("properties", {})
        actions = set(props.get("action", {}).get("enum", ()))
        buttons = set(props.get("button", {}).get("enum", ()))
        if not {"button_down", "button_up", "key_down", "key_up", "wheel", "release_all"} <= actions or not {
            "left", "middle", "right"
        } <= buttons:
            raise RustDeskMcpError("Unified desktop_input lacks the button or key edges required for combat")
        state = super().connect(peer_id)
        self.owner = self.adapter.session, self.adapter.actual_session
        if state.get("display") != 0:
            self.disconnect()
            raise RustDeskMcpError("Combat requires display 0")
        return state

    def send_mouse(self, flags, x, y):
        # Positioning the pointer is an input, including before the first press.
        self._ensure_input_lock()
        return super().send_mouse(flags, x, y)

    def button_down(self, button) -> float:
        session, actual, _, _ = self.adapter._desktop_target()
        if self.owner != (session, actual) or button not in {"left", "middle", "right"} or button in self.buttons:
            raise RustDeskMcpError("Invalid, overlapping or retargeted button press")
        started = time.perf_counter()
        self._ensure_input_lock()
        press_id = str(uuid.uuid4())
        # Register before dispatch so uncertain submissions also trigger owner-scoped cleanup.
        self.buttons[button] = press_id
        self.adapter._desktop_owner = self.owner
        self.adapter._desktop_fault = True
        self._call(self.adapter._desktop_input(self.owner, "button_down", button=button, pressId=press_id, holdMs=6000))
        self.adapter._held_buttons[button] = press_id
        self.adapter._desktop_fault = False
        return (time.perf_counter() - started) * 1000

    def button_up(self, button) -> float:
        if button not in self.buttons or self.adapter._desktop_fault:
            raise RustDeskMcpError("No confirmed button press; do not retry")
        started = time.perf_counter()
        self.adapter._desktop_fault = True
        self._call(self.adapter._desktop_input(self.owner, "button_up", pressId=self.buttons[button]))
        del self.buttons[button]
        self.adapter._held_buttons.pop(button, None)
        self.adapter._desktop_fault = False
        return (time.perf_counter() - started) * 1000

    def disconnect(self):
        # Adapter.stop submits release_all to the original owner before unlocking.
        if self.buttons:
            self.adapter._desktop_fault = True
        try:
            super().disconnect()
        finally:
            self.buttons.clear()
