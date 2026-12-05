"""Protocol-neutral remote pointer event bitmask flags."""

from __future__ import annotations

PTR_WHEEL_NEGATIVE = 0x0100
PTR_WHEEL = 0x0200
PTR_WHEEL_HORIZONTAL = 0x0400
PTR_MOVE = 0x0800
PTR_BUTTON1 = 0x1000
PTR_BUTTON2 = 0x2000
PTR_BUTTON3 = 0x4000
PTR_DOWN = 0x8000

__all__ = [
    "PTR_BUTTON1",
    "PTR_BUTTON2",
    "PTR_BUTTON3",
    "PTR_DOWN",
    "PTR_MOVE",
    "PTR_WHEEL",
    "PTR_WHEEL_HORIZONTAL",
    "PTR_WHEEL_NEGATIVE",
]
