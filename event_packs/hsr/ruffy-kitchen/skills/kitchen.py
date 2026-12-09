"""High-speed micro-skill for Honkai: Star Rail 'Ruffy Kitchen' (剧场版绒绒号：欢闹厨房).

Handles full in-stage timed service (including Chapter 4 Blade Frenzy Mode and carried-over
prep dishes) using only bundled `templates/*.png` assets and SaveMyLiver `SkillContext`.
"""

from __future__ import annotations

import asyncio
import time
from functools import lru_cache
from pathlib import Path
from typing import TYPE_CHECKING

import cv2
import numpy as np
from PIL import Image

from savemyliver.knowledge.ui_templates import resolve_template_path

if TYPE_CHECKING:
    from savemyliver.orchestration.graph_runner import SkillContext

# Dish indices:
# 0: parfait (马茶芭菲), 1: tofu (油豆腐), 2: fish (鲷鱼烧), 3: tofu_plate (三豆腐甜品),
# 4: scoops (球球球), 5: fish_stack (豆腐鲷鱼烧叠盘), 6: tofu_scoop (豆腐冰淇淋), 7: three_fish (三鱼盘)
PLATED_DISHES = (0, 3, 4, 5, 6, 7)
BUILD_COST_SEC = (2.5, 0.0, 0.0, 2.7, 5.2, 2.9, 2.6, 4.2)

GUEST_X = (280, 695, 1100, 1505)
DROP_Y = 395  # Hits both standing guests and floating emoji/Pepeshi guests cleanly
CARD_X = (390, 795, 1202, 1608)

PREP_SLOTS = ((695, 675), (918, 675), (1150, 675))
COUNTER_POS = (995, 899)
TOFU_SLOTS_X = (1364, 1425, 1486)
TOFU_Y = 650
FISH_SLOTS_X = (125, 236, 348, 460)
FISH_Y = 658


@lru_cache(maxsize=32)
def _tpl(project_str: str, event_id: str, name: str) -> np.ndarray:
    path = resolve_template_path(Path(project_str), event_id, name)
    with Image.open(path) as img:
        return np.asarray(img.convert("RGB")).copy()


def _peaks(roi: np.ndarray, icon: np.ndarray, thresh: float, dx: int, dy: int) -> list[tuple[int, int]]:
    ih, iw = icon.shape[:2]
    if roi.shape[0] < ih or roi.shape[1] < iw:
        return []
    res = cv2.matchTemplate(roi, icon, cv2.TM_CCOEFF_NORMED).copy()
    pts: list[tuple[int, int]] = []
    while True:
        _, val, _, (x, y) = cv2.minMaxLoc(res)
        if val < thresh:
            break
        pts.append((x, y))
        res[max(0, y - dy) : y + dy + 1, max(0, x - dx) : x + dx + 1] = -1.0
    return pts


def is_hud(ctx: SkillContext) -> bool:
    return ctx.find_template("hud_exit_anchor", [30, 20, 160, 105], 0.89)["status"] == "unique"


def is_frenzy(ctx: SkillContext) -> bool:
    return ctx.find_template("frenzy_banner", [690, 700, 150, 130], 0.88)["status"] == "unique"


def classify_plate(frame: Image.Image, cx: int, cy: int, *, frenzy_counter: bool = False) -> int | None:
    """Return dish index (0,3,4,5,6,7), -1 for empty blue plate, or None if no dish/plate."""
    if frenzy_counter:
        return None  # Covered by Frenzy status banner until Frenzy ends
    box = (cx - 82, cy - 125, cx + 82, cy + 38)
    arr = np.asarray(frame.crop(box), dtype=np.int16)
    r, g, b = arr[:, :, 0], arr[:, :, 1], arr[:, :, 2]
    blue = int(np.count_nonzero((b > 145) & (b - r > 28) & (g > 110)))
    pink = int(np.count_nonzero((r > 215) & (g > 135) & (g < 210) & (b > 135) & (r - g > 28)))
    red = int(np.count_nonzero((r > 165) & (r - g > 75) & (r - b > 65) & (g < 95)))
    gold = int(np.count_nonzero((r > 215) & (g > 145) & (g < 220) & (b < 95) & (r - b > 125)))
    fish = int(np.count_nonzero((r > 155) & (r < 240) & (g > 65) & (g < 145) & (b < 80) & (r - g > 55)))

    if pink > 2200 and red > 1800 and gold < 500:
        return 0  # parfait
    if pink > 8500 and red < 500 and gold < 500:
        return 4  # scoops (3-scoop tower)
    if pink > 3200 and red < 500 and gold > 500 and fish < 2500:
        return 6  # tofu_scoop
    if gold > 1450 and fish > 4200 and pink < 3200:
        return 5  # fish_stack (E-Q-E)
    if gold > 4500 and fish <= 4200 and pink < 3200:
        return 3  # tofu_plate (3-tofu)
    if gold <= 1450 and fish > 4800 and pink < 3200:
        return 7  # three_fish (Q-Q-Q)
    if blue > 8500 and pink < 400 and gold < 450 and fish < 450:
        return -1  # empty plate ready
    return None


def ice_tray_pink(frame: Image.Image) -> int:
    arr = np.asarray(frame.crop((320, 829, 517, 956)), dtype=np.int16)
    r, g, b = arr[:, :, 0], arr[:, :, 1], arr[:, :, 2]
    return int(np.count_nonzero((r > 210) & (g > 125) & (g < 210) & (b > 125) & (r - g > 25)))


def available_tofu_x(frame: Image.Image) -> list[int]:
    out: list[int] = []
    for x in TOFU_SLOTS_X:
        patch = np.asarray(frame.crop((x - 20, 635, x + 20, 672)), dtype=np.int16)
        r, g, b = patch[:, :, 0], patch[:, :, 1], patch[:, :, 2]
        if float(np.mean((r > 200) & (g > 125) & (b < 105))) > 0.45:
            out.append(x)
    return out


def available_fish(frame: Image.Image) -> tuple[list[int], list[int]]:
    """Return (cooked_slots, q_sparkle_slots) as indices in 0..3."""
    strip = np.asarray(frame.crop((0, 637, 560, 680)), dtype=np.int16)
    cooked: list[int] = []
    sparkle: list[int] = []
    for idx, x in enumerate(FISH_SLOTS_X):
        sub = strip[:, x - 22 : x + 22]
        r, g, b = sub[:, :, 0], sub[:, :, 1], sub[:, :, 2]
        body = (r > 125) & (r - b > 35) & (r - g > 15)
        rich = body & (r - g > 54) & (b < 96)
        if float(body.mean()) > 0.80 and float(rich.mean()) > 0.78:
            cooked.append(idx)
            sp = np.asarray(frame.crop((x - 40, 565, x + 40, 674)), dtype=np.int16)
            sr, sg, sb = sp[:, :, 0], sp[:, :, 1], sp[:, :, 2]
            if (
                np.count_nonzero((sr > 241) & (sg > 211) & (sb > 146)) >= 65
                and np.count_nonzero((sr > 244) & (sg > 232) & (sb > 193)) >= 7
            ):
                sparkle.append(idx)
    return cooked, sparkle


def _unchecked_boxes(
    roi: np.ndarray,
    checks: list[tuple[int, int]],
    pts: list[tuple[int, int]],
    icon_arr: np.ndarray,
) -> list[tuple[int, int, int, int]]:
    h, w = icon_arr.shape[:2]
    ref = icon_arr.astype(np.int16)
    out = []
    for x, y in pts:
        mx, my = x + w // 2, y + h // 2
        if any(abs(mx - (kx + 18)) < 38 and abs(my - (ky + 18)) < 38 for kx, ky in checks):
            continue
        if float(np.abs(roi[y : y + h, x : x + w].astype(np.int16) - ref).mean()) > 26.0:
            continue
        out.append((x, y, w, h))
    return out


def _side_count(
    roi: np.ndarray,
    checks: list[tuple[int, int]],
    plated_boxes: list[tuple[int, int, int, int]],
    pts: list[tuple[int, int]],
    w: int,
    h: int,
    min_red: float,
) -> int:
    cnt = 0
    for x, y in pts:
        mx, my = x + w // 2, y + h // 2
        if any(bx - 4 <= mx <= bx + bw + 4 and by - 4 <= my <= by + bh + 4 for bx, by, bw, bh in plated_boxes):
            continue
        if any(abs(mx - (kx + 18)) < 32 and abs(my - (ky + 18)) < 32 for kx, ky in checks):
            continue
        if float(roi[y : y + h, x : x + w, 0].mean()) < min_red:
            continue
        cnt += 1
    return cnt


def _decode_card_roi(
    ctx: SkillContext, roi: np.ndarray
) -> tuple[tuple[int, ...], int]:
    """Decode all 8 dish counts + checkmark count inside one card ROI."""
    proj = str(ctx.project)
    ev = ctx.event_id
    ic_parf = _tpl(proj, ev, "icon_parfait")
    ic_tofu = _tpl(proj, ev, "icon_tofu")
    ic_fish = _tpl(proj, ev, "icon_fish")
    ic_tplate = _tpl(proj, ev, "icon_tofu_plate")
    ic_scoops = _tpl(proj, ev, "icon_scoops")
    ic_stack_a = _tpl(proj, ev, "icon_stack_a")
    ic_stack_b = _tpl(proj, ev, "icon_stack_b")
    ic_tscoop = _tpl(proj, ev, "icon_tofu_scoop")
    ic_3fish = _tpl(proj, ev, "icon_three_fish")
    ic_check = _tpl(proj, ev, "icon_check")

    checks = _peaks(roi, ic_check, 0.87, 28, 27)
    b_parf = _unchecked_boxes(roi, checks, _peaks(roi, ic_parf, 0.86, 32, 31), ic_parf)
    b_tplate = _unchecked_boxes(roi, checks, _peaks(roi, ic_tplate, 0.85, 42, 42), ic_tplate)
    b_scoops = _unchecked_boxes(roi, checks, _peaks(roi, ic_scoops, 0.85, 42, 42), ic_scoops)
    b_stack_a = _unchecked_boxes(roi, checks, _peaks(roi, ic_stack_a, 0.85, 38, 38), ic_stack_a)
    b_stack_b = _unchecked_boxes(roi, checks, _peaks(roi, ic_stack_b, 0.85, 38, 38), ic_stack_b)
    b_stack: list[tuple[int, int, int, int]] = []
    for x, y, w, h in (*b_stack_a, *b_stack_b):
        if not any(abs(x - ox) < 30 and abs(y - oy) < 30 for ox, oy, _, _ in b_stack):
            b_stack.append((x, y, w, h))
    b_tscoop = _unchecked_boxes(roi, checks, _peaks(roi, ic_tscoop, 0.85, 38, 38), ic_tscoop)
    b_3fish = _unchecked_boxes(roi, checks, _peaks(roi, ic_3fish, 0.84, 42, 42), ic_3fish)

    plated_boxes = [*b_parf, *b_tplate, *b_scoops, *b_stack, *b_tscoop, *b_3fish]
    n_tofu = _side_count(
        roi, checks, plated_boxes, _peaks(roi, ic_tofu, 0.85, 25, 25), ic_tofu.shape[1], ic_tofu.shape[0], 208.0
    )
    n_fish = _side_count(
        roi, checks, plated_boxes, _peaks(roi, ic_fish, 0.85, 27, 25), ic_fish.shape[1], ic_fish.shape[0], 204.0
    )
    counts = (
        len(b_parf),
        n_tofu,
        n_fish,
        len(b_tplate),
        len(b_scoops),
        len(b_stack),
        len(b_tscoop),
        len(b_3fish),
    )
    return counts, len(checks)


def is_boss_card(frame: Image.Image) -> bool:
    """Detect Stage 4-3 single-boss 5-column wide order bar spanning x=885..1650."""
    arr = np.asarray(frame.crop((850, 210, 1185, 470)))
    bar = arr[2:260, 2:34]
    life = int(np.count_nonzero((bar.min(2) > 128) & (np.ptp(bar, axis=2) > 27)))
    if life < 120:
        return False
    gap = arr[10:250, 165:335]
    pale_ratio = float(np.mean((gap.min(2) > 175) & (np.ptp(gap, axis=2) < 58)))
    return pale_ratio > 0.55


def decode_orders(
    ctx: SkillContext, frame: Image.Image, *, only_seat: int | None = None
) -> list[tuple[tuple[int, ...], int, int, bool]]:
    """Return per-seat (counts_8, patience_px, checkmarks, flashing).

    In Stage 4-3 Boss Mode, maps the single wide 5-column boss card to Seat 1 (GUEST_X[1]=695).
    """
    if is_boss_card(frame):
        empty = ((0,) * 8, 0, 0, False)
        if only_seat is not None and only_seat != 1:
            return [empty, empty, empty, empty]
        arr = np.asarray(frame.crop((850, 200, 1650, 485)))
        bar = arr[12:270, 2:34]
        life = int(np.count_nonzero((bar.min(2) > 128) & (np.ptp(bar, axis=2) > 27)))
        roi = arr[:, 35:800]
        green_flash = (
            float(np.mean((roi[:, :, 1] > 215) & (roi[:, :, 1].astype(int) - roi[:, :, 0].astype(int) > 35))) > 0.12
        )
        counts, n_checks = _decode_card_roi(ctx, roi)
        return [empty, (counts, life, n_checks, green_flash), empty, empty]

    band = np.asarray(frame.crop((0, 215, 1920, 514)))
    results: list[tuple[tuple[int, ...], int, int, bool]] = []
    for s_idx, cx in enumerate(CARD_X):
        if only_seat is not None and s_idx != only_seat:
            results.append(((0,) * 8, 0, 0, False))
            continue
        bar = band[7:263, cx + 18 : cx + 38]
        life = int(np.count_nonzero((bar.min(2) > 128) & (np.ptp(bar, axis=2) > 27)))
        pale = band[10:266, cx + 42 : cx + 187]
        pale_ratio = float(np.mean((pale.min(2) > 175) & (np.ptp(pale, axis=2) < 58)))
        green_flash = float(np.mean((pale[:, :, 1] > 215) & (pale[:, :, 1].astype(int) - pale[:, :, 0].astype(int) > 35))) > 0.12
        if life < 120 or pale_ratio < 0.36:
            results.append(((0,) * 8, 0, 0, False))
            continue

        roi = band[:, cx + 34 : cx + 197]
        counts, n_checks = _decode_card_roi(ctx, roi)
        results.append((counts, life, n_checks, green_flash))
    return results


async def _wait_counter_dish(ctx: SkillContext, dish_id: int, timeout: float = 2.4) -> bool:
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        await asyncio.sleep(0.11)
        im = await ctx.observe()
        if not is_hud(ctx) or is_frenzy(ctx):
            return False
        if classify_plate(im, *COUNTER_POS) == dish_id:
            return True
    return False


async def _wait_ice_ready(ctx: SkillContext, min_pink: int = 3500, timeout: float = 3.6) -> bool:
    im = ctx.frame
    if ice_tray_pink(im) >= min_pink:
        return True
    # Trigger stir ('1') if ice machine isn't already auto-refilling
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        await asyncio.sleep(0.18)
        im = await ctx.observe()
        if not is_hud(ctx) or is_frenzy(ctx):
            return False
        if ice_tray_pink(im) >= min_pink:
            return True
    return False


async def cook_on_counter(ctx: SkillContext, dish: int) -> bool:
    """Cook one plated dish on the center counter and verify completion visually."""
    im = ctx.frame
    cur = classify_plate(im, *COUNTER_POS)
    if cur == dish:
        return True
    if cur != -1:
        return False  # Counter is occupied by another dish or not ready

    if dish == 0:  # Parfait: '2' -> '3' -> '4'
        if not await _wait_ice_ready(ctx, 2500):
            return False
        await ctx.key("2")
        await asyncio.sleep(0.24)
        await ctx.key("3")
        await asyncio.sleep(0.19)
        await ctx.key("4")
        return await _wait_counter_dish(ctx, 0, 2.2)

    if dish == 3:  # Three-Tofu Plate: 'E' x 3
        for _ in range(3):
            if not available_tofu_x(ctx.frame):
                await asyncio.sleep(0.22)
                await ctx.observe()
                if not available_tofu_x(ctx.frame):
                    return False
            await ctx.key("E")
            await asyncio.sleep(0.26)
        return await _wait_counter_dish(ctx, 3, 2.0)

    if dish == 4:  # Three-Scoops: '2' x 3
        if not await _wait_ice_ready(ctx, 10500):
            return False
        for _ in range(3):
            await ctx.key("2")
            await asyncio.sleep(0.42)
        return await _wait_counter_dish(ctx, 4, 2.2)

    if dish == 5:  # Tofu-Fish Stack: 'E' -> 'Q' -> 'E'
        if not available_tofu_x(im):
            return False
        _, q_slots = available_fish(im)
        if not q_slots:
            return False
        await ctx.key("E")
        await asyncio.sleep(0.30)
        await ctx.observe()
        _, q_slots = available_fish(ctx.frame)
        if not q_slots:
            await asyncio.sleep(0.32)
            await ctx.observe()
            _, q_slots = available_fish(ctx.frame)
            if not q_slots:
                return False
        await ctx.key("Q")
        await asyncio.sleep(0.34)
        await ctx.key("E")
        return await _wait_counter_dish(ctx, 5, 2.2)

    if dish == 6:  # Tofu-Scoop: 'E' -> '2'
        if not available_tofu_x(im) or not await _wait_ice_ready(ctx, 2500):
            return False
        await ctx.key("E")
        await asyncio.sleep(0.30)
        await ctx.key("2")
        return await _wait_counter_dish(ctx, 6, 2.2)

    if dish == 7:  # Three-Fish Plate: 'Q' x 3
        _, q_slots = available_fish(im)
        if len(q_slots) < 3:
            return False
        for _ in range(3):
            await ctx.key("Q")
            await asyncio.sleep(0.40)
        return await _wait_counter_dish(ctx, 7, 2.2)

    return False


async def drag_and_verify(ctx: SkillContext, sx: int, sy: int, seat: int, dish: int, before_cnt: int) -> bool:
    """Send one guarded drag (never auto-retrying unconfirmed input) and verify order change."""
    await ctx.drag(sx, sy, GUEST_X[seat], DROP_Y, hold_ms=140)
    deadline = time.monotonic() + 1.05
    while time.monotonic() < deadline:
        await asyncio.sleep(0.10)
        im = await ctx.observe()
        if not is_hud(ctx):
            return False
        counts, life, _, flashing = decode_orders(ctx, im, only_seat=seat)[seat]
        if flashing:
            continue
        if life == 0 and sum(counts) == 0:
            return True  # Final item cleared the guest's order!
        if counts[dish] < before_cnt:
            return True
    return False


def _ready_sources(frame: Image.Image, *, frenzy: bool) -> dict[int, list[tuple[int, int]]]:
    """Scan all prep slots, counter, tofu tray, and grill for immediately draggable items."""
    ready: dict[int, list[tuple[int, int]]] = {i: [] for i in range(8)}
    for px, py in PREP_SLOTS:
        d = classify_plate(frame, px, py)
        if d is not None and d >= 0:
            ready[d].append((px, py))
    cd = classify_plate(frame, *COUNTER_POS, frenzy_counter=frenzy)
    if cd is not None and cd >= 0:
        ready[cd].append(COUNTER_POS)
    for tx in available_tofu_x(frame):
        ready[1].append((tx, TOFU_Y))
    cooked_fish, _ = available_fish(frame)
    for fidx in cooked_fish:
        ready[2].append((FISH_SLOTS_X[fidx], FISH_Y))
    return ready


def _seat_eta(
    counts: tuple[int, ...],
    ready: dict[int, list[tuple[int, int]]],
    *,
    frenzy: bool,
    can_cook: bool,
) -> tuple[bool, float]:
    """Return (can_finish_whole_card, estimated_seconds) for prioritizing Frenzy-charging clears."""
    missing_plated = {d: max(0, counts[d] - len(ready[d])) for d in PLATED_DISHES}
    need_cooks = sum(missing_plated.values())
    if not frenzy and need_cooks > 0 and not can_cook:
        return False, 999.0
    cook_sec = 0.0 if frenzy else sum(missing_plated[d] * BUILD_COST_SEC[d] for d in PLATED_DISHES)
    drag_sec = 0.95 * sum(counts)
    return True, cook_sec + drag_sec


async def run_service_round(ctx: SkillContext) -> str:
    """Play one complete Ruffy Kitchen service round until the round transitions to settlement."""
    round_deadline = time.monotonic() + 300.0
    fish_rr = 0
    cooldown_seat: dict[int, float] = {}
    focus_seat: int | None = None

    while time.monotonic() < round_deadline:
        im = await ctx.observe()
        if not is_hud(ctx):
            await asyncio.sleep(1.2)
            return "settlement_success"

        frenzy = is_frenzy(ctx)
        boss_mode = is_boss_card(im)
        orders = decode_orders(ctx, im)
        ready = _ready_sources(im, frenzy=frenzy)
        now = time.monotonic()

        if focus_seat is not None:
            fc, flife, _, _ = orders[focus_seat]
            if flife < 220 or sum(fc) == 0 or cooldown_seat.get(focus_seat, 0.0) > now:
                focus_seat = None

        counter_state = None if frenzy else classify_plate(im, *COUNTER_POS)
        can_stash_parf = counter_state == 0 and classify_plate(im, *PREP_SLOTS[0]) is None
        can_cook = (counter_state == -1) or can_stash_parf

        # 1. Immediately deliver ready dishes/sides, preferring whole-order clears (+1/6 Frenzy charge!)
        best_immediate: tuple[tuple[float, ...], int, int, tuple[int, int], int] | None = None
        for seat, (counts, life, checks, flashing) in enumerate(orders):
            if flashing or life < 220 or sum(counts) == 0:
                continue
            if cooldown_seat.get(seat, 0.0) > now:
                continue
            can_finish, eta = _seat_eta(counts, ready, frenzy=frenzy, can_cook=can_cook)
            patience_sec = life / 100.0
            total_rem = sum(counts)
            uses_prep_dish = any(counts[d] > 0 and ready[d] for d in PLATED_DISHES)

            for dish in (7, 5, 6, 4, 3, 0, 1, 2):
                if counts[dish] <= 0 or not ready[dish]:
                    continue
                # In Normal Mode (non-boss), don't waste loose tofu/fish on a seat whose plated dishes can't finish
                if (
                    not frenzy
                    and not boss_mode
                    and dish in (1, 2)
                    and total_rem > 1
                    and (not can_finish or (checks == 0 and eta > patience_sec + 1.5))
                ):
                    continue
                src = ready[2][fish_rr % len(ready[2])] if dish == 2 else ready[dish][0]
                prio = (
                    1.0 if total_rem == 1 else 0.0,
                    1.0 if seat == focus_seat else 0.0,
                    1.0 if (frenzy and uses_prep_dish) else 0.0,
                    1.0 if can_finish else 0.0,
                    1.0 if checks > 0 else 0.0,
                    -eta,
                    -float(life),
                )
                if best_immediate is None or prio > best_immediate[0]:
                    best_immediate = (prio, seat, dish, src, counts[dish])

        if best_immediate is not None:
            _, seat, dish, (sx, sy), before_cnt = best_immediate
            focus_seat = seat
            if dish == 2:
                fish_rr += 1
            ok = await drag_and_verify(ctx, sx, sy, seat, dish, before_cnt)
            if not ok:
                cooldown_seat[seat] = time.monotonic() + 1.1
                focus_seat = None
            continue

        # 2. In Frenzy Mode, Blade cooks automatically — poll fast for his next dish.
        if frenzy:
            await asyncio.sleep(0.12)
            continue

        # 3. If counter has an unneeded parfait and left prep slot is free, stash it to free the counter!
        if can_stash_parf:
            await ctx.click(*COUNTER_POS)
            await asyncio.sleep(0.28)
            continue

        # 4. Normal Mode cooking on empty center counter
        if counter_state == -1:
            tofu_cnt = len(ready[1])
            _, q_fish = available_fish(im)
            pink = ice_tray_pink(im)

            best_cook: tuple[tuple[float, ...], int, int] | None = None
            for seat, (counts, life, checks, flashing) in enumerate(orders):
                if flashing or life < 600 or sum(counts) == 0:
                    continue
                if cooldown_seat.get(seat, 0.0) > now:
                    continue
                _, eta = _seat_eta(counts, ready, frenzy=False, can_cook=True)
                patience_sec = life / 100.0
                if not boss_mode and checks == 0 and sum(counts) >= 4 and eta > patience_sec + 1.5:
                    continue
                for dish in (5, 0, 6, 3, 7, 4):
                    if counts[dish] <= 0:
                        continue
                    if dish == 5 and (tofu_cnt < 2 or not q_fish):
                        continue
                    if dish == 7 and len(q_fish) < 3:
                        continue
                    if dish == 3 and tofu_cnt < 3:
                        continue
                    if dish == 4 and pink < 9500:
                        continue
                    if dish in (0, 6) and pink < 2000:
                        continue
                    if dish == 6 and tofu_cnt < 1:
                        continue
                    if life / 100.0 < BUILD_COST_SEC[dish] + 1.2:
                        continue
                    prio = (
                        1.0 if seat == focus_seat else 0.0,
                        1.0 if sum(counts) == 1 else 0.0,
                        1.0 if checks > 0 else 0.0,
                        -eta,
                        -float(life),
                    )
                    if best_cook is None or prio > best_cook[0]:
                        best_cook = (prio, seat, dish)

            if best_cook is not None:
                _, seat, dish = best_cook
                focus_seat = seat
                cooked_ok = await cook_on_counter(ctx, dish)
                if cooked_ok and is_hud(ctx) and not is_frenzy(ctx):
                    c_counts, c_life, _, c_flash = decode_orders(ctx, ctx.frame, only_seat=seat)[seat]
                    if not c_flash and c_life >= 240 and c_counts[dish] > 0:
                        await drag_and_verify(ctx, COUNTER_POS[0], COUNTER_POS[1], seat, dish, c_counts[dish])
                continue

            # Idle pre-stock: if left prep slot is empty and no cookable orders are waiting, pre-cook 1 parfait!
            if classify_plate(im, *PREP_SLOTS[0]) is None and pink >= 4000:
                if await cook_on_counter(ctx, 0):
                    await ctx.click(*COUNTER_POS)
                    await asyncio.sleep(0.30)
                continue

        await asyncio.sleep(0.12)

    ctx.handoff("service_round_exceeded_300s_without_settlement")
