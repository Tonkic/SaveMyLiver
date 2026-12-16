"""Unverified SaveMyLiver micro-skill scaffold for WW 'Tuantuan Brawl' (团团勇者大乱斗)."""

from __future__ import annotations

from typing import TYPE_CHECKING

if TYPE_CHECKING:
    from savemyliver.orchestration.graph_runner import SkillContext


async def manage_adventure_round(ctx: SkillContext) -> None:
    """Hand off until live templates and shop/round handling are verified."""
    ctx.handoff(
        "ww.tuantuan-brawl savemyliver graph scaffold is unverified on Yomori: "
        "shop items, synthesis popups, and random events shift positions across rounds and "
        "require fresh live observation before automated execution."
    )
