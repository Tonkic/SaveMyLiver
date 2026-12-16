"""Unverified SaveMyLiver micro-skill scaffold for ZZZ 'Cyber Healer' (赛博圣手，出诊！)."""

from __future__ import annotations

from typing import TYPE_CHECKING

if TYPE_CHECKING:
    from savemyliver.orchestration.graph_runner import SkillContext


async def solve_stage_grid(ctx: SkillContext) -> None:
    """Hand off to the Agent until live templates and per-step grid verification are implemented."""
    ctx.handoff(
        "zzz.cyber-healer savemyliver graph scaffold is unverified on live game: observe the "
        "current board fresh, validate against savemyliver.knowledge.grid_route, and capture "
        "static templates before automated execution."
    )
