import asyncio
import base64
import hashlib
import io
import json
import time
from concurrent.futures import Future
from dataclasses import replace
from importlib import import_module
from pathlib import Path
from threading import Event
from types import SimpleNamespace

import pytest
from PIL import Image

from savemyliver.backends.okww.remote_device import OkwwRemoteDevice
from savemyliver.backends.rustdesk.client import (
    RustDeskMcpAdapter,
    RustDeskMcpControl,
    RustDeskMcpError,
)
from savemyliver.execution.pointer_flags import PTR_BUTTON1, PTR_DOWN


def png_data() -> str:
    output = io.BytesIO()
    Image.new("RGB", (2, 3), (20, 40, 60)).save(output, format="PNG")
    return base64.b64encode(output.getvalue()).decode("ascii")


class FakeRustDeskAdapter(RustDeskMcpAdapter):
    def __init__(self, **kwargs):
        super().__init__(**kwargs)
        self.calls = []
        self.frame_session = "actual-1"

    async def _request(self, method, params=None):
        self.calls.append((method, params))
        name = params["name"] if params else None
        if name == "open_desktop_session":
            return {
                "structuredContent": {
                    "success": True,
                    "connected": True,
                    "peerId": "113999779",
                    "session": "session-1",
                    "actualSession": "actual-1",
                    "displays": [{"index": 0, "width": 2, "height": 3}],
                }
            }
        if name == "get_desktop_frame":
            while (stamp := time.time_ns() // 1_000_000) <= getattr(self, "stamp", 0):
                await asyncio.sleep(0.001)
            self.stamp = stamp
            return {
                "structuredContent": {
                    "success": True, "session": "session-1", "actualSession": self.frame_session, "display": 0,
                    "capturedAtMs": self.stamp,
                },
                "content": [{"type": "image", "data": png_data()}],
            }
        if name == "unlock_remote_user_input":
            return {"structuredContent": {"success": True, "locked": False}}
        return {"structuredContent": {"success": True}}


def test_endpoint_is_loopback_only():
    assert RustDeskMcpAdapter("http://127.0.0.1:59940/mcp/").url == "http://127.0.0.1:59940/mcp"
    with pytest.raises(ValueError, match="loopback"):
        RustDeskMcpAdapter("http://192.168.1.10:59940/mcp")


def test_connect_observe_act_and_stop():
    async def scenario():
        adapter = FakeRustDeskAdapter()
        state = await adapter.connect("113999779")
        frame = await adapter.observe()
        moved = await adapter.act({"type": "mouse_move", "x": 560, "y": 420})
        await adapter.stop()
        return state, frame, moved, adapter.calls, adapter.stopped

    state, frame, moved, calls, stopped = asyncio.run(scenario())
    assert state["session"] == "session-1"
    assert frame.size == (2, 3)
    assert frame.id
    assert moved["success"] is True
    assert calls[-1][1]["name"] == "unlock_remote_user_input"
    assert stopped


def test_observe_requires_connection():
    with pytest.raises(RustDeskMcpError, match="not connected"):
        asyncio.run(RustDeskMcpAdapter().observe())

def test_capture_reuses_one_png_decode_per_response(monkeypatch):
    opened = []
    original_open = Image.open

    def track_open(*args, **kwargs):
        opened.append(True)
        return original_open(*args, **kwargs)

    monkeypatch.setattr(Image, "open", track_open)
    with RustDeskMcpControl(FakeRustDeskAdapter(read_only=True), size=(2, 3)) as control:
        control.connect("113999779")
        control.wait_for_new_frame(None)
        first, _ = control.capture_image()
        assert first.mode == "RGB"
        first.putpixel((0, 0), (0, 0, 0))
        second, _ = control.capture_image()
        assert second.getpixel((0, 0)) == (20, 40, 60)
        assert len(opened) == 1

        control.wait_for_new_frame(control.frame_generation)
        control.capture_image()
        assert control.frame_generation == 2
        assert len(opened) == 2


def test_truncated_png_is_rejected_before_frame_publication():
    class TruncatedAdapter(FakeRustDeskAdapter):
        async def _request(self, method, params=None):
            payload = await super()._request(method, params)
            if params["name"] == "get_desktop_frame":
                png = base64.b64decode(payload["content"][0]["data"])
                truncated = png[:png.index(b"IDAT") + 5]
                with Image.open(io.BytesIO(truncated)) as image:
                    assert image.size == (2, 3)
                payload["content"][0]["data"] = base64.b64encode(truncated).decode("ascii")
            return payload

    adapter = TruncatedAdapter(read_only=True)
    with RustDeskMcpControl(adapter, size=(2, 3)) as control:
        control.connect("113999779")
        with pytest.raises(RustDeskMcpError, match="invalid PNG"):
            control.wait_for_new_frame(None)
        assert adapter.last_frame is None
        assert control.frame_generation == 0


def test_sync_control_reuses_okww_observation_and_atomic_input():
    adapter = FakeRustDeskAdapter()
    control = RustDeskMcpControl(adapter, size=(2, 3))
    try:
        control.connect("113999779")
        device = OkwwRemoteDevice(control, lambda: None, (2, 3))
        device.read_image()
        device.click(1, 2, down_time=0)
        device.send_key("esc", down_time=0)
    finally:
        control.disconnect()

    names = [params["name"] for method, params in adapter.calls if method == "tools/call"]
    assert names == [
        "open_desktop_session",
        "get_desktop_frame",
        "lock_remote_user_input",
        "mouse_click",
        "keyboard_hotkey",
        "unlock_remote_user_input",
    ]


@pytest.mark.parametrize("mode", ["ok", "unsupported", "wrong_session", "no_frame"])
def test_key_click_chord_uses_pinned_session_without_click_fallback(mode):
    class ChordAdapter(FakeRustDeskAdapter):
        async def _request(self, method, params=None):
            if method == "tools/list":
                return {"tools": [] if mode == "unsupported" else [{"name": "key_click_chord"}]}
            result = await super()._request(method, params)
            if params and params["name"] == "key_click_chord":
                args = params["arguments"]
                assert args == {"session": "session-1", "actualSession": "actual-1",
                                "x": 1, "y": 2, "button": "left", "keys": ["alt", "shift"]}
                return {"structuredContent": {"success": True, "queued": True, **args,
                                              "actualSession": "actual-2" if mode == "wrong_session" else "actual-1"}}
            return result

    adapter = ChordAdapter()
    with RustDeskMcpControl(adapter, size=(2, 3)) as control:
        control.connect("113999779")
        if mode != "no_frame":
            control.wait_for_new_frame(None)
        if mode == "ok":
            control.send_key_click_chord(["alt", "shift"], 1, 2)
        else:
            with pytest.raises(RustDeskMcpError):
                control.send_key_click_chord(["alt", "shift"], 1, 2)
    names = [params["name"] for method, params in adapter.calls if method == "tools/call"]
    assert "mouse_click" not in names
    assert names.count("key_click_chord") == int(mode in {"ok", "wrong_session"})


def test_diagnostic_mouse_hold_pins_session_and_validates_release(monkeypatch):
    token = "a" * 64
    adapter = RustDeskMcpAdapter(hold_token=token)
    adapter.session, adapter.actual_session, adapter.size = "session-1", "actual-1", (2, 3)
    fake = FakeRustDeskAdapter()
    asyncio.run(fake.connect("113999779"))
    asyncio.run(fake.observe())
    adapter.last_frame = fake.last_frame
    received = []
    release = True

    def respond(request):
        received.append(request)
        return json.dumps({"result": {"structuredContent": {
            "success": True, "session": "session-1", "actualSession": "actual-1", "holdMs": 500,
            "pressSubmitted": True, "gameResponseVerified": False, "releaseSubmitted": release,
        }}})

    monkeypatch.setattr(adapter, "_read_response", respond)
    receipt = asyncio.run(adapter.hold_mouse(1, 2, 500))
    assert receipt["releaseSubmitted"] is True
    request, = received
    assert request.unredirected_hdrs == {"X-savemyliver-hold-token": token}
    assert token.encode() not in request.data
    assert b'"actualSession": "actual-1"' in request.data
    release = False
    with pytest.raises(RustDeskMcpError, match="unconfirmed; inspect the target, do not retry"):
        asyncio.run(adapter.hold_mouse(1, 2, 500))


@pytest.mark.parametrize("invalid", ["stale", "duration", "point", "read-only", "no-token"])
def test_diagnostic_mouse_hold_rejects_invalid_request_before_input(invalid):
    adapter = FakeRustDeskAdapter(read_only=invalid == "read-only", hold_token=None if invalid == "no-token" else "a" * 64)
    async def attempt():
        await adapter.connect("113999779")
        await adapter.observe()
        if invalid == "stale":
            adapter.last_frame = replace(adapter.last_frame, captured_at=adapter.last_frame.captured_at - 6)
        await adapter.hold_mouse(2 if invalid == "point" else 1, 2, 1501 if invalid == "duration" else 500)

    with pytest.raises((ValueError, RustDeskMcpError)):
        asyncio.run(attempt())
    assert [params["name"] for _, params in adapter.calls] == ["open_desktop_session", "get_desktop_frame"]


@pytest.mark.parametrize("point", [(-1, -1), (1, 2)])
def test_okww_rustdesk_rejects_held_mouse_before_dispatch(point):
    adapter = FakeRustDeskAdapter()
    with RustDeskMcpControl(adapter, size=(2, 3)) as control:
        control.connect("113999779")
        device = OkwwRemoteDevice(control, lambda: None, (2, 3))
        device.read_image()
        device.click(1, 2, down_time=0)
        before = list(adapter.calls)
        with pytest.raises(RuntimeError, match="does not support mouse hold"):
            device.mouse_down(*point)
        assert adapter.calls == before
        assert not device.buttons and device.point == (1, 2)
        assert device.fault
    assert adapter.calls[-1][1]["name"] == "unlock_remote_user_input"


class FakeButtonAdapter(FakeRustDeskAdapter):
    def __init__(self, failed_event=None):
        super().__init__(hold_token="a" * 64)
        self.failed_event = failed_event

    async def _request(self, method, params=None):
        if method == "tools/list":
            return {"tools": [{"name": "mouse_down"}, {"name": "mouse_up"}]}
        name = params["name"]
        if name not in {"mouse_down", "mouse_up"}:
            return await super()._request(method, params)
        self.calls.append((method, params))
        if self.failed_event == name:
            raise RustDeskMcpError("desktop disconnected")
        flag = "pressSubmitted" if name == "mouse_down" else "releaseSubmitted"
        return {"structuredContent": {
            "success": True, "session": "session-1", "actualSession": "actual-1",
            "pressId": "press-1", flag: True,
        }}


class FakeTimedMiddleAdapter(FakeButtonAdapter):
    async def _request(self, method, params=None):
        if method == "tools/list":
            result = await super()._request(method, params)
            result["tools"].append({"name": "mouse_hold", "inputSchema": {"properties": {
                "button": {"enum": ["left", "middle"]},
            }}})
            return result
        if params["name"] == "mouse_hold":
            self.calls.append((method, params))
            arguments = params["arguments"]
            return {"structuredContent": {
                "success": True, "session": "session-1", "actualSession": "actual-1",
                "button": "middle", "holdMs": arguments["holdMs"], "pressSubmitted": True,
                "releaseSubmitted": self.failed_event != "mouse_hold", "gameResponseVerified": False,
            }}
        return await super()._request(method, params)


@pytest.mark.parametrize(("down_time", "hold_ms"), [(0.01, 150), (0.5, 500)])
def test_okww_timed_middle_click_preserves_duration_and_left_click(down_time, hold_ms):
    adapter = FakeTimedMiddleAdapter()
    with RustDeskMcpControl(adapter, size=(2, 3), enable_held_mouse=True) as control:
        control.connect("113999779")
        device = OkwwRemoteDevice(control, lambda: None, (2, 3))
        device.read_image()
        device.click(1, 2, key="middle", down_time=down_time)
        device.click(1, 2, key="left")
    calls = [entry for _, entry in adapter.calls]
    assert [entry["name"] for entry in calls[-4:]] == [
        "lock_remote_user_input", "mouse_hold", "mouse_click", "unlock_remote_user_input",
    ]
    assert calls[-3]["arguments"] == {
        "session": "session-1", "actualSession": "actual-1", "width": 2, "height": 3,
        "x": 1, "y": 2, "button": "middle", "holdMs": hold_ms,
    }


def test_timed_middle_click_requires_capability_before_input():
    adapter = FakeButtonAdapter()
    with RustDeskMcpControl(adapter, size=(2, 3), enable_held_mouse=True) as control:
        control.connect("113999779")
        with pytest.raises(RustDeskMcpError, match="does not advertise timed middle"):
            control.send_timed_middle_click(1, 2, 50)
    assert [entry["name"] for _, entry in adapter.calls] == ["open_desktop_session", "unlock_remote_user_input"]


def test_timed_middle_click_unconfirmed_release_blocks_input_and_unlocks():
    adapter = FakeTimedMiddleAdapter("mouse_hold")
    with RustDeskMcpControl(adapter, size=(2, 3), enable_held_mouse=True) as control:
        control.connect("113999779")
        control.wait_for_new_frame(None)
        with pytest.raises(RustDeskMcpError, match="hold receipt is unconfirmed"):
            control.send_timed_middle_click(1, 2, 50)
        with pytest.raises(RustDeskMcpError, match="button state is unconfirmed"):
            control.send_click(1, 2)
    assert [entry["name"] for _, entry in adapter.calls[-3:]] == [
        "lock_remote_user_input", "mouse_hold", "unlock_remote_user_input",
    ]



def test_okww_mouse_button_events_allow_observation_before_release():
    adapter = FakeButtonAdapter()
    with RustDeskMcpControl(adapter, size=(2, 3), enable_held_mouse=True) as control:
        control.connect("113999779")
        device = OkwwRemoteDevice(control, lambda: None, (2, 3))
        device.read_image()
        device.click(1, 2, down_time=0)
        device.mouse_down()
        device.read_image()
        device.mouse_up()
    calls = [params for _, params in adapter.calls]
    assert [entry["name"] for entry in calls[-5:]] == [
        "mouse_click", "mouse_down", "get_desktop_frame", "mouse_up", "unlock_remote_user_input",
    ]
    assert calls[-4]["arguments"] == {
        "session": "session-1", "actualSession": "actual-1", "width": 2, "height": 3, "x": 1, "y": 2,
    }
    assert calls[-2]["arguments"] == {"session": "session-1", "actualSession": "actual-1", "pressId": "press-1"}


@pytest.mark.parametrize("failed_event", ["mouse_down", "mouse_up"])
def test_uncertain_button_event_blocks_retry_and_releases_lock(failed_event):
    adapter = FakeButtonAdapter(failed_event)
    with RustDeskMcpControl(adapter, size=(2, 3), enable_held_mouse=True) as control:
        control.connect("113999779")
        control.wait_for_new_frame(None)
        with pytest.raises(RustDeskMcpError, match="disconnected"):
            control.send_mouse(PTR_BUTTON1 | PTR_DOWN, 1, 2)
            control.send_mouse(PTR_BUTTON1, 1, 2)
        with pytest.raises(RustDeskMcpError, match="unconfirmed"):
            control.send_click(1, 2)
    names = [entry["name"] for _, entry in adapter.calls]
    assert names.count(failed_event) == 1
    assert "mouse_click" not in names
    assert names[-1] == "unlock_remote_user_input"


def test_disconnect_releases_confirmed_button_before_unlock():
    adapter = FakeButtonAdapter()
    with RustDeskMcpControl(adapter, size=(2, 3), enable_held_mouse=True) as control:
        control.connect("113999779")
        control.wait_for_new_frame(None)
        control.send_mouse(PTR_BUTTON1 | PTR_DOWN, 1, 2)
    assert [entry["name"] for _, entry in adapter.calls[-2:]] == ["mouse_up", "unlock_remote_user_input"]


def test_disconnect_unlocks_when_mouse_up_response_times_out():
    class SilentReleaseAdapter(FakeButtonAdapter):
        async def _request(self, method, params=None):
            if params and params.get("name") == "mouse_up":
                self.calls.append((method, params))
                await asyncio.Future()
            return await super()._request(method, params)

    adapter = SilentReleaseAdapter()
    adapter.timeout = 0.1
    with (
        pytest.raises(RustDeskMcpError, match="mouse-up timed out"),
        RustDeskMcpControl(adapter, size=(2, 3), enable_held_mouse=True) as control,
    ):
        control.connect("113999779")
        control.wait_for_new_frame(None)
        control.send_mouse(PTR_BUTTON1 | PTR_DOWN, 1, 2)
    assert [entry["name"] for _, entry in adapter.calls[-2:]] == ["mouse_up", "unlock_remote_user_input"]


def test_button_mode_rejects_old_service_before_opening_session():
    adapter = FakeRustDeskAdapter(hold_token="a" * 64)
    with (
        RustDeskMcpControl(adapter, size=(2, 3), enable_held_mouse=True) as control,
        pytest.raises(RustDeskMcpError, match="does not expose independent mouse buttons"),
    ):
        control.connect("113999779")
    assert adapter.calls == [("tools/list", None)]


def test_frame_from_different_session_is_rejected():
    adapter = FakeRustDeskAdapter()
    with RustDeskMcpControl(adapter, size=(2, 3)) as control:
        control.connect("113999779")
        adapter.frame_session = "unexpected-session"
        with pytest.raises(RustDeskMcpError, match="frame session or display changed"):
            control.wait_for_new_frame(None)
        assert control.frame_generation == 0


def test_read_only_adapter_blocks_input_before_http():
    adapter = RustDeskMcpAdapter(read_only=True)
    with pytest.raises(RustDeskMcpError, match="read-only"):
        asyncio.run(adapter._request("tools/call", {"name": "lock_remote_user_input"}))
    assert adapter._request_id == 0


def test_read_only_control_cleanup_does_not_unlock_other_operator():
    adapter = FakeRustDeskAdapter(read_only=True)
    with RustDeskMcpControl(adapter, size=(2, 3)) as control:
        control.connect("113999779")
        control.wait_for_new_frame(None)
        with pytest.raises(RustDeskMcpError, match="read-only"):
            control.send_click(1, 2)
    assert [params["name"] for _, params in adapter.calls] == ["open_desktop_session", "get_desktop_frame"]


def test_okww_rustdesk_inspect_uses_read_only_device(monkeypatch, tmp_path):
    monkeypatch.syspath_prepend(str(Path(__file__).resolve().parents[1] / "tools"))
    controller = import_module("okww_rustdesk")
    monkeypatch.setattr(controller, "SIZE", (2, 3))
    monkeypatch.setattr(controller, "ROOT", tmp_path)
    adapter = FakeRustDeskAdapter(read_only=True)

    def open_adapter(url, *, read_only):
        assert read_only is True
        return adapter

    def submit(fn, *, name, capture, interaction):
        executor.method = capture
        executor.interaction = interaction
        future = Future()
        future.set_result(fn())
        return SimpleNamespace(future=future)

    executor = SimpleNamespace(
        device_manager=SimpleNamespace(interaction=None, capture_method=None),
        trigger_tasks=[], thread=None, submit=submit,
    )
    closed = []

    def load(working, directory, *, expected_version, load_tasks):
        assert expected_version == "v3.8.14"
        assert load_tasks is False
        return SimpleNamespace(task_executor=executor, quit=lambda: closed.append(True), exit_event=Event())

    monkeypatch.setattr(controller, "RustDeskMcpAdapter", open_adapter)
    monkeypatch.setattr(controller, "load_runtime", load)
    row = controller.inspect(tmp_path, tmp_path, "113999779", adapter.url)
    assert row["state"] == "okww_observation_only"
    assert row["input_enabled"] is False
    assert row["game_identity_verified"] is False
    with Image.open(row["frame"]) as image:
        assert image.getpixel((0, 0)) == (20, 40, 60)
    assert closed == [True]
    assert [params["name"] for _, params in adapter.calls] == ["open_desktop_session", "get_desktop_frame"]


@pytest.mark.parametrize("action", ["click", "key"])
@pytest.mark.parametrize("change", [None, "target", "anchor", "post-lock", "receipt", "hash"])
def test_reviewed_step_sends_once_only_for_matching_frame(monkeypatch, tmp_path, action, change):
    tool = "mouse_click" if action == "click" else "keyboard_hotkey"
    monkeypatch.syspath_prepend(str(Path(__file__).resolve().parents[1] / "tools"))
    step = import_module("rustdesk_dualpc")
    monkeypatch.setattr(step, "SIZE", (64, 64))
    monkeypatch.setattr(step, "ROOT", tmp_path)
    monkeypatch.setattr(step, "time", SimpleNamespace(monotonic=step.time.monotonic, sleep=lambda _: None))
    image = Image.new("RGB", (64, 64))
    image.paste("white", (12, 0, 24, 24))
    image.paste("white", (44, 32, 56, 56))
    reference = tmp_path / "review"
    reference.mkdir()
    path = reference / "before.png"
    image.save(path)
    (reference / "summary.json").write_text(json.dumps({
        "state": "observation_only", "transport": "rustdesk-mcp", "peer_id": "113999779",
        "display": [64, 64], "before": str(path),
    }), encoding="utf-8")

    class ReviewedAdapter(FakeRustDeskAdapter):
        frames = 0

        async def _request(self, method, params=None):
            name = params["name"] if params else None
            payload = await super()._request(method, params)
            if name == "open_desktop_session":
                payload["structuredContent"]["displays"] = [{"index": 0, "width": 64, "height": 64}]
            elif name == "get_desktop_frame":
                self.frames += 1
                current = image.copy()
                if change == "target" or (change == "post-lock" and self.frames == 2):
                    current.paste("black", (0, 0, 24, 24))
                if change == "anchor":
                    current.paste("black", (32, 32, 56, 56))
                stream = io.BytesIO()
                current.save(stream, format="PNG")
                payload["content"][0]["data"] = base64.b64encode(stream.getvalue()).decode("ascii")
            elif name == tool and change == "receipt":
                payload["structuredContent"]["success"] = False
            return payload

    adapter = ReviewedAdapter()
    monkeypatch.setattr(step, "RustDeskMcpAdapter", lambda *a, **kw: adapter)
    output = tmp_path / "click"
    digest = "wrong" if change == "hash" else hashlib.sha256(path.read_bytes()).hexdigest()
    intent = ["--x", "14", "--y", "14"] if action == "click" else ["--key", "f2"]
    monkeypatch.setattr(step.sys, "argv", [
        "rustdesk_dualpc.py", action, "--peer-id", "113999779", *intent,
        "--run-dir", str(output), f"--execute-reviewed-{action}", "--reference-run", str(reference),
        "--reference-sha256", digest, "--target-roi", "0", "0", "24", "24",
        "--anchor-roi", "32", "32", "56", "56",
    ])
    if change == "hash":
        with pytest.raises(ValueError, match="SHA-256 mismatch"):
            step.main()
        assert not adapter.calls
        return
    if change is None:
        step.main()
    else:
        with pytest.raises(RuntimeError, match="changed|unconfirmed"):
            step.main()
    names = [params["name"] for _, params in adapter.calls]
    receipt = json.loads((output / "summary.json").read_text(encoding="utf-8"))
    assert names.count(tool) == int(change in (None, "receipt"))
    assert receipt["input_attempted"] == (change in (None, "receipt"))
    assert names[-1] == "unlock_remote_user_input"
    if change is None:
        assert names[names.index(tool) - 1] == "get_desktop_frame"
        assert (output / "after.png").is_file()
        assert receipt["state"] == "requires_visual_review"
    elif change == "receipt":
        assert receipt["state"] == "input_attempt_unconfirmed_do_not_retry"
    else:
        assert receipt["state"] == "stopped_before_input"


class FakeDesktopInputAdapter(FakeRustDeskAdapter):
    supports_input = True
    bad_down_receipt = False
    released = 1

    async def _request(self, method, params=None):
        if method == "tools/list":
            self.calls.append((method, params))
            return {"tools": [{"name": "desktop_input"}] if self.supports_input else []}
        name = params["name"] if params else None
        if name in {"lock_remote_user_input", "desktop_input"}:
            self.calls.append((method, params))
            args = params["arguments"]
            if name == "lock_remote_user_input":
                return {"structuredContent": {**args, "success": True, "locked": True,
                                              "peerId": "113999779", "actualSession": "actual-1"}}
            row = {**args, "success": True, "queued": True}
            if self.bad_down_receipt and args["action"] == "key_down":
                row["actualSession"] = "other-session"
            if args["action"] == "release_all":
                row.update(released=self.released, queued=self.released > 0)
            return {"structuredContent": row}
        return await super()._request(method, params)

    def input_calls(self):
        return [p["arguments"] for _, p in self.calls if p and p["name"] == "desktop_input"]


def test_okww_desktop_input_wheel_and_matching_key_edges():
    adapter = FakeDesktopInputAdapter()
    with RustDeskMcpControl(adapter, size=(2, 3), enable_desktop_input=True) as control:
        control.connect("113999779")
        with pytest.raises(RustDeskMcpError, match="recent frame"):
            control.send_key_down("w")
        dev = OkwwRemoteDevice(control, lambda: None, (2, 3))
        dev.get_frame()
        dev.scroll(1, 2, 100)
        dev.send_key_down("w")
        dev.get_frame()
        dev.send_key_up("w")
        dev.send_key_down("a")
        dev.stop("operator stop")
        dev.on_destroy()
        assert not dev.keys
    wheel, down, up, other_down, other_up = adapter.input_calls()
    assert wheel == {"session": "session-1", "actualSession": "actual-1", "action": "wheel",
                     "x": 1, "y": 2, "steps": 100}
    assert down["action"] == other_down["action"] == "key_down"
    assert down["key"] == "w" and down["holdMs"] == 6000
    assert up["action"] == other_up["action"] == "key_up"
    assert down["pressId"] == up["pressId"] != other_up["pressId"] == other_down["pressId"]
    assert adapter.calls[-1][1]["name"] == "unlock_remote_user_input"


def test_desktop_input_missing_tool_rejects_before_connect():
    adapter = FakeDesktopInputAdapter()
    adapter.supports_input = False
    with (
        RustDeskMcpControl(adapter, size=(2, 3), enable_desktop_input=True) as control,
        pytest.raises(RustDeskMcpError, match="does not expose desktop_input"),
    ):
        control.connect("113999779")
    assert adapter.calls == [("tools/list", None)]


@pytest.mark.parametrize("bad_receipt", [False, True])
def test_desktop_key_cleanup_precedes_unlock_even_if_press_unconfirmed(bad_receipt):
    adapter = FakeDesktopInputAdapter()
    adapter.bad_down_receipt = bad_receipt
    with RustDeskMcpControl(adapter, size=(2, 3), enable_desktop_input=True) as control:
        control.connect("113999779")
        control.wait_for_new_frame(None)
        if bad_receipt:
            with pytest.raises(RustDeskMcpError, match="unconfirmed"):
                control.send_key_down("w")
            with pytest.raises(RustDeskMcpError, match="unconfirmed"):
                control.send_scroll(1, 2, -2)
        else:
            control.send_key_down("w")
    assert [p["action"] for p in adapter.input_calls()] == ["key_down", "release_all"]
    assert adapter.calls[-1][1]["name"] == "unlock_remote_user_input"


def test_desktop_key_cleanup_does_not_claim_release_when_connection_is_gone():
    adapter = FakeDesktopInputAdapter()
    adapter.released = 0
    with (
        pytest.raises(RustDeskMcpError, match="cleanup unconfirmed"),
        RustDeskMcpControl(adapter, size=(2, 3), enable_desktop_input=True) as control,
    ):
        control.connect("113999779")
        control.wait_for_new_frame(None)
        control.send_key_down("w")
    assert adapter.calls[-1][1]["name"] == "unlock_remote_user_input"


@pytest.mark.parametrize("bad_stamp", [None, 1, True, "123", "repeat", "future", "regressed"])
def test_unverified_remote_frame_invalidates_input(bad_stamp):
    class BadFrame(FakeRustDeskAdapter):
        async def _request(self, method, params=None):
            result = await super()._request(method, params)
            if params and params['name'] == 'get_desktop_frame' and self.last_stamp:
                overrides = {"repeat": self.last_stamp, "future": self.last_stamp + 60_000,
                             "regressed": self.last_stamp - 1}
                result["structuredContent"]["capturedAtMs"] = overrides.get(bad_stamp, bad_stamp)
            return result

    adapter = BadFrame()
    adapter.last_stamp = None
    with RustDeskMcpControl(adapter, size=(2, 3)) as control:
        control.connect('113999779')
        control.wait_for_new_frame(None)
        adapter.last_stamp = adapter.stamp
        with pytest.raises(RustDeskMcpError, match='capture time'):
            control.wait_for_new_frame(control.frame_generation)
        with pytest.raises(RustDeskMcpError):
            control.send_key_tap('f')
        assert all(p['name'] != 'keyboard_hotkey' for _, p in adapter.calls)


def test_read_only_legacy_snapshot_has_no_verified_generation():
    class LegacyAdapter(FakeRustDeskAdapter):
        async def _request(self, method, params=None):
            result = await super()._request(method, params)
            if params and params["name"] == "get_desktop_frame":
                del result["structuredContent"]["capturedAtMs"]
            return result

    with RustDeskMcpControl(LegacyAdapter(read_only=True), size=(2, 3)) as control:
        control.connect("113999779")
        assert control.wait_for_new_frame(None)
        assert control.capture_image()[0].size == (2, 3)
        assert control.frame_generation == 0
        with pytest.raises(RustDeskMcpError, match="capture time"):
            control.wait_for_new_frame(0)


def test_future_generation_denies_new_input_and_preserves_key_release():
    adapter = FakeDesktopInputAdapter()
    with RustDeskMcpControl(adapter, size=(2, 3), enable_desktop_input=True) as control:
        control.connect("113999779")
        control.wait_for_new_frame(None)
        control.send_key_down("w")
        assert not control.wait_for_new_frame(control.frame_generation + 1)
        with pytest.raises(RustDeskMcpError, match="recent frame"):
            control.send_click(1, 2)
        control.send_key_up("w")
