"""Observe or run one beta.127 task on an identified RustDeskMCP desktop."""

import argparse
import contextlib
import ctypes
import json
import os
import sys
import threading
import time
import types
import uuid
from ctypes import wintypes
from pathlib import Path
from urllib.parse import urlsplit

from okww_safety import require_no_safety_stop

from savemyliver.backends.okww.combat import CombatDevice, single_battle
from savemyliver.backends.rustdesk.client import RustDeskMcpAdapter, RustDeskMcpControl
from savemyliver.backends.rustdesk.combat import CombatControl
from savemyliver.execution.window_lease import WindowLease, window_lock_dir

ROOT = Path(__file__).resolve().parents[1]
ENGINE = ROOT / 'third_party/OKWW-DualPC-beta127/workshop-engine'
UOI_NAME = 2


def current_desktop_name():
    user, kernel = ctypes.windll.user32, ctypes.windll.kernel32
    user.GetThreadDesktop.argtypes = [wintypes.DWORD]
    user.GetThreadDesktop.restype = wintypes.HANDLE
    desktop = user.GetThreadDesktop(kernel.GetCurrentThreadId())
    if not desktop:
        return ''
    buf = ctypes.create_unicode_buffer(256)
    if not user.GetUserObjectInformationW(desktop, UOI_NAME, buf, ctypes.sizeof(buf), None):
        return ''
    return buf.value


def verify_mcp_listener(pid, port=59940):
    import psutil

    try:
        proc = psutil.Process(pid)
        if not proc.is_running() or proc.name().lower() != 'rustdeskmcp.exe':
            return False
        listeners = [
            conn for conn in proc.net_connections(kind='tcp')
            if conn.status == psutil.CONN_LISTEN and conn.laddr and conn.laddr.port == port
        ]
    except psutil.Error:
        return False
    return bool(listeners) and all(conn.laddr.ip in {'127.0.0.1', '::1'} for conn in listeners)


def install_safe_guidebook_hook():
    from functools import wraps

    from src.task.BaseWWTask import BaseWWTask

    original = BaseWWTask.openF2Book
    if getattr(original, '_savemyliver_safe_guidebook', False):
        return

    @wraps(original)
    def open_f2_book(task, *args, **kwargs):
        feature = args[0] if args else kwargs.get('feature', 'gray_book_all_monsters')
        interaction = getattr(getattr(task, 'executor', None), 'interaction', None)
        remote = getattr(interaction, 'is_remote', False)
        if remote and not task.book_is_open():
            task.ensure_main()
            in_team, current, count = task.in_team()
            if in_team and current == 1:
                slot = '3' if count >= 3 else '1'
                task.log_info(f'switch off slot 2 before opening guidebook via key {slot}')
                task.send_key(slot, after_sleep=1.0)
                in_team, current, _ = task.in_team()
                if in_team and current == 1 and slot != '1':
                    task.send_key('1', after_sleep=1.0)
        result = original(task, *args, **kwargs)
        if remote and isinstance(feature, str):
            still_gray = task.find_one(feature, box='box_gray_book', threshold=0.75, use_gray_scale=True)
            if still_gray is not None:
                task.log_info(f'retry guidebook sidebar click for {feature}')
                task.click_box(still_gray, after_sleep=1.0)
        return result

    open_f2_book._savemyliver_safe_guidebook = True
    BaseWWTask.openF2Book = open_f2_book


def extract_golden_garden_counter_canvas(frame):
    import cv2
    import numpy as np

    if frame is None or not getattr(frame, 'size', 0):
        return None
    h, w = frame.shape[:2]
    crop = frame[int(0.825 * h):int(0.882 * h), int(0.185 * w):int(0.275 * w)]
    if not crop.size:
        return None
    hsv = cv2.cvtColor(crop, cv2.COLOR_BGR2HSV)
    gold = cv2.inRange(hsv, (12, 70, 140), (42, 255, 255))
    if int(cv2.countNonZero(gold)) < 8:
        return None
    up = cv2.resize(gold, None, fx=2, fy=2, interpolation=cv2.INTER_NEAREST)
    canvas = np.full((up.shape[0] + 40, up.shape[1] + 40, 3), 255, dtype=np.uint8)
    canvas[20:20 + up.shape[0], 20:20 + up.shape[1]][up > 0] = (0, 0, 0)
    return canvas


def install_garden_progress_hook():
    import re
    from functools import wraps

    from src.task.GardenTask import GardenTask

    original = GardenTask.read_weekly_garden_progress
    if getattr(original, '_savemyliver_gold_counter', False):
        return
    label_re = re.compile(r'游[历歷]值|travel\s*points?', re.IGNORECASE)

    @wraps(original)
    def read_weekly_garden_progress(task):
        value = original(task)
        if value is not None:
            return value
        interaction = getattr(getattr(task, 'executor', None), 'interaction', None)
        if not getattr(interaction, 'is_remote', False):
            return None
        labels = task.ocr(0.17, 0.88, 0.30, 0.95, threshold=0.7)
        if not any(label_re.search(b.name) for b in labels):
            return None
        canvas = extract_golden_garden_counter_canvas(task.frame)
        if canvas is None:
            return None
        for box in task.ocr(frame=canvas, threshold=0.75):
            cleaned = box.name.replace(',', '').replace('，', '').rstrip('.').strip()
            if cleaned.isdigit() and 0 <= int(cleaned) <= 6000:
                return int(cleaned)
        return None

    read_weekly_garden_progress._savemyliver_gold_counter = True
    GardenTask.read_weekly_garden_progress = read_weekly_garden_progress


def install_galgame_hooks():
    """Handle Second Solaris chained tutorial spotlights and campus map occlusion."""
    import re
    from functools import wraps

    from src.task.GalGameTask import GalGameTask

    original_play = GalGameTask._play_step
    if getattr(original_play, '_savemyliver_galgame_hooks', False):
        return

    original_resume = GalGameTask._resume_state
    original_tutorial = GalGameTask._tutorial
    original_claim = GalGameTask._claim_rewards
    original_anniversary = GalGameTask._play_anniversary_map
    original_schedule_activity = GalGameTask._schedule_activity
    original_skipped_outing = GalGameTask._skipped_outing
    original_enter_location = GalGameTask._enter_location
    original_visit_location = GalGameTask._visit_location
    original_buy_in_shop = GalGameTask._buy_in_shop
    original_reward_title = GalGameTask._reward_title
    original_scan_reward = GalGameTask._scan_reward_list
    pan_steps = (('d', 0.85), ('w', 0.80), ('d', 0.85), ('a', 0.95), ('s', 0.85), ('w', 0.85))
    extra_tutorials = (
        ('点击任一空白存档位', (0.698, 0.300)),
        ('可在【档案读取】界面进行读取', (0.500, 0.806)),
        ('执行【打工】类行为后', (0.713, 0.150)),
        ('执行【学习】类行为后', (0.654, 0.150)),
    )

    def _extra_tutorial_target(task, boxes):
        if task._label(boxes, '确认执行', (0.35, 0.55, 0.74, 0.96)):
            return None
        for text, point in extra_tutorials:
            if task._label(boxes, text, contains=True):
                return point
        frame = getattr(task, 'frame', None)
        if frame is None or not getattr(frame, 'size', 0):
            return None
        h, w = frame.shape[:2]
        if not any(('【' in b.name or '】' in b.name or '点击' in b.name) for b in boxes):
            return None
        sig = tuple(b.name for b in boxes[:16])
        if getattr(task, '_last_spotlight_sig', None) == sig:
            return None
        import cv2
        import numpy as np

        hsv = cv2.cvtColor(frame, cv2.COLOR_BGR2HSV)
        if float(hsv[:, :, 2].mean()) >= 125:
            return None
        white = cv2.inRange(frame, (240, 240, 240), (255, 255, 255))
        wcnts, _ = cv2.findContours(white, cv2.RETR_EXTERNAL, cv2.CHAIN_APPROX_SIMPLE)
        if not any(bw >= 220 and 30 <= bh <= 140 for _, _, bw, bh in (cv2.boundingRect(c) for c in wcnts)):
            return None
        gold = cv2.inRange(hsv, (17, 95, 205), (30, 200, 255))
        cnts, _ = cv2.findContours(gold, cv2.RETR_EXTERNAL, cv2.CHAIN_APPROX_SIMPLE)
        for c in cnts:
            x, y, bw, bh = cv2.boundingRect(c)
            if bw >= 60 and bh >= 45 and bw * bh < 0.45 * w * h:
                sides = (
                    float(np.mean(gold[y:y + 8, x:x + bw] > 0)),
                    float(np.mean(gold[y + bh - 8:y + bh, x:x + bw] > 0)),
                    float(np.mean(gold[y:y + bh, x:x + 8] > 0)),
                    float(np.mean(gold[y:y + bh, x + bw - 8:x + bw] > 0)),
                )
                if min(sides) > 0.25:
                    task._last_spotlight_sig = sig
                    return (round((x + bw / 2) / w, 3), round((y + bh / 2) / h, 3))
        return None

    def _commission_cap_cancel(task, boxes):
        if task._label(boxes, '是否仍要继续接取', (0.2, 0.34, 0.8, 0.59), contains=True) or task._label(
            boxes, '当前已接取', (0.2, 0.34, 0.8, 0.59), contains=True
        ):
            return task._label(boxes, '取消', (0.18, 0.75, 0.45, 0.90)) or (0.31, 0.83)
        return None

    @wraps(original_resume)
    def _resume_state(task, boxes):
        resumed = original_resume(task, boxes)
        if resumed:
            return resumed
        if _commission_cap_cancel(task, boxes) is not None:
            return True
        if _extra_tutorial_target(task, boxes) is not None:
            return True
        return None

    @wraps(original_tutorial)
    def _tutorial(task, boxes):
        clicked_any = False
        for _ in range(8):
            if original_tutorial(task, boxes):
                clicked_any = True
                boxes = task._read()
                continue
            target = _extra_tutorial_target(task, boxes)
            if target is not None:
                task.log_info(f'触发第二索拉新手引导聚光框点击：{target}')
                task.click(*target, down_time=0.14, after_sleep=0.75)
                clicked_any = True
                boxes = task._read()
                continue
            break
        return clicked_any

    @wraps(original_reward_title)
    def _reward_title(task, boxes):
        title = original_reward_title(task, boxes)
        if title:
            return title
        for page_title in ('限时奖励', '常驻奖励'):
            if task._label(boxes, page_title, (0, 0, 0.24, 0.13), contains=True):
                return page_title
        header = task.ocr(0.03, 0.03, 0.22, 0.10)
        for page_title in ('限时奖励', '常驻奖励'):
            if task._label(header, page_title, (0, 0, 1, 1), contains=True):
                return page_title
        return None

    def _visible_in_progress_rows(task, boxes, bar=None):
        visible_names = [
            (b.name, b.center()[1])
            for b in boxes
            if 0.34 < b.x / task.width < 0.66
            and 0.15 < b.center()[1] / task.height < 0.93
            and re.search(r'[\u4e00-\u9fff]', b.name)
        ]
        entries = []
        for row in boxes:
            x, y = row.center()
            if row.name.strip() != '进行中' or not (
                0.80 < x / task.width < 0.95 and 0.15 < y / task.height < 0.93
            ):
                continue
            if bar and (y - 0.045 * task.height < bar[0] or y + 0.045 * task.height > bar[1]):
                continue
            names = [
                re.sub(r'\s+', '', name)
                for name, cy in sorted(visible_names, key=lambda item: item[1])
                if abs(cy - y) < 0.045 * task.height
            ]
            label = '/'.join(dict.fromkeys(n for n in names if n)) or f'row@{round(y)}'
            entries.append((label, y, bool(task._row_has_astrite(y))))
        return entries

    @wraps(original_scan_reward)
    def _scan_reward_list(task, title, boxes):
        if title == '限时奖励' and any(
            re.search(r'14\s*[/／]\s*14', b.name)
            for b in boxes
            if b.y > 0.72 * task.height
        ):
            task._claim_log['限时奖励'] = '14/14'
            return 0
        if title == '常驻奖励' and task._claim_log.get('常驻奖励') == '15/15':
            return 0
        initial_rows = _visible_in_progress_rows(task, boxes)
        for label, _, has_astrite in initial_rows:
            task.log_info(f'{title} 可见进行中条目：{label} (星声={has_astrite})')
        if any(has_astrite for _, _, has_astrite in initial_rows):
            result = original_scan_reward(task, title, boxes)
            if result is not None:
                return result

        # Scroll with -6 wheel steps so 15-card lists reach the bottom within 24 steps over RustDeskMCP,
        # and avoid relying on pre-claim expected counts that become stale right after claiming in-modal.
        if not task._reward_page(title, boxes) or task._label(boxes, '领取奖励', (0.81, 0.13, 0.95, 0.95)):
            return None
        tolerance = max(3, round(0.012 * task.height))
        prev_sig = None
        for _ in range(5):
            bar = task._reward_scrollbar()
            sig = tuple(
                (re.sub(r'\s+', '', b.name), round(b.center()[1] / tolerance))
                for b in boxes
                if 0.34 < b.x / task.width < 0.66 and 0.15 < b.center()[1] / task.height < 0.93
            )
            if (bar and bar[2] - bar[0] <= tolerance) or (sig and sig == prev_sig):
                break
            prev_sig = sig
            task.scroll_relative(0.55, 0.51, 8)
            task.sleep(0.4)
            boxes = task._read()
            if not task._reward_page(title, boxes):
                return None

        snap = getattr(task, 'screenshot', None)
        if callable(snap):
            snap(f'reward_{title}_top')
        unchanged_down = 0
        prev_down_sig = None
        seen_labels = set()
        for _ in range(24):
            if not task._reward_page(title, boxes) or task._label(boxes, '领取奖励', (0.81, 0.13, 0.95, 0.95)):
                return None
            bar = task._reward_scrollbar()
            for label, _, has_astrite in _visible_in_progress_rows(task, boxes, bar):
                if label not in seen_labels:
                    task.log_info(f'{title} 扫描进行中条目：{label} (星声={has_astrite})')
                seen_labels.add(label)
                if title == '限时奖励' and '累计购买商品' in label:
                    task._need_shop_buy = True
                if has_astrite:
                    return 1
            down_sig = tuple(
                (re.sub(r'\s+', '', b.name), round(b.center()[1] / tolerance))
                for b in boxes
                if 0.34 < b.x / task.width < 0.66 and 0.15 < b.center()[1] / task.height < 0.93
            )
            if bar and bar[1] - bar[3] <= tolerance:
                if callable(snap):
                    snap(f'reward_{title}_bottom')
                task.log_info(f'{title} 已核对至列表底部，共 {len(seen_labels)} 条进行中且均无星声')
                return 0
            if prev_down_sig is not None and down_sig == prev_down_sig:
                unchanged_down += 1
                if unchanged_down >= 2 and down_sig:
                    if callable(snap):
                        snap(f'reward_{title}_bottom')
                    task.log_info(f'{title} 列表滚动已到底静止，共 {len(seen_labels)} 条进行中且均无星声')
                    return 0
            else:
                unchanged_down = 0
            prev_down_sig = down_sig
            task.scroll_relative(0.55, 0.51, -6)
            task.sleep(0.42)
            boxes = task._read()
        return None

    @wraps(original_claim)
    def _claim_rewards(task, title, button):
        for _ in range(4):
            boxes = task._read()
            if _tutorial(task, boxes):
                continue
            if (
                task._label(boxes, '档案管理', (0, 0, 0.25, 0.14), contains=True)
                or task._label(boxes, '档案读取', (0.04, 0.10, 0.28, 0.24), contains=True)
                or (
                    task._label(boxes, '档案存储', (0.05, 0.12, 0.25, 0.22), contains=True)
                    and task._label(boxes, '暂无存档', (0.15, 0.40, 0.85, 0.85))
                )
            ):
                task.click(0.954, 0.068, after_sleep=0.75)
                continue
            refreshed = task._label(boxes, title, (0, 0.42, 0.22, 0.9))
            if refreshed is not None:
                button = refreshed
            break
        return original_claim(task, title, button)

    anniversary_pans = (('a', 0.95), ('a', 0.95), ('w', 0.80), ('s', 0.95), ('d', 0.95))

    @wraps(original_anniversary)
    def _play_anniversary_map(task, boxes):
        if hall := task._anniversary_hall(boxes):
            task._savemyliver_anniv_step = 0
            task._enter_location(hall)
            return True
        wide_hall = next(
            (
                b for b in boxes
                if re.sub(r'\s+', '', b.name) == '礼堂'
                and 0.08 <= b.center()[0] / task.width <= 0.95
                and 0.16 <= b.center()[1] / task.height <= 0.90
                and not (b.center()[0] > 0.71 * task.width and b.center()[1] < 0.36 * task.height)
            ),
            None,
        )
        if wide_hall is not None:
            task._savemyliver_anniv_step = 0
            task._enter_location(wide_hall)
            return True
        step = getattr(task, '_savemyliver_anniv_step', 0)
        if step < len(anniversary_pans):
            key, hold = anniversary_pans[step]
            task._savemyliver_anniv_step = step + 1
            task.log_info(f'百年校庆平移寻找礼堂：{key} ({step + 1}/{len(anniversary_pans)})')
            task.send_key(key, down_time=hold, after_sleep=0.55)
            return True
        marker, directions = task._map_marker(boxes)
        if marker is not None:
            task._savemyliver_anniv_step = 0
            task.log_info(f'百年校庆先访问可见事件地点：{marker.name}')
            task._enter_location(marker)
            return True
        if directions:
            task._savemyliver_anniv_step = 0
            task.send_key(directions[0], down_time=0.85, after_sleep=0.55)
            return True
        return original_anniversary(task, boxes)

    @wraps(original_schedule_activity)
    def _schedule_activity(task, tabs, activities, slot):
        sx, sy = slot.center()
        # Ensure the Evening (傍晚) slot is actively selected after a Daytime commission auto-selects 日间.
        target_x = max(sx, round(0.295 * task.width)) if sx >= 0.22 * task.width else sx
        task.click(target_x, sy, down_time=0.14, after_sleep=0.35)
        if original_schedule_activity(task, tabs, activities, slot):
            return True
        boxes = task._read()
        _tutorial(task, boxes)
        task.log_info('重新选中傍晚时段并重试排课页签')
        task.click(target_x, sy, down_time=0.16, after_sleep=0.50)
        all_tabs = tuple(dict.fromkeys((*tabs, 0.713, 0.654, 0.773, 0.832)))
        fallback_acts = tuple(
            dict.fromkeys((*activities, '理科课程', '文科课程', '日常锻炼', '校园清洁', '居家休息'))
        )
        return original_schedule_activity(task, all_tabs, fallback_acts, slot)

    def _record_skipped_point(task, rx, ry):
        pts = getattr(task, '_savemyliver_skipped_pts', None)
        if pts is None or getattr(task, '_savemyliver_skipped_date', None) != task._active_date:
            pts = set()
            task._savemyliver_skipped_pts = pts
            task._savemyliver_skipped_date = task._active_date
        pts.add((rx, ry))

    @wraps(original_buy_in_shop)
    def _buy_in_shop(task, boxes):
        original_buy_in_shop(task, boxes)
        if not task._need_shop_buy or task._shop_buys >= 3:
            task._skipped_outings.add('学院商店')
            last = getattr(task, '_savemyliver_last_entered', None)
            if last and last[0] == task._active_date:
                _record_skipped_point(task, last[1], last[2])

    @wraps(original_enter_location)
    def _enter_location(task, location):
        lx, ly = location.center()
        rx, ry = lx / task.width, ly / task.height
        task._savemyliver_last_entered = (task._active_date, rx, ry)
        result = original_enter_location(task, location)
        after_boxes = task._read()
        still_on_map = any(
            0.46 <= b.center()[0] / task.width <= 0.68
            and 0.02 <= b.center()[1] / task.height <= 0.14
            and re.search(r'个人背|个入背', re.sub(r'\s+', '', b.name))
            for b in after_boxes
        )
        if still_on_map:
            cleaned = re.sub(r'\s+', '', location.name)
            task._skipped_outings.add(cleaned)
            _record_skipped_point(task, rx, ry)
        return result

    @wraps(original_visit_location)
    def _visit_location(task, boxes):
        before_skipped = set(task._skipped_outings)
        result = original_visit_location(task, boxes)
        if len(task._skipped_outings) > len(before_skipped):
            last = getattr(task, '_savemyliver_last_entered', None)
            if last and last[0] == task._active_date:
                _record_skipped_point(task, last[1], last[2])
        return result

    @wraps(original_skipped_outing)
    def _skipped_outing(task, boxes, marker):
        if original_skipped_outing(task, boxes, marker):
            return True
        if not task._skipped_outings:
            return False
        mx, my = marker.center()
        rx, ry = mx / task.width, my / task.height
        if getattr(task, '_savemyliver_skipped_date', None) == task._active_date and not getattr(
            task, '_scanned_festival', False
        ):
            for sx, sy in getattr(task, '_savemyliver_skipped_pts', ()):
                if abs(rx - sx) < 0.06 and abs(ry - sy) < 0.06:
                    return True
        if '中央广场' in task._skipped_outings:
            if not getattr(task, '_scanned_festival', False) and 0.22 <= rx <= 0.38 and 0.55 <= ry <= 0.71:
                return True
            if getattr(task, '_scanned_festival', False) and rx < 0.24 and ry > 0.40:
                return True
        for box in boxes:
            cleaned = re.sub(r'\s+', '', box.name)
            if any(skipped in cleaned for skipped in task._skipped_outings):
                bx, by = box.center()
                if abs(bx - mx) < 0.11 * task.width and -0.04 * task.height <= by - my < 0.13 * task.height:
                    return True
        return False

    @wraps(original_play)
    def _play_step(task, boxes, date):
        cancel = _commission_cap_cancel(task, boxes)
        if cancel is not None:
            from src.task.GalGameTask import COURSES

            active = date or task._active_date
            for room_name in (*COURSES, None, task._current_room):
                task._skipped_commissions.add((active, room_name))
            if isinstance(cancel, tuple):
                task.click(*cancel, after_sleep=0.65)
            else:
                task.click(cancel, after_sleep=0.65)
            followup = task._read()
            if task._commission_offer(followup):
                task.click(0.954, 0.068, after_sleep=0.65)
            return True
        if original_play(task, boxes, date):
            task._savemyliver_pan_step = 0
            return True
        if not date:
            return False
        on_map = any(
            0.46 <= b.center()[0] / task.width <= 0.68
            and 0.02 <= b.center()[1] / task.height <= 0.14
            and re.search(r'个人背|个入背', re.sub(r'\s+', '', b.name))
            for b in boxes
        )
        if not on_map:
            return False
        step = getattr(task, '_savemyliver_pan_step', 0)
        if step >= len(pan_steps):
            return False
        key, hold = pan_steps[step]
        task._savemyliver_pan_step = step + 1
        task.log_info(f'校园地图未见目标地点，平移视角排查遮挡：{key} ({step + 1}/{len(pan_steps)})')
        task.send_key(key, down_time=hold, after_sleep=0.55)
        return True

    _play_step._savemyliver_galgame_hooks = True
    GalGameTask._resume_state = _resume_state
    GalGameTask._tutorial = _tutorial
    GalGameTask._reward_title = _reward_title
    GalGameTask._scan_reward_list = _scan_reward_list
    GalGameTask._claim_rewards = _claim_rewards
    GalGameTask._play_anniversary_map = _play_anniversary_map
    GalGameTask._schedule_activity = _schedule_activity
    GalGameTask._buy_in_shop = _buy_in_shop
    GalGameTask._enter_location = _enter_location
    GalGameTask._visit_location = _visit_location
    GalGameTask._skipped_outing = _skipped_outing
    GalGameTask._play_step = _play_step


def install_headless_dualpc_hooks(engine):
    from dualpc.combat import install_combat_hook
    from dualpc.compat import apply_game_patch
    from dualpc.continuation import install_continuation_hooks, recovery_option
    from dualpc.dialogue import install_dialogue_hook
    from dualpc.echo_tasks import install_boss_combat_hook, install_echo_task_hooks
    from dualpc.garden import install_garden_hook
    from dualpc.login import install_login_hook
    from dualpc.navigation import install_navigation_hooks
    from dualpc.nightmare import install_nightmare_hook
    from dualpc.recovery import install_combat_recovery_hook
    from dualpc.stamina import install_stamina_hook
    from dualpc.task_hooks import install_task_input_hook, install_task_lookup_hook

    apply_game_patch(engine)
    install_combat_hook()
    install_task_input_hook()
    install_task_lookup_hook()
    install_navigation_hooks()
    install_stamina_hook()
    install_echo_task_hooks()
    install_combat_recovery_hook()
    install_boss_combat_hook()
    install_garden_hook()
    install_garden_progress_hook()
    install_galgame_hooks()
    install_dialogue_hook()
    install_safe_guidebook_hook()
    install_continuation_hooks()
    install_login_hook()
    install_nightmare_hook()
    return recovery_option()


def register_daily(runtime):
    from src.task.DailyTask import (
        DailyTask,
        FarmEchoTask,
        ForgeryTask,
        GardenTask,
        MergeEchoTask,
        NightmareNestTask,
        SimulationTask,
        TacetTask,
    )
    from src.task.MouseResetTask import MouseResetTask

    class RemoteMouseResetTask(MouseResetTask):
        def run(self):
            # There is no local game pointer for the native helper to restore.
            return None

    executor = runtime.task_executor
    classes = (DailyTask, TacetTask, ForgeryTask, SimulationTask, NightmareNestTask,
               GardenTask, MergeEchoTask, FarmEchoTask, RemoteMouseResetTask)
    executor.onetime_tasks = [cls(executor=executor, app=runtime.headless_app) for cls in classes]
    for task in executor.onetime_tasks:
        task._native_vision = {'streamed': True, 'capture_card': True}
        task.after_init(executor=executor, scene=executor.scene)
    for task in executor.onetime_tasks:
        task.post_init()
    return executor.onetime_tasks[0]


DAILY_FARM_TARGETS = {
    'tacet': 'Tacet Suppression',
    'forgery': 'Forgery Challenge',
    'simulation': 'Simulation Challenge',
}
EVENT_TASKS = ('rahai-blocks', 'galgame', 'cultivation')


def register_event_task(runtime, event_name):
    if event_name == 'rahai-blocks':
        from src.task.RahaiBlocksTask import RahaiBlocksTask as target_cls

        executor = runtime.task_executor
        task = target_cls(executor=executor, app=runtime.headless_app)
        task._native_vision = {'streamed': True, 'capture_card': True}
        task.after_init(executor=executor, scene=executor.scene)
        task.post_init()
        executor.onetime_tasks = [task]
        return task
    if event_name == 'galgame':
        from src.task.GalGameTask import GalGameTask as target_cls

        executor = runtime.task_executor
        task = target_cls(executor=executor, app=runtime.headless_app)
        task._native_vision = {'streamed': True, 'capture_card': True}
        task.after_init(executor=executor, scene=executor.scene)
        task.post_init()
        executor.onetime_tasks = [task]
        return task
    if event_name == 'cultivation':
        from src.task.CultivationTask import CultivationTask

        register_daily(runtime)
        executor = runtime.task_executor
        task = CultivationTask(executor=executor, app=runtime.headless_app)
        task._native_vision = {'streamed': True, 'capture_card': True}
        task.after_init(executor=executor, scene=executor.scene)
        task.post_init()
        executor.onetime_tasks.append(task)
        return task
    raise ValueError(f'Unknown event task: {event_name!r}')


def preload_feature_set(task):
    """Load all resolution-scaled templates once before combat instead of lazy disk reloads."""
    executor = getattr(task, 'executor', None)
    feature_set = getattr(executor, 'feature_set', None)
    frame = getattr(task, 'frame', None)
    if feature_set is None or frame is None:
        return False
    if not feature_set.check_size(frame):
        return False
    return bool(feature_set.process_data(None))


def run_daily(task, device, checkpoint, report, *, execute, skip_additional_tasks=False,
              daily_farm=None, tacet_index=None, forgery_index=None, no_daily_nightmare=False):
    from okww.daily import observe_daily
    from src.task.DailyTask import ADDITIONAL_TASKS

    report['phase'] = 'verify_world'
    task.next_frame()
    preload_feature_set(task)
    report['active_team_world'] = bool(task.in_team_and_world())
    checkpoint('before')
    if not execute:
        report['outcome'] = 'observation_only'
        return
    if not report['active_team_world']:
        raise RuntimeError('Daily requires the Wuthering Waves world with an active team')
    original_config = task.config
    overrides = {}
    if skip_additional_tasks:
        overrides[ADDITIONAL_TASKS] = []
        report['skipped_additional_tasks'] = True
    if daily_farm is not None:
        overrides['Which to Farm'] = DAILY_FARM_TARGETS[daily_farm]
        report['daily_farm'] = DAILY_FARM_TARGETS[daily_farm]
    if tacet_index is not None:
        overrides['Which Tacet Suppression to Farm'] = tacet_index
    if forgery_index is not None:
        overrides['Which Forgery Challenge to Farm'] = forgery_index
    if no_daily_nightmare:
        overrides['Farm Nightmare Nest for Daily Echo'] = False
    if overrides:
        task.config = dict(original_config)
        task.config.update(overrides)
    device.permit()
    device.armed = True
    try:
        report['phase'] = 'native_daily'
        task.run()
        report['native_daily_returned'] = True
        report['phase'] = 'verify_activity'
        report.update(observe_daily(task))
        checkpoint('daily-verification')
        report['outcome'] = 'reward_review_required' if report['daily_points'] >= 100 else 'unconfirmed'
    finally:
        device.armed = False
        task.config = original_config


def run_garden(task, device, checkpoint, report, *, execute):
    from dualpc.garden import in_active_garden

    report['phase'] = 'verify_world'
    task.next_frame()
    preload_feature_set(task)
    active_world = bool(task.in_team_and_world() or task.book_is_open())
    active_garden = False if active_world else bool(in_active_garden(task))
    report['active_team_world'] = active_world
    report['active_garden'] = active_garden
    checkpoint('before')
    if not execute:
        report['outcome'] = 'observation_only'
        return
    if not active_world and not active_garden:
        raise RuntimeError('Garden requires the Wuthering Waves world, guidebook or an active Garden round')
    device.permit()
    device.armed = True
    try:
        report['phase'] = 'native_garden'
        task.run()
        report['native_garden_returned'] = True
        report['phase'] = 'verify_garden'
        task.next_frame()
        points = task.read_weekly_garden_progress()
        completed = bool(points is not None and points >= 6000)
        report.update(
            garden_points=points,
            garden_completed=completed,
            rewards_require_visual_review=True,
        )
        checkpoint('garden-verification')
        report['outcome'] = 'reward_review_required' if completed else 'unconfirmed'
    finally:
        device.armed = False


def run_event(task, device, checkpoint, report, *, event_name, execute):
    report['phase'] = 'verify_event'
    report['event_task'] = event_name
    task.next_frame()
    preload_feature_set(task)
    if event_name == 'rahai-blocks':
        stages = task._stage_list()
        resume = not stages and bool(
            task._reward()
            or task._settlement_score() is not None
            or task._score_result() is not None
            or task._score()
            or task._reset_prompt()
            or task._active_badge_board()
        )
        ready = bool(stages or resume)
        report['visible_stages'] = len(stages)
        report['event_resume'] = resume
    elif event_name == 'galgame':
        task.reset_to_start()
        ready = bool(task.verify_start_state())
        report['shores_start_distance'] = getattr(task, '_shores_start_distance', None)
    elif event_name == 'cultivation':
        ready = bool(task.in_team_and_world() or task.book_is_open() or task.is_cultivation_page())
    else:
        raise ValueError(f'Unknown event task: {event_name!r}')
    report['event_ready'] = ready
    checkpoint('before')
    if not execute:
        report['outcome'] = 'observation_only'
        return
    if not ready:
        raise RuntimeError(f'Event task {event_name} start state is not verified on the current screen')
    device.permit()
    device.armed = True
    try:
        report['phase'] = f'native_event_{event_name}'
        result = task.run()
        report['native_event_returned'] = True
        if result is not None:
            report['event_result'] = result
        report['phase'] = 'verify_event_after'
        task.next_frame()
        checkpoint('event-verification')
        report['rewards_require_visual_review'] = True
        report['outcome'] = 'reward_review_required'
    finally:
        device.armed = False


def run(pid, execute, peer, title, *, daily=False, garden=False, event=None, engine=ENGINE, evidence_dir=None,
        allow_isolated_desktop=False, skip_additional_tasks=False,
        daily_farm=None, tacet_index=None, forgery_index=None, no_daily_nightmare=False,
        url='http://127.0.0.1:59940/mcp'):
    if not peer.isascii() or not peer.isdecimal() or not title.startswith(peer + '@'):
        raise ValueError('Use the reviewed device ID and its complete RustDeskMCP window title')
    if not title.endswith(' - Remote Desktop - RustDeskMCP'):
        raise ValueError('Unexpected RustDeskMCP window title')
    engine = engine.resolve()
    if Path(sys.executable).resolve() != (engine / 'runtime/python.exe').resolve():
        raise RuntimeError('Use runtime/python.exe from the selected OKWW-DualPC installation')
    parsed_url = urlsplit(url)
    mcp_port = parsed_url.port or (443 if parsed_url.scheme == 'https' else 80)
    if not verify_mcp_listener(pid, port=mcp_port):
        raise RuntimeError(f'Port {mcp_port} is not owned by the expected RustDeskMCP process')
    user = ctypes.windll.user32
    user.GetForegroundWindow.restype = wintypes.HWND
    user.FindWindowW.restype = wintypes.HWND
    desktop_name = current_desktop_name()
    foreground = user.GetForegroundWindow()
    interactive_desktop = desktop_name.lower() == 'default' or bool(foreground)
    if not interactive_desktop and not allow_isolated_desktop:
        raise RuntimeError(
            f'Non-interactive desktop {desktop_name!r} cannot observe host foreground; '
            'run from the interactive console or pass --allow-isolated-desktop explicitly'
        )
    if sum((bool(daily), bool(garden), event is not None)) > 1:
        raise ValueError('Select at most one of daily, garden or event')
    if event is not None and event not in EVENT_TASKS:
        raise ValueError(f'Unsupported event task: {event!r}')
    timeout = 7200 if event == 'galgame' else (3600 if (garden or event is not None) else (1800 if daily else 300))
    deadline = time.monotonic() + timeout
    end, changed = threading.Event(), threading.Event()
    last_listener_check = [0.0]
    prefix = f'event-{event}-' if event else ('garden-' if garden else ('daily-' if daily else 'combat-'))
    parent = evidence_dir or ROOT / 'runs/services/rustdesk/dualpc'
    directory = parent.resolve() / (prefix + uuid.uuid4().hex)
    directory.mkdir(parents=True)
    original_directory, original_argv, original_sys_path = Path.cwd(), sys.argv, list(sys.path)
    print('Evidence:', directory, flush=True)
    def guard():
        require_no_safety_stop(ROOT)
        now = time.monotonic()
        if (directory / 'STOP').exists() or now >= deadline:
            raise RuntimeError('STOP requested or task exceeded its deadline')
        if now - last_listener_check[0] >= 0.25:
            if not verify_mcp_listener(pid, port=mcp_port):
                raise RuntimeError(f'RustDeskMCP listener {mcp_port} disappeared or PID changed')
            last_listener_check[0] = now
        if interactive_desktop:
            if changed.is_set() or not foreground or user.GetForegroundWindow() != foreground:
                raise RuntimeError('Local foreground changed')
            hwnd = user.FindWindowW(None, title)
            owner = wintypes.DWORD()
            if not hwnd or hwnd == foreground or not user.GetWindowThreadProcessId(wintypes.HWND(hwnd), ctypes.byref(owner)) or owner.value != pid:
                raise RuntimeError('Original background RustDeskMCP game window not verified')
    def monitor():
        while not end.wait(.025):
            if interactive_desktop and user.GetForegroundWindow() != foreground:
                changed.set()
    adapter = RustDeskMcpAdapter(url=url, read_only=not execute)
    control = CombatControl(adapter) if execute else RustDeskMcpControl(adapter)
    report = {'peer': peer, 'execute': execute, 'phase': 'connect',
              'outcome': 'not_started', 'input_attempts': 0,
              'desktop': desktop_name, 'foreground_monitored': interactive_desktop}
    dev = None
    thread = threading.Thread(target=monitor, daemon=True)
    thread.start()
    lease = (
        WindowLease(window_lock_dir(ROOT), 'rustdesk:' + peer)
        if execute
        else contextlib.nullcontext()
    )
    try:
        with lease, control:
            guard()
            state = control.connect(peer)
            guard()
            if state.get('display') != 0:
                raise RuntimeError('Unexpected selected display')
            owner = adapter.session, adapter.actual_session
            def permit():
                guard()
                if not control.connected or control.peer_id != peer or owner != (adapter.session, adapter.actual_session):
                    raise RuntimeError('Pinned desktop identity changed')
            report['phase'] = 'initialize_runtime'
            sys.path[:0] = [str(engine / 'vendor/ok-script'), str(engine)]
            sys.argv = [str(engine / 'main_dualpc.py'), '--headless']
            os.chdir(engine)
            recovery = install_headless_dualpc_hooks(engine)
            from config import config
            from ok import OK
            from src.task.TacetTask import TacetTask
            settings = {k: v for k, v in config.items() if k not in {'windows', 'adb', 'browser', 'gui', 'blur_area', 'git_update', 'update_pyappify'}}
            settings.update(use_gui=False, use_overlay=False, locale='zh_CN', allow_unicode_install_path=True,
                            config_folder=str(directory / 'configs'), trigger_tasks=[], onetime_tasks=[], custom_tasks=False,
                            screenshots_folder=str(directory), log_file=str(directory / 'okww.log'),
                            error_log_file=str(directory / 'errors.log'), check_mutex=False, mcp={'enabled': False})
            settings['global_configs'] = [*settings.get('global_configs', ()), recovery]
            settings['supported_resolution'] = dict(settings['supported_resolution'], force_ratio=True)
            settings['template_matching'] = dict(settings['template_matching'], coco_feature_json=str(engine / 'assets/coco_annotations.json'))
            rt = OK(settings)
            try:
                ex = rt.task_executor
                if not ex or ex.trigger_tasks or ex.method is not None or ex.interaction is not None:
                    raise RuntimeError('Unexpected device or trigger owner')
                dev = CombatDevice(control, permit, timeout=timeout)
                ex.device_manager.hwnd_window = types.SimpleNamespace(
                    hwnd=0, top_hwnd=0, pid=0, exists=True, visible=True, pos_valid=True,
                    exe_full_path='', frame_aspect_ratio=16 / 9, hwnd_title='鸣潮', title='鸣潮',
                    width=1920, height=1080, window_width=1920, window_height=1080,
                    stop=lambda: None,
                )
                ex.device_manager.capture_method = ex.device_manager.interaction = dev
                ex.device_manager.get_preferred_device = lambda: {'imei': 'pinned-rustdesk'} if dev.connected() else None
                ex.paused = False
                ex.thread = threading.current_thread()
                if event is not None:
                    task = register_event_task(rt, event)
                elif daily or garden:
                    daily_task = register_daily(rt)
                    if garden:
                        from src.task.GardenTask import GardenTask

                        task = ex.get_task_by_class(GardenTask)
                    else:
                        task = daily_task
                else:
                    task = TacetTask(executor=ex, app=rt.headless_app)
                    task._native_vision = {'streamed': True, 'capture_card': True}
                    task.after_init(executor=ex, scene=ex.scene)
                    task.post_init()
                task._enabled = True
                ex.current_task = task
                if ex.interaction is not dev or ex.method is not dev:
                    raise RuntimeError('Executor bypassed the remote device')
                # Do not allow the generic combat helper to claim an incidental monthly card.
                task.should_check_monthly_card = lambda: False
                def checkpoint(label):
                    permit()
                    control.capture_image()[0].save(directory / (label + '.png'))
                if event is not None:
                    run_event(task, dev, checkpoint, report, event_name=event, execute=execute)
                elif garden:
                    run_garden(task, dev, checkpoint, report, execute=execute)
                elif daily:
                    run_daily(task, dev, checkpoint, report, execute=execute,
                              skip_additional_tasks=skip_additional_tasks,
                              daily_farm=daily_farm, tacet_index=tacet_index,
                              forgery_index=forgery_index, no_daily_nightmare=no_daily_nightmare)
                else:
                    report['phase'] = 'single_battle'
                    task.next_frame()
                    preload_feature_set(task)
                    report.update(single_battle(task, dev, checkpoint, execute=execute))
                    if not execute:
                        report['outcome'] = 'observation_only'
            except Exception:
                if (daily or garden or event is not None) and adapter.last_frame is not None:
                    adapter.last_frame.copy_image().save(directory / 'last-observed.png')
                raise
            finally:
                if dev:
                    dev.armed = False
                rt.quit()
    except Exception as exc:
        report.update(outcome='stopped', error=str(exc) or type(exc).__name__)
        raise
    finally:
        sys.path[:] = original_sys_path
        sys.argv = original_argv
        os.chdir(original_directory)
        end.set()
        thread.join(1)
        fg_unchanged = (not changed.is_set() and user.GetForegroundWindow() == foreground) if interactive_desktop else None
        report.update(input_attempts=dev.attempts if dev else 0, foreground_unchanged=fg_unchanged)
        (directory / 'result.json').write_text(json.dumps(report, indent=2), encoding='utf-8')
        print(json.dumps(report), flush=True)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--mcp-pid', type=int, required=True)
    parser.add_argument('--peer-id', required=True)
    parser.add_argument('--url', default='http://127.0.0.1:59940/mcp', help='RustDeskMCP local HTTP endpoint')
    parser.add_argument('--window-title', required=True)
    parser.add_argument('--daily', action='store_true', help='Select the native daily task')
    parser.add_argument('--garden', action='store_true', help='Select the native Weekly Garden task')
    parser.add_argument('--event', choices=EVENT_TASKS,
                        help='Observe one built-in event/cultivation task (rahai-blocks, galgame, cultivation)')
    parser.add_argument('--engine-dir', type=Path, default=ENGINE, help='Installed beta.127 workshop-engine directory')
    parser.add_argument('--evidence-dir', type=Path, help='Parent directory for evidence')
    parser.add_argument('--allow-isolated-desktop', action='store_true',
                        help='Allow running from a non-interactive sandbox desktop using TCP listener PID verification')
    parser.add_argument('--skip-additional-tasks', action='store_true',
                        help='Skip post-daily extra tasks (such as Weekly Garden) for this run only')
    parser.add_argument('--daily-farm', choices=sorted(DAILY_FARM_TARGETS),
                        help='Override Which to Farm for this daily run only')
    parser.add_argument('--tacet-index', type=int, help='1-based Tacet Suppression index for this daily run')
    parser.add_argument('--forgery-index', type=int, help='1-based Forgery Challenge index for this daily run')
    parser.add_argument('--no-daily-nightmare', action='store_true',
                        help='Skip Nightmare Nest echo fallback for this daily run')
    execute = parser.add_mutually_exclusive_group()
    execute.add_argument('--execute-one', action='store_true')
    execute.add_argument('--execute-daily', action='store_true')
    execute.add_argument('--execute-garden', action='store_true')
    execute.add_argument('--execute-event', choices=EVENT_TASKS,
                         help='Execute one built-in event/cultivation task (rahai-blocks, galgame, cultivation)')
    args = parser.parse_args()
    is_daily = args.daily or args.execute_daily
    is_garden = args.garden or args.execute_garden
    selected_event = args.execute_event or args.event
    if args.event and args.execute_event and args.event != args.execute_event:
        parser.error('--event and --execute-event must match when both are provided')
    if sum((bool(is_daily), bool(is_garden), selected_event is not None)) > 1 or (
        (is_daily or is_garden or selected_event is not None) and args.execute_one
    ):
        parser.error('Conflicting task selection flags')
    run(args.mcp_pid,
        bool(args.execute_one or args.execute_daily or args.execute_garden or args.execute_event),
        args.peer_id, args.window_title,
        daily=is_daily, garden=is_garden, event=selected_event, engine=args.engine_dir, evidence_dir=args.evidence_dir,
        allow_isolated_desktop=args.allow_isolated_desktop,
        skip_additional_tasks=args.skip_additional_tasks,
        daily_farm=args.daily_farm, tacet_index=args.tacet_index,
        forgery_index=args.forgery_index, no_daily_nightmare=args.no_daily_nightmare,
        url=args.url)
