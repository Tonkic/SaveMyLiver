from __future__ import annotations

import hashlib
import importlib
import json
from pathlib import Path

import pytest
from PIL import Image

from savemyliver.backends.okww.combat import CombatDevice
from savemyliver.backends.okww.remote_device import OkwwRemoteDevice
from savemyliver.execution.pointer_flags import PTR_BUTTON1, PTR_DOWN, PTR_MOVE


class FakeRemote:
    connected = True
    remote_size = (32, 24)

    def __init__(self):
        self.events = []
        self.frame_generation = 0
        self.waits = []

    def wait_for_new_frame(self, after_generation, timeout=5.0):
        self.waits.append((after_generation, timeout))
        self.frame_generation = max(self.frame_generation + 1, (after_generation or -1) + 1)
        return True

    def capture_image(self):
        return Image.new("RGB", self.remote_size), 0.1

    def send_key(self, **event):
        self.events.append(event)
        return 0.15

    def send_mouse(self, *event):
        self.events.append(event)
        return 0.15


def test_device_names_do_not_claim_yomori():
    remote = FakeRemote()
    device = OkwwRemoteDevice(remote, lambda: None, remote.remote_size)
    assert device.get_name() == "SaveMyLiver Remote Device"
    combat = CombatDevice(
        type("Ctrl", (), {"expected_size": (32, 24), "remote_size": (32, 24), "connected": True})(),
        lambda: None,
    )
    assert combat.get_name() == "SaveMyLiver RustDeskMCP combat"


def test_press_and_release_use_only_remote_transport():
    remote = FakeRemote()
    device = OkwwRemoteDevice(remote, lambda: None, remote.remote_size)
    device.read_image()
    device.click(20, 10, down_time=0)
    device.send_key("left", down_time=0)
    assert remote.events == [
        (PTR_MOVE, 20, 10), (PTR_BUTTON1 | PTR_DOWN, 20, 10), (PTR_BUTTON1, 20, 10),
        {"down": True, "scancode": 0x4B, "extended": True},
        {"down": False, "scancode": 0x4B, "extended": True},
    ]
    assert not device.buttons and not device.keys


def test_edge_pointer_coordinates_are_clamped_to_last_pixel():
    remote = FakeRemote()
    device = OkwwRemoteDevice(remote, lambda: None, remote.remote_size)
    device.read_image()
    device.click(32, 24, down_time=0)
    assert remote.events[:3] == [
        (PTR_MOVE, 31, 23), (PTR_BUTTON1 | PTR_DOWN, 31, 23), (PTR_BUTTON1, 31, 23),
    ]


def test_mouse_down_without_coordinates_holds_at_last_remote_point():
    remote = FakeRemote()
    device = OkwwRemoteDevice(remote, lambda: None, remote.remote_size)
    device.read_image()
    device.move(20, 10)
    device.mouse_down(-1, -1)
    device.mouse_up()
    assert remote.events == [
        (PTR_MOVE, 20, 10), (PTR_BUTTON1 | PTR_DOWN, 20, 10), (PTR_BUTTON1, 20, 10),
    ]
    assert not device.buttons


def test_mouse_down_without_known_remote_point_sends_nothing():
    remote = FakeRemote()
    device = OkwwRemoteDevice(remote, lambda: None, remote.remote_size)
    device.read_image()
    with pytest.raises(ValueError, match="no known remote pointer position"):
        device.mouse_down(-1, -1)
    assert not remote.events and not device.buttons


@pytest.mark.parametrize("point", [(-1, 10), (33, 10)])
def test_mouse_down_rejects_invalid_explicit_coordinates(point):
    remote = FakeRemote()
    device = OkwwRemoteDevice(remote, lambda: None, remote.remote_size)
    device.read_image()
    device.move(20, 10)
    with pytest.raises(ValueError, match=rf"x={point[0]}, y={point[1]}.*32x24"):
        device.mouse_down(*point)
    assert remote.events == [(PTR_MOVE, 20, 10)]
    assert not device.buttons


def test_read_image_requires_a_new_remote_frame_for_each_observation():
    remote = FakeRemote()
    device = OkwwRemoteDevice(remote, lambda: None, remote.remote_size)
    device.read_image()
    device.read_image()
    assert remote.waits == [(None, 5.0), (1, 5.0)]
    assert device.last_frame_generation == 2


@pytest.mark.parametrize("state", ["unobserved", "stale", "resize", "disconnect"])
def test_input_fault_is_latched_before_sending(state):
    remote = FakeRemote()
    device = OkwwRemoteDevice(remote, lambda: None, remote.remote_size)
    if state != "unobserved":
        device.read_image()
    if state == "stale":
        device.last_observation -= 6
    if state == "resize":
        remote.remote_size = (64, 48)
    if state == "disconnect":
        remote.connected = False
    with pytest.raises(RuntimeError):
        device.send_key("f2", down_time=0)
    assert device.fault and not remote.events
    with pytest.raises(RuntimeError, match=device.fault):
        device.read_image()


def test_guard_change_during_copy_drops_frame():
    remote = FakeRemote()
    responses = iter((None, RuntimeError("window changed")))

    def guard():
        if error := next(responses):
            raise error

    device = OkwwRemoteDevice(remote, guard, remote.remote_size)
    with pytest.raises(RuntimeError, match="window changed"):
        device.read_image()
    assert device.last_observation is None and device.fault


def test_input_cleanup_latches_failure_and_clears_held_state():
    class FailingRemote(FakeRemote):
        def release_key(self, **_event):
            raise RuntimeError("key release failed")

        def release_mouse(self, *_event):
            raise RuntimeError("mouse release failed")

    remote = FailingRemote()
    device = OkwwRemoteDevice(remote, lambda: None, remote.remote_size)
    device.point = (10, 12)
    device.keys.add("f2")
    device.buttons.add("left")
    device.on_destroy()
    assert device.fault == "input cleanup failed: key release failed"
    assert not device.keys and not device.buttons


def test_each_input_rechecks_target_guard():
    remote = FakeRemote()
    checks = []

    def guard():
        checks.append("checked")

    device = OkwwRemoteDevice(remote, guard, remote.remote_size)
    device.read_image()
    device.send_key("f2", down_time=0)
    assert checks == ["checked"] * 5


def test_runtime_profile_check_rejects_drift_and_patch_artifacts(monkeypatch, tmp_path):
    monkeypatch.syspath_prepend(str(Path(__file__).resolve().parents[1] / "tools"))
    mod = importlib.import_module("okww_rustdesk")
    working = tmp_path / "working"
    working.mkdir()
    contents = b"version = 'v3.8.14'\n"
    (working / "config.py").write_bytes(contents)
    profile = tmp_path / "diag.json"
    profile.write_text(
        json.dumps({
            "version": "v3.8.14",
            "sha256": {"config.py": hashlib.sha256(contents).hexdigest()},
            "must_not_exist": ["src/savemyliver_exit_game_mcp.py"],
        }),
        encoding="utf-8",
    )
    assert mod.verify_runtime_profile(working, profile, "v3.8.14")["state"] == "stock_compatible"
    patch = working / "src/savemyliver_exit_game_mcp.py"
    patch.parent.mkdir()
    patch.touch()
    with pytest.raises(RuntimeError, match="unexpected patch artifact"):
        mod.verify_runtime_profile(working, profile, "v3.8.14")
    patch.unlink()
    (working / "config.py").write_bytes(b"changed")
    with pytest.raises(RuntimeError, match="fingerprint mismatch: config.py"):
        mod.verify_runtime_profile(working, profile, "v3.8.14")
