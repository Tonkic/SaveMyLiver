"""Local OKWW-DualPC task runtime. Transport ownership belongs to the calling entrypoint."""

import shutil
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
ENGINE = ROOT / 'third_party/OKWW-DualPC-beta175/workshop-engine'
REMOTE_RETARGET_INTERVAL = 0.8
REMOTE_COMBAT_GRACE_SECONDS = 1.0
REMOTE_CON_HUE_TOLERANCE = 12
REMOTE_CON_MIN_SATURATION = 60
TERMINAL_CHECKPOINT_NAMES = (
    'daily-verification.png',
    'garden-verification.png',
    'event-verification.png',
    'after.png',
)
CLEAN_COMPACT_OUTCOMES = frozenset({'reward_review_required', 'reward_visible', 'observation_only'})
EPHEMERAL_SUBDIRS = ('configs', 'cache', '_ok_screenshots', 'log', 'notification', 'logs')


class _CacheCwdAnchor:
    def __init__(self, cache_root: Path):
        self._cache_root = cache_root

    def __truediv__(self, key):
        if str(key) == 'cache':
            return self._cache_root
        return Path.cwd() / key


class _SharedCachePathFactory:
    """Redirect `Path.cwd() / 'cache'` inside onnxocr without altering real Path calls."""

    def __init__(self, cache_root: Path):
        self._cache_root = cache_root

    def __call__(self, *args, **kwargs):
        return Path(*args, **kwargs)

    def cwd(self):
        return _CacheCwdAnchor(self._cache_root)

    def __getattr__(self, name):
        return getattr(Path, name)


def install_shared_cache_hook(cache_root: Path) -> Path:
    """Pin onnxocr OpenVINO/ONNX caches to one shared directory across runs."""
    resolved_root = cache_root.resolve()
    openvino_dir = resolved_root / 'openvino'
    openvino_dir.mkdir(parents=True, exist_ok=True)
    try:
        import onnxocr.predict_base as pb
    except ImportError:
        return openvino_dir
    pb.Path = _SharedCachePathFactory(resolved_root)
    pb._savemyliver_cache_root = resolved_root
    return openvino_dir


def configure_runtime_screenshots(runtime, *, keep_artifacts: bool) -> None:
    """Disable ok-script background process screenshots unless full artifacts are requested."""
    if keep_artifacts:
        return
    screenshot = getattr(runtime, 'screenshot', None)
    if screenshot is None:
        return
    screenshot.screenshot_folder = None
    screenshot.click_screenshot_folder = None


def shutdown_runtime(runtime) -> None:
    """Stop ok-script screenshot worker cleanly before exiting or compacting artifacts."""
    screenshot = getattr(runtime, 'screenshot', None)
    if screenshot is not None and hasattr(screenshot, 'stop'):
        screenshot.stop()
    runtime.quit()
    worker = getattr(screenshot, 'thread', None)
    if worker is not None and worker.is_alive():
        worker.join(timeout=1.0)


def _remove_tree_safe(path: Path, removed: list[str], warnings: list[str]) -> None:
    if path.is_symlink() or not path.exists():
        return
    try:
        if path.is_dir():
            shutil.rmtree(path)
        else:
            path.unlink()
        removed.append(path.name)
    except OSError as exc:
        warnings.append(f'{path.name}: {exc}')


def compact_run_artifacts(directory: Path, *, outcome: str, keep_artifacts: bool) -> dict[str, list[str]]:
    """Trim redundant per-run clutter on clean completion while keeping failure scenes intact."""
    removed: list[str] = []
    warnings: list[str] = []
    if keep_artifacts or not directory.is_dir():
        return {'removed': removed, 'warnings': warnings}

    # Always drop an empty placeholder screenshot dir even if the run ended early.
    placeholder = directory / '_ok_screenshots'
    if placeholder.is_dir() and not placeholder.is_symlink():
        try:
            if not any(placeholder.iterdir()):
                placeholder.rmdir()
                removed.append(placeholder.name)
        except OSError as exc:
            warnings.append(f'{placeholder.name}: {exc}')

    if outcome not in CLEAN_COMPACT_OUTCOMES:
        return {'removed': removed, 'warnings': warnings}

    for sub in EPHEMERAL_SUBDIRS:
        _remove_tree_safe(directory / sub, removed, warnings)

    if any((directory / name).is_file() for name in TERMINAL_CHECKPOINT_NAMES):
        _remove_tree_safe(directory / 'before.png', removed, warnings)

    return {'removed': removed, 'warnings': warnings}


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

        # Scroll with -6 wheel steps so 15-card lists reach the bottom within 24 steps,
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


def _is_remote_task(task):
    interaction = getattr(getattr(task, 'executor', None), 'interaction', None)
    return bool(getattr(interaction, 'is_remote', False))


def measure_streamed_con_arc(
    image,
    ring_index,
    *,
    con_hues,
    inner_ratio,
    outer_ratio,
    min_value,
    angle_bins,
    min_pixels_per_bin,
    hue_tolerance=REMOTE_CON_HUE_TOLERANCE,
    min_saturation=REMOTE_CON_MIN_SATURATION,
):
    """Measure concerto ring coverage with HSV tolerance for YUV420-compressed remote frames."""
    import cv2
    import numpy as np

    if image is None or image.size == 0 or not (0 <= ring_index < len(con_hues)):
        return 0
    if image.shape[:2] != (63, 63):
        image = cv2.resize(image, (63, 63))
    h, w = image.shape[:2]
    center_y, center_x = (h - 1) / 2, (w - 1) / 2
    hsv = cv2.cvtColor(image, cv2.COLOR_BGR2HSV)
    yy, xx = np.mgrid[0:h, 0:w]
    distance = np.hypot(yy - center_y, xx - center_x)
    band = (distance >= h * inner_ratio) & (distance <= h * outer_ratio + 1)
    hue_diff = np.abs(hsv[..., 0].astype(np.int16) - con_hues[ring_index])
    hue_diff = np.minimum(hue_diff, 180 - hue_diff)
    mask = (
        band
        & (hue_diff <= hue_tolerance)
        & (hsv[..., 1] >= min_saturation)
        & (hsv[..., 2] >= min_value)
    )
    angles = (np.degrees(np.arctan2(xx - center_x, center_y - yy)) + 360) % 360
    bin_size = 360 / angle_bins
    counts = np.bincount((angles[mask] / bin_size).astype(int) % angle_bins, minlength=angle_bins)
    covered = counts >= min_pixels_per_bin
    if covered.all():
        return 1
    if not covered.any():
        return 0
    bridged = covered.copy()
    for i in range(angle_bins):
        if not covered[i] and covered[i - 1] and covered[(i + 1) % angle_bins]:
            bridged[i] = True
    if bridged.all():
        return 1
    return min(float(bridged.sum()) / angle_bins, 0.99)


def install_remote_combat_hook():
    """Harden remote lock-on entry, retarget throttling, brief occlusion grace, and concerto detection."""
    from functools import wraps

    from src.combat.CombatCheck import CombatCheck
    from src.task import BaseCombatTask as base_combat_mod

    BaseCombatTask = base_combat_mod.BaseCombatTask

    if not getattr(CombatCheck.target_enemy, '_savemyliver_remote_combat', False):
        original_target = CombatCheck.target_enemy
        original_check = CombatCheck.do_check_in_combat
        original_reset = CombatCheck.reset_to_false

        def _end_reached(task):
            end_cond = getattr(task, 'combat_end_condition', None)
            return bool(end_cond is not None and end_cond())

        def _visible_health(task):
            return bool(task.in_team()[0] and task.check_health_bar())

        @wraps(original_reset)
        def reset_to_false(task, *args, **kwargs):
            task._remote_last_enemy_seen = None
            task._remote_used_grace = False
            return original_reset(task, *args, **kwargs)

        @wraps(original_target)
        def target_enemy(task, wait=True):
            if not _is_remote_task(task) or not wait:
                return original_target(task, wait=wait)
            if task.has_target():
                task._remote_last_enemy_seen = time.monotonic()
                return True
            in_combat = bool(getattr(task, '_in_combat', False))
            if _visible_health(task):
                if in_combat:
                    task._remote_last_enemy_seen = time.monotonic()
                    return True
                # Entering combat: send at most one throttled middle-click so a missed lock-on
                # template or network latency never stalls entry for target_enemy_time_out (10s).
                if task.middle_click(interval=REMOTE_RETARGET_INTERVAL):
                    task.next_frame()
                if task.has_target() or _visible_health(task):
                    task._remote_last_enemy_seen = time.monotonic()
                    return True
                return False
            if in_combat and task.in_team()[0] and not _end_reached(task):
                last_seen = getattr(task, '_remote_last_enemy_seen', None)
                if last_seen is not None and time.monotonic() - last_seen < REMOTE_COMBAT_GRACE_SECONDS:
                    task._remote_used_grace = True
                    return True
            timeout = max(0.0, float(getattr(task, 'target_enemy_time_out', 3)))
            deadline = time.monotonic() + timeout
            while time.monotonic() < deadline:
                if _end_reached(task):
                    return False
                task.middle_click(interval=REMOTE_RETARGET_INTERVAL)
                if task.has_target() or _visible_health(task):
                    task._remote_last_enemy_seen = time.monotonic()
                    return True
                task.next_frame()
                if task.has_target() or _visible_health(task):
                    task._remote_last_enemy_seen = time.monotonic()
                    return True
            return False

        @wraps(original_check)
        def do_check_in_combat(task, target):
            if not _is_remote_task(task):
                return original_check(task, target)
            scene = getattr(task, 'scene', None)
            scene_cached = bool(
                getattr(task, '_in_combat', False)
                and scene is not None
                and scene.in_combat() is not None
            )
            task._remote_used_grace = False
            result = original_check(task, target)
            if not getattr(task, '_in_combat', False):
                task._remote_last_enemy_seen = None
            elif result and not scene_cached and not getattr(task, '_remote_used_grace', False):
                task._remote_last_enemy_seen = time.monotonic()
            return result

        target_enemy._savemyliver_remote_combat = True
        CombatCheck.reset_to_false = reset_to_false
        CombatCheck.target_enemy = target_enemy
        CombatCheck.do_check_in_combat = do_check_in_combat

    if not getattr(BaseCombatTask.measure_con_arc, '_savemyliver_streamed_con', False):
        original_measure = BaseCombatTask.measure_con_arc

        @wraps(original_measure)
        def measure_con_arc(task, image, ring_index):
            base = original_measure(task, image, ring_index)
            if base == 1:
                return 1
            streamed = bool(getattr(task, '_native_vision', {}).get('streamed', False))
            if not (streamed or _is_remote_task(task)):
                return base
            relaxed = measure_streamed_con_arc(
                image,
                ring_index,
                con_hues=base_combat_mod.con_hues,
                inner_ratio=base_combat_mod.CON_RING_INNER_RATIO,
                outer_ratio=base_combat_mod.CON_RING_OUTER_RATIO,
                min_value=base_combat_mod.CON_MIN_VALUE,
                angle_bins=base_combat_mod.CON_ANGLE_BINS,
                min_pixels_per_bin=base_combat_mod.CON_MIN_PIXELS_PER_BIN,
            )
            return 1 if relaxed == 1 else max(base, relaxed)

        measure_con_arc._savemyliver_streamed_con = True
        BaseCombatTask.measure_con_arc = measure_con_arc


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
    install_remote_combat_hook()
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
              daily_farm=None, tacet_index=None, forgery_index=None, no_daily_nightmare=False,
              connect=None):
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
    if not report['active_team_world'] and connect is not None:
        report['phase'] = 'daily_connect'
        connect(task, device, report)
        device.permit()
        task.next_frame()
        report['active_team_world'] = bool(task.in_team_and_world())
        if report['active_team_world']:
            checkpoint('connected-world')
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
