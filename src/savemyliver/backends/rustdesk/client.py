"""SaveMyLiver transport adapter for the local RustDeskMCP HTTP endpoint."""

from __future__ import annotations

import asyncio
import base64
import io
import json
import threading
import time
import urllib.error
import urllib.request
import uuid
from dataclasses import dataclass, field
from urllib.parse import urlsplit, urlunsplit

from PIL import Image

from savemyliver.execution.context import Frame
from savemyliver.execution.pointer_flags import PTR_BUTTON1, PTR_DOWN, PTR_MOVE

PROTOCOL_VERSION = "2025-11-25"
_LOOPBACK_HOSTS = {"127.0.0.1", "localhost", "::1"}


MAX_ERROR_BODY_BYTES = 1600
MAX_MCP_RESPONSE_BYTES = 32 * 1024 * 1024


class _NoRedirectHandler(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        if fp is not None:
            fp.close()
        raise RustDeskMcpError(f"RustDeskMCP HTTP {code} redirect is disallowed for loopback endpoint")


_LOCAL_RUSTDESK_OPENER = urllib.request.build_opener(
    urllib.request.ProxyHandler({}),
    _NoRedirectHandler(),
)


class RustDeskMcpError(RuntimeError):
    """Raised when RustDeskMCP rejects a transport or session operation."""


@dataclass(frozen=True)
class RustDeskFrame:
    """A validated PNG returned by RustDeskMCP."""

    png: bytes
    width: int
    height: int
    captured_at: float
    _rgb: Image.Image = field(repr=False, compare=False)
    capture_unix_ms: int | None = None

    def copy_image(self) -> Image.Image:
        """Give callers a mutable copy without re-decoding the validated PNG."""
        return self._rgb.copy()


class RustDeskMcpAdapter:
    """Use one RustDeskMCP desktop session as a SaveMyLiver adapter."""

    def __init__(
        self, url: str = "http://127.0.0.1:59940/mcp", *, timeout: float = 30.0,
        read_only: bool = False, hold_token: str | None = None,
    ) -> None:
        self.url = self._validate_url(url)
        if timeout <= 0:
            raise ValueError("timeout must be positive")
        self.timeout = timeout
        self.read_only = read_only
        if hold_token is not None and (len(hold_token) != 64 or any(c not in "0123456789abcdefABCDEF" for c in hold_token)):
            raise ValueError("RustDesk mouse hold token must be 64 hexadecimal characters")
        self._hold_token = hold_token
        self._supports_timed_middle = False
        self.peer_id: str | None = None
        self.session: str | None = None
        self.actual_session: str | None = None
        self.size: tuple[int, int] | None = None
        self.last_frame: RustDeskFrame | None = None
        self._last_capture_ms: int | None = None
        self._pressed_mouse: tuple[str, str, str] | None = None
        self._button_fault = False
        self._desktop_owner: tuple[str, str] | None = None
        self._held_keys: dict[str, str] = {}
        self._held_buttons: dict[str, str] = {}
        self._desktop_fault = False
        self.stopped = False
        self._request_id = 0

    @staticmethod
    def _validate_url(url: str) -> str:
        parts = urlsplit(url)
        if (
            parts.scheme not in {"http", "https"}
            or parts.hostname not in _LOOPBACK_HOSTS
            or parts.username
            or parts.password
            or parts.query
            or parts.fragment
        ):
            raise ValueError("RustDeskMCP endpoint must be a loopback HTTP(S) URL without credentials/query")
        path = parts.path.rstrip("/") or "/mcp"
        if path != "/mcp":
            raise ValueError("RustDeskMCP endpoint path must be /mcp")
        return urlunsplit((parts.scheme, parts.netloc, "/mcp", "", ""))

    async def _request(self, method: str, params: dict | None = None) -> dict:
        if self.stopped:
            raise RustDeskMcpError("RustDesk adapter stopped")
        if self.read_only and method == "tools/call" and (params or {}).get("name") not in {
            "open_desktop_session", "get_desktop_frame",
        }:
            raise RustDeskMcpError("RustDesk adapter is read-only")
        self._request_id += 1
        message = {"jsonrpc": "2.0", "id": self._request_id, "method": method}
        if params is not None:
            message["params"] = params
        body = json.dumps(message, ensure_ascii=False).encode("utf-8")
        request = urllib.request.Request(
            self.url,
            data=body,
            headers={
                "Accept": "application/json",
                "Content-Type": "application/json",
                "MCP-Protocol-Version": PROTOCOL_VERSION,
            },
            method="POST",
        )
        if method == "tools/call" and (params or {}).get("name") in {"mouse_hold", "mouse_down", "mouse_up"}:
            if self._hold_token is None:
                raise RustDeskMcpError("RustDesk mouse hold requires a local token")
            request.add_unredirected_header("X-SaveMyLiver-Hold-Token", self._hold_token)
        try:
            raw = await asyncio.to_thread(self._read_response, request)
        except urllib.error.HTTPError as exc:
            try:
                detail = exc.read(MAX_ERROR_BODY_BYTES).decode("utf-8", errors="replace")
            finally:
                exc.close()
            raise RustDeskMcpError(f"RustDeskMCP HTTP {exc.code}: {detail[:400]}") from exc
        except (OSError, TimeoutError) as exc:
            raise RustDeskMcpError(f"RustDeskMCP request failed: {exc}") from exc
        try:
            response = json.loads(raw)
        except json.JSONDecodeError as exc:
            raise RustDeskMcpError("RustDeskMCP returned invalid JSON") from exc
        if not isinstance(response, dict):
            raise RustDeskMcpError("RustDeskMCP returned a non-object response")
        if "error" in response:
            raise RustDeskMcpError(str(response["error"]))
        result = response.get("result")
        if not isinstance(result, dict):
            raise RustDeskMcpError("RustDeskMCP response has no result object")
        if result.get("isError") is True:
            raise RustDeskMcpError(self._result_text(result))
        return result

    def _read_response(self, request: urllib.request.Request) -> str:
        with _LOCAL_RUSTDESK_OPENER.open(request, timeout=self.timeout) as response:
            raw = response.read(MAX_MCP_RESPONSE_BYTES + 1)
            if len(raw) > MAX_MCP_RESPONSE_BYTES:
                raise RustDeskMcpError(f"RustDeskMCP response exceeded {MAX_MCP_RESPONSE_BYTES} bytes")
            return raw.decode("utf-8")

    @staticmethod
    def _result_text(result: dict) -> str:
        content = result.get("content", [])
        texts = [item.get("text", "") for item in content if isinstance(item, dict)]
        return " ".join(text for text in texts if text) or "RustDeskMCP tool failed"

    @staticmethod
    def _structured(result: dict) -> dict:
        value = result.get("structuredContent")
        if isinstance(value, dict):
            return value
        for item in result.get("content", []):
            if isinstance(item, dict) and item.get("type") == "text":
                try:
                    value = json.loads(item.get("text", ""))
                except json.JSONDecodeError:
                    continue
                if isinstance(value, dict):
                    return value
        raise RustDeskMcpError("RustDeskMCP tool returned no structured content")

    async def ping(self) -> dict:
        """Probe whether the local RustDeskMCP HTTP server responds."""
        return await self._request("ping")

    async def connect(self, peer_id: str) -> dict:
        if self.session is not None:
            raise RustDeskMcpError("RustDesk adapter is already connected")
        if not peer_id:
            raise ValueError("peer_id is required")
        result = await self._request(
            "tools/call",
            {"name": "open_desktop_session", "arguments": {"id": peer_id}},
        )
        state = self._structured(result)
        if state.get("success") is not True or state.get("connected") is not True:
            raise RustDeskMcpError(f"RustDesk desktop session did not connect: {state}")
        if state.get("needsPassword") is True:
            raise RustDeskMcpError("RustDesk desktop session requires a password")
        if state.get("peerId") != peer_id or not state.get("actualSession") or not state.get("session"):
            raise RustDeskMcpError("RustDesk desktop session identity is invalid")
        displays = state.get("displays")
        if not isinstance(displays, list) or not displays:
            raise RustDeskMcpError("RustDesk desktop session returned no display")
        display = next((entry for entry in displays if entry.get("index") == 0), None)
        if display is None:
            raise RustDeskMcpError("RustDesk desktop session has no display 0")
        size = (int(display["width"]), int(display["height"]))
        self.peer_id = str(state.get("peerId", peer_id))
        self.session = str(state["session"])
        self.actual_session = str(state.get("actualSession", ""))
        self.size = size
        return state

    async def observe(self) -> Frame:
        self.last_frame = None
        if self.session is None or self.size is None or self.peer_id is None:
            raise RustDeskMcpError("RustDesk desktop session is not connected")
        result = await self._request(
            "tools/call",
            {
                "name": "get_desktop_frame",
                "arguments": {"session": self.session, "display": 0},
            },
        )
        receipt = self._structured(result)
        if (receipt.get("success") is not True or receipt.get("session") != self.session
                or receipt.get("actualSession") != self.actual_session or receipt.get("display") != 0):
            raise RustDeskMcpError("RustDesk frame session or display changed")
        # RustDeskMCP stamps the decoded video frame, not the PNG response.
        stamp = receipt.get("capturedAtMs")
        now_ms = time.time_ns() // 1_000_000
        captured_at = time.monotonic()
        if (type(stamp) is int and 0 <= now_ms - stamp <= 5000
                and (self._last_capture_ms is None or stamp > self._last_capture_ms)):
            captured_at -= (now_ms - stamp) / 1000
        elif self.read_only:
            stamp = None  # Snapshot for inspection only; no verified generation.
        else:
            raise RustDeskMcpError("RustDesk frame capture time is missing, stale or not advancing")
        frame = self._read_frame(result, captured_at, stamp)
        if (frame.width, frame.height) != self.size:
            raise RustDeskMcpError("RustDesk desktop size changed")
        if stamp is not None:
            self._last_capture_ms = stamp
        self.last_frame = frame
        return Frame(
            uuid.uuid4().hex,
            f"rustdesk:{self.peer_id}",
            (frame.width, frame.height),
            frame.captured_at,
            "remote-desktop",
        )

    def _read_frame(self, result: dict, captured_at: float, stamp: int | None) -> RustDeskFrame:
        image_data = next(
            (
                item.get("data")
                for item in result.get("content", [])
                if isinstance(item, dict) and item.get("type") == "image" and item.get("data")
            ),
            None,
        )
        if not isinstance(image_data, str):
            raise RustDeskMcpError("RustDeskMCP returned no inline desktop image")

        try:
            png = base64.b64decode(image_data, validate=True)
            with Image.open(io.BytesIO(png)) as image:
                if image.format != "PNG":
                    raise RustDeskMcpError("RustDeskMCP frame is not PNG")
                width, height = image.size
                rgb = image.convert("RGB")
        except RustDeskMcpError:
            raise
        except (ValueError, OSError) as exc:
            raise RustDeskMcpError("RustDeskMCP returned an invalid PNG frame") from exc
        return RustDeskFrame(png, width, height, captured_at, rgb, stamp)

    async def detect(self, target: dict, frame: Frame) -> dict:
        raise RustDeskMcpError("RustDesk adapter does not provide visual detection")

    async def act(self, action: dict) -> dict:
        self._desktop_target()
        action_type = action.get("type")
        if action_type == "mouse_move":
            name = "mouse_move"
            arguments = {"session": self.session, "x": action["x"], "y": action["y"]}
        elif action_type == "mouse_click":
            name = "mouse_click"
            arguments = {
                "session": self.session,
                "x": action["x"],
                "y": action["y"],
                "button": action.get("button", "left"),
                "clicks": action.get("clicks", 1),
            }
        elif action_type == "key_click_chord":
            name = "key_click_chord"
            arguments = {"session": self.session, "actualSession": self.actual_session,
                         "keys": action["keys"], "x": action["x"], "y": action["y"],
                         "button": action.get("button", "left")}
        elif action_type == "keyboard_input":
            name = "keyboard_input"
            arguments = {"session": self.session, "text": action["text"]}
        elif action_type == "keyboard_hotkey":
            name = "keyboard_hotkey"
            arguments = {"session": self.session, "keys": action["keys"]}
        else:
            raise ValueError(f"unsupported RustDesk action: {action_type}")
        result = await self._request("tools/call", {"name": name, "arguments": arguments})
        return self._structured(result)

    def _check_button_fault(self) -> None:
        if self._button_fault:
            raise RustDeskMcpError("RustDesk mouse button state is unconfirmed; inspect the target, do not retry")
        if self._desktop_fault:
            raise RustDeskMcpError("RustDesk desktop input is unconfirmed; stop and inspect, do not retry")

    def _desktop_target(self) -> tuple[str, str, int, int]:
        self._check_button_fault()
        if self.read_only or self.stopped or not self.session or not self.actual_session or not self.size:
            raise RustDeskMcpError("RustDesk desktop input requires a writable, connected session")
        self._require_recent_frame()
        return self.session, self.actual_session, *self.size

    def _require_recent_frame(self) -> None:
        frame = self.last_frame
        if (frame is None or frame.capture_unix_ms is None or (frame.width, frame.height) != self.size
                or time.monotonic() - frame.captured_at > 5):
            raise RustDeskMcpError("RustDesk desktop input requires a recent frame of the connected display")

    async def _desktop_input(self, target: tuple[str, str], action: str, **values) -> dict:
        session, actual = target
        if action not in {"key_up", "button_up", "release_all"}:
            self._require_recent_frame()
        arguments = {"session": session, "actualSession": actual, "action": action, **values}
        result = await self._request("tools/call", {"name": "desktop_input", "arguments": arguments})
        row = self._structured(result)
        released = row.get("released")
        queued = (type(released) is int and 0 <= released <= 8 and row.get("queued") is (released > 0)
                  if action == "release_all" else row.get("queued") is True)
        if row.get("success") is not True or not queued or any(row.get(k) != v for k, v in arguments.items()):
            raise RustDeskMcpError("RustDesk desktop input receipt is unconfirmed; stop and inspect, do not retry")
        return row

    async def scroll(self, x: int, y: int, steps: int) -> None:
        session, actual, width, height = self._desktop_target()
        if (type(x) is not int or type(y) is not int or not (0 <= x < width and 0 <= y < height)
                or type(steps) is not int or not -100 <= steps <= 100 or steps == 0):
            raise ValueError("RustDesk wheel requires in-bounds coordinates and nonzero steps within ±100")
        self._desktop_fault = True
        await self._desktop_input((session, actual), "wheel", x=x, y=y, steps=steps)
        self._desktop_fault = False

    async def press_key(self, key: str, hold_ms: int) -> None:
        session, actual, _, _ = self._desktop_target()
        if not isinstance(key, str) or not key or type(hold_ms) is not int or not 1 <= hold_ms <= 6000:
            raise ValueError("RustDesk key hold requires a key and 1–6000 ms")
        key = key.lower()
        if key in self._held_keys:
            raise RustDeskMcpError("RustDesk key is already held")
        if self._desktop_owner not in (None, (session, actual)):
            raise RustDeskMcpError("RustDesk held key session changed")
        self._desktop_owner = (session, actual)
        press_id = str(uuid.uuid4())
        self._desktop_fault = True
        await self._desktop_input(self._desktop_owner, "key_down", key=key, holdMs=hold_ms, pressId=press_id)
        self._held_keys[key] = press_id
        self._desktop_fault = False

    async def release_key(self, key: str) -> None:
        key = key.lower()
        if self._desktop_owner is None or key not in self._held_keys:
            raise RustDeskMcpError("No confirmed RustDesk key press to release")
        fault = self._desktop_fault
        self._desktop_fault = True
        await self._desktop_input(self._desktop_owner, "key_up", pressId=self._held_keys[key])
        del self._held_keys[key]
        self._desktop_fault = fault

    def _hold_target(self, x: int, y: int) -> tuple[str, str, int, int]:
        self._check_button_fault()
        if self.read_only:
            raise RustDeskMcpError("RustDesk adapter is read-only")
        if self._hold_token is None:
            raise RustDeskMcpError("RustDesk mouse hold requires a local token")
        if self.stopped or not self.session or not self.actual_session or self.size is None:
            raise RustDeskMcpError("RustDesk desktop session is not connected")
        width, height = self.size
        if type(x) is not int or type(y) is not int or not (0 <= x < width and 0 <= y < height):
            raise ValueError("RustDesk mouse hold point is outside the connected display")
        if self._pressed_mouse is not None:
            raise RustDeskMcpError("A RustDesk mouse press is already active")
        self._require_recent_frame()
        return self.session, self.actual_session, width, height

    async def hold_mouse(self, x: int, y: int, hold_ms: int, *, button: str = "left") -> dict:
        """Submit one bounded mouse hold and release in a single request."""
        if button not in ("left", "middle"):
            raise ValueError("RustDesk mouse hold only supports left and middle buttons")
        if button == "middle" and not self._supports_timed_middle:
            raise RustDeskMcpError("RustDesk service does not advertise timed middle-button input")
        if type(hold_ms) is not int or not 1 <= hold_ms <= 1500:
            raise ValueError("RustDesk mouse hold duration must be 1–1500 ms")
        session, actual, width, height = self._hold_target(x, y)
        arguments = {
            "session": session, "actualSession": actual, "width": width, "height": height,
            "x": x, "y": y, "holdMs": hold_ms,
        }
        if button == "middle":
            arguments["button"] = button
        self._button_fault = True
        result = await self._request("tools/call", {"name": "mouse_hold", "arguments": arguments})
        row = self._structured(result)
        if (row.get("success") is not True or row.get("session") != session or row.get("actualSession") != actual
                or row.get("button", "left") != button
                or row.get("holdMs") != hold_ms or row.get("pressSubmitted") is not True
                or row.get("releaseSubmitted") is not True or row.get("gameResponseVerified") is not False):
            raise RustDeskMcpError("RustDesk mouse hold receipt is unconfirmed; inspect the target, do not retry")
        self._button_fault = False
        return row

    async def press_mouse(self, x: int, y: int) -> None:
        session, actual, width, height = self._hold_target(x, y)
        self._button_fault = True
        result = await self._request("tools/call", {"name": "mouse_down", "arguments": {
            "session": session, "actualSession": actual, "width": width, "height": height, "x": x, "y": y,
        }})
        row = self._structured(result)
        press_id = row.get("pressId")
        if (row.get("success") is not True or row.get("session") != session or row.get("actualSession") != actual
                or row.get("pressSubmitted") is not True or not isinstance(press_id, str) or not press_id):
            raise RustDeskMcpError("RustDesk mouse-down receipt is unconfirmed; inspect the target, do not retry")
        self._pressed_mouse = (session, actual, press_id)
        self._button_fault = False

    async def release_mouse(self) -> None:
        press = self._pressed_mouse
        if press is None:
            raise RustDeskMcpError("No confirmed RustDesk mouse press to release")
        session, actual, press_id = press
        self._pressed_mouse = None
        self._button_fault = True
        result = await self._request("tools/call", {"name": "mouse_up", "arguments": {
            "session": session, "actualSession": actual, "pressId": press_id,
        }})
        row = self._structured(result)
        if (row.get("success") is not True or row.get("session") != session or row.get("actualSession") != actual
                or row.get("pressId") != press_id or row.get("releaseSubmitted") is not True):
            raise RustDeskMcpError("RustDesk mouse-up receipt is unconfirmed; inspect the target, do not retry")
        self._button_fault = False

    async def stop(self) -> None:
        error = None
        held_total = len(self._held_keys) + len(self._held_buttons)
        if self._desktop_owner is not None and (held_total > 0 or self._desktop_fault):
            try:
                receipt = await asyncio.wait_for(self._desktop_input(self._desktop_owner, "release_all"),
                                                 timeout=min(self.timeout, 2))
                if receipt["released"] < held_total:
                    raise RustDeskMcpError("not all confirmed inputs could be queued for release")
            except (TimeoutError, RustDeskMcpError) as exc:
                error = RustDeskMcpError(f"RustDesk held input cleanup unconfirmed: {exc}")
        self._held_keys.clear()
        self._held_buttons.clear()
        self._desktop_owner = None
        if self._pressed_mouse is not None:
            try:
                await asyncio.wait_for(self.release_mouse(), timeout=min(self.timeout, 2))
            except TimeoutError as exc:
                error = error or RustDeskMcpError("RustDesk mouse-up timed out; inspect the target, do not retry")
                error.__cause__ = exc
            except RustDeskMcpError as exc:
                error = error or exc
        if self.session is not None and not self.stopped and not self.read_only:
            try:
                await self._request(
                    "tools/call",
                    {
                        "name": "unlock_remote_user_input",
                        "arguments": {"session": self.session},
                    },
                )
            except RustDeskMcpError as exc:
                if error is None:
                    error = exc
        self.stopped = True
        self.session = None
        self.actual_session = None
        self.last_frame = None
        if error is not None:
            raise error


class RustDeskMcpControl:
    """Synchronous control facade for the OKWW executor thread."""

    supports_held_mouse = False
    supports_timed_middle = False

    def __init__(
        self, adapter: RustDeskMcpAdapter, *, size: tuple[int, int] = (1920, 1080), enable_held_mouse: bool = False,
        enable_desktop_input: bool = False,
    ) -> None:
        if enable_held_mouse and (adapter.read_only or adapter._hold_token is None):
            raise ValueError("Held mouse input requires a writable RustDesk adapter and a local token")
        if enable_desktop_input and adapter.read_only:
            raise ValueError("Desktop input requires a writable RustDesk adapter")
        self._enable_desktop_input = enable_desktop_input
        self._enable_held_mouse = enable_held_mouse
        if size[0] <= 0 or size[1] <= 0:
            raise ValueError("RustDesk desktop size must be positive")
        self.adapter = adapter
        self.expected_size = size
        self.remote_size = size
        self._loop = asyncio.new_event_loop()
        self._thread = threading.Thread(target=self._run_loop, name="savemyliver-rustdesk", daemon=True)
        self._started = False
        self._closed = False
        self._frame_generation = 0
        self._input_locked = False

    def _run_loop(self) -> None:
        asyncio.set_event_loop(self._loop)
        self._loop.run_forever()

    def _call(self, operation, *, timeout: float | None = None):
        if self._closed:
            raise RustDeskMcpError("RustDesk control is closed")
        if not self._started:
            self._thread.start()
            self._started = True
        future = asyncio.run_coroutine_threadsafe(operation, self._loop)
        try:
            return future.result(timeout or self.adapter.timeout)
        except TimeoutError as exc:
            future.cancel()
            raise RustDeskMcpError("RustDesk operation timed out") from exc

    @property
    def connected(self) -> bool:
        return self.adapter.session is not None and not self.adapter.stopped

    @property
    def peer_id(self) -> str | None:
        return self.adapter.peer_id

    @property
    def frame_generation(self) -> int:
        return self._frame_generation

    def connect(self, peer_id: str) -> dict:
        if self.connected:
            raise RustDeskMcpError("RustDesk control is already connected; use a new control for another session")
        if self._enable_held_mouse or self._enable_desktop_input:
            listed = self._call(self.adapter._request("tools/list")).get("tools", [])
            tools = {tool.get("name"): tool for tool in listed if isinstance(tool, dict)}
            if self._enable_desktop_input and "desktop_input" not in tools:
                raise RustDeskMcpError("RustDesk service does not expose desktop_input")
        if self._enable_held_mouse:
            if not {"mouse_down", "mouse_up"} <= tools.keys():
                raise RustDeskMcpError("RustDesk service does not expose independent mouse buttons")
            button_schema = tools.get("mouse_hold", {}).get("inputSchema", {}).get("properties", {}).get("button", {})
            self.supports_timed_middle = "middle" in button_schema.get("enum", [])
            self.adapter._supports_timed_middle = self.supports_timed_middle
        state = self._call(self.adapter.connect(peer_id))
        self.remote_size = self.adapter.size or (0, 0)
        if self.remote_size != self.expected_size:
            self.disconnect()
            raise RustDeskMcpError(
                f"RustDesk desktop size {self.remote_size} does not match {self.expected_size}"
            )
        self.supports_held_mouse = self._enable_held_mouse
        return state

    def wait_for_new_frame(self, after_generation: int | None, timeout: float = 5.0) -> bool:
        if timeout <= 0:
            raise ValueError("frame timeout must be positive")
        if after_generation is not None and after_generation > self._frame_generation:
            self.adapter.last_frame = None
            return False
        frame = self._call(self.adapter.observe(), timeout=timeout)
        if frame.size != self.expected_size:
            self.adapter.last_frame = None
            raise RustDeskMcpError("RustDesk desktop size changed")
        self.remote_size = frame.size
        if self.adapter.last_frame is None or self.adapter.last_frame.capture_unix_ms is None:
            if after_generation is not None:
                self.adapter.last_frame = None
                raise RustDeskMcpError("RustDesk frame capture time cannot establish a new generation")
        else:
            self._frame_generation += 1
        return True

    def capture_image(self):
        frame = self.adapter.last_frame
        if not self.connected or frame is None:
            raise RustDeskMcpError("RustDesk desktop frame is unavailable")
        return frame.copy_image(), 0.0

    def _ensure_input_lock(self) -> None:
        self.adapter._check_button_fault()
        if self.adapter.read_only:
            raise RustDeskMcpError("RustDesk adapter is read-only")
        self.adapter._desktop_target()
        if not self._input_locked:
            receipt = self.adapter._structured(self._call(
                self.adapter._request(
                    "tools/call",
                    {"name": "lock_remote_user_input", "arguments": {"session": self.adapter.session}},
                )
            ))
            if self._enable_desktop_input and (receipt.get("success") is not True or receipt.get("locked") is not True
                    or receipt.get("session") != self.adapter.session or receipt.get("peerId") != self.peer_id
                    or receipt.get("actualSession") != self.adapter.actual_session):
                raise RustDeskMcpError("RustDesk input lock identity is unconfirmed")
            self._input_locked = True

    def send_mouse(self, flags: int, x: int, y: int) -> float:
        if self.adapter.read_only:
            raise RustDeskMcpError("RustDesk adapter is read-only")
        started = time.perf_counter()
        if flags == PTR_MOVE:
            self._ensure_input_lock()
            receipt = self._call(self.adapter.act({"type": "mouse_move", "x": int(x), "y": int(y)}))
            if receipt.get("success") is not True:
                raise RustDeskMcpError("RustDesk pointer move receipt is unconfirmed; inspect the target, do not retry")
        elif self.supports_held_mouse and flags == PTR_BUTTON1 | PTR_DOWN:
            self._ensure_input_lock()
            self._call(self.adapter.press_mouse(x, y))
        elif self.supports_held_mouse and flags == PTR_BUTTON1:
            try:
                self._call(self.adapter.release_mouse())
            finally:
                self._input_locked = False
        else:
            raise RustDeskMcpError("RustDesk transport does not support this held mouse input")
        return (time.perf_counter() - started) * 1000

    def send_click(self, x: int, y: int, *, button: str = "left", before_dispatch=None) -> float:
        started = time.perf_counter()
        self._ensure_input_lock()
        if before_dispatch is not None:
            before_dispatch()
        receipt = self._call(
            self.adapter.act(
                {"type": "mouse_click", "x": int(x), "y": int(y), "button": button, "clicks": 1}
            )
        )
        if receipt.get("success") is not True:
            raise RustDeskMcpError("RustDesk click receipt is unconfirmed; inspect the target, do not retry")
        return (time.perf_counter() - started) * 1000

    def send_timed_middle_click(self, x: int, y: int, hold_ms: int) -> float:
        if not self.supports_timed_middle:
            raise RustDeskMcpError("RustDesk service does not advertise timed middle-button input")
        started = time.perf_counter()
        self._ensure_input_lock()
        self._call(self.adapter.hold_mouse(x, y, hold_ms, button="middle"))
        return (time.perf_counter() - started) * 1000

    def send_key_tap(self, key: str, *, before_dispatch=None) -> float:
        if not key:
            raise ValueError("RustDesk key is required")
        started = time.perf_counter()
        self._ensure_input_lock()
        if before_dispatch is not None:
            before_dispatch()
        receipt = self._call(self.adapter.act({"type": "keyboard_hotkey", "keys": [key]}))
        if receipt.get("success") is not True:
            raise RustDeskMcpError("RustDesk key receipt is unconfirmed; inspect the target, do not retry")
        return (time.perf_counter() - started) * 1000

    @property
    def supports_desktop_input(self) -> bool:
        return self._enable_desktop_input and self.connected

    def _require_desktop_input(self) -> None:
        if not self.supports_desktop_input:
            raise RustDeskMcpError("RustDesk desktop_input is not enabled on a connected session")

    def send_scroll(self, x: int, y: int, steps: int) -> float:
        started = time.perf_counter()
        self._require_desktop_input()
        self.adapter._desktop_target()
        self._ensure_input_lock()
        self._call(self.adapter.scroll(x, y, steps))
        return (time.perf_counter() - started) * 1000

    def send_key_down(self, key: str, *, hold_ms: int = 6000) -> float:
        started = time.perf_counter()
        self._require_desktop_input()
        self.adapter._desktop_target()
        self._ensure_input_lock()
        self._call(self.adapter.press_key(key, hold_ms))
        return (time.perf_counter() - started) * 1000

    def send_key_up(self, key: str) -> float:
        started = time.perf_counter()
        self._require_desktop_input()
        self._call(self.adapter.release_key(key))
        return (time.perf_counter() - started) * 1000

    def send_key_click_chord(self, keys: list[str], x: int, y: int, *, button: str = "left",
                             before_dispatch=None) -> float:
        if (not 1 <= len(keys) <= 8 or any(not isinstance(key, str) or not key.strip() for key in keys)
                or button not in {"left", "middle", "right"}):
            raise ValueError("RustDesk chord requires 1–8 keys and a supported mouse button")
        width, height = self.expected_size
        if type(x) is not int or type(y) is not int or not (0 <= x < width and 0 <= y < height):
            raise ValueError("RustDesk chord point is outside the connected display")
        if not self.connected or self.adapter.read_only:
            raise RustDeskMcpError("RustDesk chord requires a writable desktop session")
        listed = self._call(self.adapter._request("tools/list")).get("tools", [])
        if not any(isinstance(tool, dict) and tool.get("name") == "key_click_chord" for tool in listed):
            raise RustDeskMcpError("RustDesk service does not advertise key_click_chord")
        started = time.perf_counter()
        self._ensure_input_lock()
        if before_dispatch is not None:
            before_dispatch()
        receipt = self._call(self.adapter.act(
            {"type": "key_click_chord", "keys": list(keys), "x": x, "y": y, "button": button},
        ))
        if (receipt.get("success") is not True or receipt.get("queued") is not True
                or receipt.get("session") != self.adapter.session
                or receipt.get("actualSession") != self.adapter.actual_session
                or receipt.get("keys") != keys or receipt.get("x") != x or receipt.get("y") != y
                or receipt.get("button") != button):
            raise RustDeskMcpError("RustDesk chord receipt is unconfirmed; inspect the target, do not retry")
        return (time.perf_counter() - started) * 1000

    def disconnect(self) -> None:
        if self._closed:
            return
        try:
            if self._started and self.connected:
                cleanup_timeout = self.adapter.timeout + 2 * min(self.adapter.timeout, 2) + 1
                self._call(self.adapter.stop(), timeout=cleanup_timeout)
        finally:
            self._input_locked = False
            self._closed = True
            if self._started:
                self._loop.call_soon_threadsafe(self._loop.stop)
                self._thread.join(timeout=2)
            if not self._loop.is_running() and not self._loop.is_closed():
                self._loop.close()

    def __enter__(self):
        return self

    def __exit__(self, _type, _value, _traceback) -> None:
        self.disconnect()


__all__ = ["RustDeskFrame", "RustDeskMcpAdapter", "RustDeskMcpControl", "RustDeskMcpError"]
