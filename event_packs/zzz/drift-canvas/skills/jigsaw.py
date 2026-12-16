"""Draft micro-skill scaffold for ZZZ 'Drift Canvas' (修复吧！漂流画集)."""

from __future__ import annotations

from typing import TYPE_CHECKING

if TYPE_CHECKING:
    from savemyliver.orchestration.graph_runner import SkillContext


async def solve_puzzle_board(ctx: SkillContext) -> None:
    """Hand off to the Agent until live templates and IMAGE-vs-PUZZLE board matching are verified."""
    ctx.handoff(
        "zzz.drift-canvas is an unverified draft scaffold: capture live static templates and "
        "confirm IMAGE-vs-PUZZLE grid dimensions/centers before executing tile swaps."
    )
