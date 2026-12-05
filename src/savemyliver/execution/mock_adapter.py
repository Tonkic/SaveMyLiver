"""Simulated input for the built-in challenge; never connects to a game backend."""

import time
import uuid

from savemyliver.execution.context import Frame


class MockAdapter:
    def __init__(self, window_id="mock:hsr", size=(1920, 1080)):
        self.window_id, self.size = window_id, size
        self.scene = "event_menu"
        self.stopped = False

    async def observe(self):
        return Frame(uuid.uuid4().hex, self.window_id, self.size, time.monotonic(), self.scene)

    async def detect(self, target, frame):
        found = target == {"type": "text", "value": "开始挑战"} and self.scene == "event_menu"
        return {"found": found, "target": "start" if found else None}

    async def act(self, action):
        if self.stopped:
            raise RuntimeError("mock backend stopped")
        if action.get("type") != "click_target" or action.get("target") != "start":
            raise ValueError("unsupported mock action")
        self.scene = "challenge_complete"
        return {"success": True, "simulated": True}

    async def stop(self):
        self.stopped = True
