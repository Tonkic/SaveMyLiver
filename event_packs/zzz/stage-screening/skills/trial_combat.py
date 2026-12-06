"""High-speed micro-skill for Zenless Zone Zero 'Stage Screenings' (台前试镜) agent trials.

Generalizes the shared two-phase loop of ZZZ character trial stages:
1. Guided tutorial stages (auto-close idle '战斗引导' popups, probe generic move sequences,
   and cleanly hand off to the Agent when character-specific tutorial objectives stall).
2. Live combat clear phase ('击败敌人: X/Y') with skill-ready HUD checks (Q/E/Space),
   periodic forward approach to prevent whiffing distant enemies, and multi-frame
   settlement confirmation so ultimate cutscenes never cause false exits.
"""

from __future__ import annotations

import asyncio
from typing import TYPE_CHECKING

import numpy as np
from PIL import Image

if TYPE_CHECKING:
    from savemyliver.orchestration.graph_runner import SkillContext

CENTER_XY = (960, 540)
TUTORIAL_SEARCH = [1480, 195, 160, 100]
HUD_PAUSE_SEARCH = [1395, 900, 130, 130]
SETTLEMENT_SEARCH = [680, 120, 560, 160]


def _has_tutorial_popup(ctx: SkillContext) -> tuple[bool, list[int]]:
    hit = ctx.find_template("tutorial_close_btn", TUTORIAL_SEARCH, threshold=0.89)
    return hit["status"] == "unique", hit.get("xywh", [1525, 218, 70, 52])


def _has_settlement(ctx: SkillContext) -> bool:
    return ctx.find_template("settlement_title", SETTLEMENT_SEARCH, threshold=0.90)["status"] == "unique"


def _has_combat_hud(ctx: SkillContext) -> bool:
    return ctx.find_template("combat_hud_pause", HUD_PAUSE_SEARCH, threshold=0.88)["status"] == "unique"


def _count_objective_badges(frame: Image.Image) -> int:
    """Count blue circular objective badges stacked on the top-right HUD (1..3)."""
    count = 0
    for cy in (76, 150, 224):
        crop = np.asarray(frame.crop((1770, cy - 34, 1858, cy + 34)), dtype=np.int16)
        r, b = crop[:, :, 0], crop[:, :, 2]
        blue_px = int(np.count_nonzero((b > 135) & (b - r > 35)))
        if blue_px > 180:
            count += 1
    return count


def _is_wide_tutorial_banner(frame: Image.Image) -> bool:
    """Detect whether the first top-right objective bar extends left past x=1520 (tutorial prompt)."""
    # Live combat '击败敌人: X/Y' sits tightly in x=1580..1855; tutorial prompts extend to x~1300..1520.
    patch = np.asarray(frame.crop((1360, 55, 1510, 95)), dtype=np.int16)
    dark_ratio = float(np.mean((patch[:, :, 0] < 65) & (patch[:, :, 1] < 65) & (patch[:, :, 2] < 75)))
    bright_text = float(np.mean((patch[:, :, 0] > 185) & (patch[:, :, 1] > 175)))
    return dark_ratio > 0.45 and bright_text > 0.03


def _is_tutorial_phase(frame: Image.Image) -> bool:
    badges = _count_objective_badges(frame)
    return badges >= 2 or (badges == 1 and _is_wide_tutorial_banner(frame))


def _objective_fingerprint(frame: Image.Image) -> np.ndarray:
    """Downsampled grayscale fingerprint of the top-right objective list to detect progress."""
    roi = frame.crop((1260, 38, 1860, 270)).convert("L").resize((96, 36), Image.Resampling.BILINEAR)
    return np.asarray(roi, dtype=np.float32)


def _is_q_ready(frame: Image.Image) -> bool:
    arr = np.asarray(frame.crop((1740, 775, 1825, 860)), dtype=np.int16)
    sat = np.max(arr, axis=2) - np.min(arr, axis=2)
    bright = np.max(arr, axis=2)
    return int(np.count_nonzero((sat > 55) & (bright > 140))) > 500


def _is_e_ready(frame: Image.Image) -> bool:
    arr = np.asarray(frame.crop((1645, 920, 1720, 995)), dtype=np.int16)
    sat = np.max(arr, axis=2) - np.min(arr, axis=2)
    bright = np.max(arr, axis=2)
    return int(np.count_nonzero((sat > 65) & (bright > 145))) > 650


def _is_assist_ready(frame: Image.Image) -> bool:
    arr = np.asarray(frame.crop((1750, 920, 1835, 995)), dtype=np.int16)
    sat = np.max(arr, axis=2) - np.min(arr, axis=2)
    bright = np.max(arr, axis=2)
    return int(np.count_nonzero((sat > 55) & (bright > 155))) > 750


async def _safe_action(ctx: SkillContext, coro, timeout_streak: list[int]) -> bool:
    try:
        await coro
        timeout_streak[0] = 0
        return True
    except Exception as exc:
        if "超时" in str(exc) or "timeout" in str(exc).lower():
            timeout_streak[0] += 1
            if timeout_streak[0] >= 3:
                ctx.handoff(f"repeated_input_timeout: {exc}")
            await asyncio.sleep(0.5)
            await ctx.observe()
            return False
        raise


async def _close_popup_if_open(ctx: SkillContext, timeout_streak: list[int]) -> bool:
    closed = False
    for _ in range(3):
        is_open, box = _has_tutorial_popup(ctx)
        if not is_open:
            break
        cx = box[0] + box[2] // 2
        cy = box[1] + box[3] // 2
        await _safe_action(ctx, ctx.click(cx, cy, hold_ms=80), timeout_streak)
        await asyncio.sleep(0.45)
        await ctx.observe()
        closed = True
    return closed


async def _check_combat_ended(ctx: SkillContext) -> bool:
    """Confirm battle end across multiple frames so ultimate cutscenes do not trigger false exits."""
    if _has_settlement(ctx):
        return True
    if _has_combat_hud(ctx):
        return False
    for _ in range(4):
        await asyncio.sleep(0.55)
        await ctx.observe()
        if _has_settlement(ctx):
            return True
        if _has_combat_hud(ctx):
            return False
    ctx.handoff("combat_hud_missing_without_settlement")
    return False


async def run_trial_stage(ctx: SkillContext) -> str | None:
    """Drive tutorial probing and live combat until settlement or explicit Agent handoff."""
    timeout_streak = [0]
    stalled_tutorial_rounds = 0

    await _close_popup_if_open(ctx, timeout_streak)
    if _has_settlement(ctx):
        return "settlement_complete"

    # Phase A: Tutorial probing loop (generic moves + handoff when character-specific rules stall)
    for tut_round in range(10):
        await _close_popup_if_open(ctx, timeout_streak)
        if not _is_tutorial_phase(ctx.frame):
            break

        before_fp = _objective_fingerprint(ctx.frame)
        # Step forward on the very first tutorial round to enter melee/skill range
        if tut_round == 0 and not ctx.state.get("approached_initial_dummy"):
            await _safe_action(ctx, ctx.key("W", hold_ms=900), timeout_streak)
            await asyncio.sleep(0.15)
            ctx.state["approached_initial_dummy"] = True

        # If a Quick Assist prompt (Space ASSIST) is already glowing, trigger it immediately
        if _is_assist_ready(ctx.frame):
            await _safe_action(ctx, ctx.key("Space", hold_ms=120), timeout_streak)
            await asyncio.sleep(0.55)
            for _ in range(3):
                await _safe_action(ctx, ctx.click(*CENTER_XY), timeout_streak)
                await asyncio.sleep(0.22)
            await ctx.observe()
            if not _is_tutorial_phase(ctx.frame):
                break

        # Probe generic ZZZ trial toolkit: basic combo -> E (+ quick assist) -> hold basic -> hold E (+ quick assist) -> Q
        for _ in range(5):
            await _safe_action(ctx, ctx.click(*CENTER_XY), timeout_streak)
            await asyncio.sleep(0.22)
        await _safe_action(ctx, ctx.key("E", hold_ms=120), timeout_streak)
        await asyncio.sleep(0.75)
        await ctx.observe()
        if _is_assist_ready(ctx.frame):
            await _safe_action(ctx, ctx.key("Space", hold_ms=120), timeout_streak)
            await asyncio.sleep(0.55)
            for _ in range(3):
                await _safe_action(ctx, ctx.click(*CENTER_XY), timeout_streak)
                await asyncio.sleep(0.22)

        await _safe_action(ctx, ctx.click(*CENTER_XY, hold_ms=1100), timeout_streak)
        await asyncio.sleep(0.7)
        await _safe_action(ctx, ctx.key("E", hold_ms=950), timeout_streak)
        await asyncio.sleep(0.8)
        await ctx.observe()
        if _is_assist_ready(ctx.frame):
            await _safe_action(ctx, ctx.key("Space", hold_ms=120), timeout_streak)
            await asyncio.sleep(0.55)
        if _is_q_ready(ctx.frame):
            await _safe_action(ctx, ctx.key("Q", hold_ms=140), timeout_streak)
            await asyncio.sleep(3.5)
            await ctx.observe()
            if _is_assist_ready(ctx.frame):
                await _safe_action(ctx, ctx.key("Space", hold_ms=120), timeout_streak)
                await asyncio.sleep(0.55)
            elif _is_q_ready(ctx.frame):
                await _safe_action(ctx, ctx.key("Q", hold_ms=140), timeout_streak)
                await asyncio.sleep(3.5)
                await ctx.observe()
                if _is_assist_ready(ctx.frame):
                    await _safe_action(ctx, ctx.key("Space", hold_ms=120), timeout_streak)
                    await asyncio.sleep(0.55)

        await asyncio.sleep(0.8)
        await ctx.observe()
        if _has_settlement(ctx):
            return "settlement_complete"

        popup_appeared = await _close_popup_if_open(ctx, timeout_streak)
        if not _is_tutorial_phase(ctx.frame):
            break

        after_fp = _objective_fingerprint(ctx.frame)
        delta = float(np.mean(np.abs(after_fp - before_fp)))
        if popup_appeared or delta > 2.0:
            stalled_tutorial_rounds = 0
        else:
            stalled_tutorial_rounds += 1
            if stalled_tutorial_rounds >= 2:
                ctx.handoff(
                    "tutorial_objective_stalled: 通用教学连招连续 2 轮未推进右上角目标，"
                    "请查看当前帧右上角专属操作提示（如切人/闪避反击/长按特殊技）后执行定向操作。"
                )

    # Phase B: Live combat clear loop ('击败敌人: X/Y')
    for cycle in range(36):
        await ctx.observe()
        if await _check_combat_ended(ctx):
            return "settlement_complete"
        if await _close_popup_if_open(ctx, timeout_streak):
            continue
        if _is_tutorial_phase(ctx.frame):
            # Returned to another tutorial prompt; hand control back to graph loop
            return "in_trial_combat"

        # Periodic forward approach to avoid whiffing distant / knocked-back enemies
        if cycle > 0 and cycle % 3 == 0:
            await _safe_action(ctx, ctx.key("W", hold_ms=550), timeout_streak)
            await asyncio.sleep(0.1)

        if _is_q_ready(ctx.frame):
            await _safe_action(ctx, ctx.key("Q", hold_ms=140), timeout_streak)
            await asyncio.sleep(0.8)

        if _is_e_ready(ctx.frame):
            await _safe_action(ctx, ctx.key("E", hold_ms=120), timeout_streak)
            await asyncio.sleep(0.55)

        for _ in range(5):
            await _safe_action(ctx, ctx.click(*CENTER_XY), timeout_streak)
            await asyncio.sleep(0.20)

        # Heavy / stance-switch hold attack
        await _safe_action(ctx, ctx.click(*CENTER_XY, hold_ms=850), timeout_streak)
        await asyncio.sleep(0.4)

        # Follow-up EX / dodge / assist switch
        await ctx.observe()
        if _is_e_ready(ctx.frame):
            await _safe_action(ctx, ctx.key("E", hold_ms=120), timeout_streak)
            await asyncio.sleep(0.45)
            await ctx.observe()
        if _is_assist_ready(ctx.frame) and cycle % 2 == 1:
            await _safe_action(ctx, ctx.key("Space", hold_ms=120), timeout_streak)
            await asyncio.sleep(0.35)
        else:
            await _safe_action(ctx, ctx.click(*CENTER_XY, button="right"), timeout_streak)
            await asyncio.sleep(0.2)

    ctx.handoff("combat_cycle_budget_exceeded: 实战清怪超过 36 轮仍未进入结算，请检查敌人位置或角色状态。")
    return None
