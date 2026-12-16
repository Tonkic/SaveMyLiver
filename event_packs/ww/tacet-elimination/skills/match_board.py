"""Unverified SaveMyLiver micro-skill scaffold for WW 'Tacet Elimination' (无音消除)."""

from __future__ import annotations

from typing import TYPE_CHECKING

if TYPE_CHECKING:
    from savemyliver.orchestration.graph_runner import SkillContext


async def play_tacet_board(ctx: SkillContext) -> None:
    """Hand off until live templates and board verification are implemented."""
    ctx.handoff(
        "ww.tacet-elimination savemyliver graph scaffold is unverified on Yomori: "
        "capture static templates, confirm simple-difficulty tab and focus, and verify each drag "
        "with a fresh remote frame before automated execution."
    )
