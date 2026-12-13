"""Resume one interrupted OKWW Garden round from its equipped blessing dialog."""
from __future__ import annotations


def _equipped_confirm(task):
    # Separate regions prevent a card description or another column from
    # supplying the equipped state. Return only the observed button, never XY.
    for region, expected in (
        ((.50, .17, .73, .27), '幻梦祝福'),
        ((.285, .37, .45, .43), '祝福·幻梦机遇'),
        ((.30, .62, .43, .70), '已装备'),
        ((.75, .78, .92, .92), '确认'),
    ):
        boxes = task.ocr(*region, threshold=.85)
        if len(boxes) != 1 or boxes[0].name.strip().replace('・', '·') != expected:
            raise RuntimeError(f'Garden blessing not verified: expected {expected}')
    return boxes[0]


def resume_blessing(task, device, checkpoint, report, *, execute):
    report['phase'] = 'verify_equipped_blessing'
    task.next_frame()
    checkpoint('blessing-before')
    _equipped_confirm(task)
    task.next_frame()
    confirm = _equipped_confirm(task)
    report['equipped_blessing_verified'] = True
    if not execute:
        report['outcome'] = 'observation_only'
        return
    device.permit()
    device.armed = True
    try:
        report['phase'] = 'confirm_equipped_blessing'
        if not task.click(confirm, after_sleep=1):
            raise RuntimeError('Garden blessing confirmation not dispatched')
        start = task.wait_until(lambda: task.find_one('garden_start_game', threshold=.9),
                                time_out=6, settle_time=.2, raise_if_not_found=False)
        checkpoint('garden-entrance')
        if not start:
            raise RuntimeError('Garden entrance not verified after blessing')
        report['phase'] = 'resume_garden_start'
        if not task.click(start, after_sleep=1):
            raise RuntimeError('Garden start not dispatched')
        active = task.wait_until(lambda: task.find_one(['garden_next_day', 'garden_get_skip', 'garden_new_stage'],
                                                      threshold=.88),
                                 time_out=10, raise_if_not_found=False)
        checkpoint('garden-start')
        if not active:
            raise RuntimeError('Garden round not verified after start')
    finally:
        device.armed = False


def finish_one_round(task, device, checkpoint, report):
    """Use the installed loop and weekly claim path, never its auto-restart loop."""
    device.permit()
    device.armed = True
    try:
        report['phase'] = 'native_garden'
        task.run_garden_loop()
        report['phase'] = 'verify_garden'
        task.ensure_main(allow_book=True)
        task.open_garden_weekly_page()
        task.next_frame()
        first = task.read_weekly_garden_progress()
        task.next_frame()
        second = task.read_weekly_garden_progress()
        checkpoint('garden-verification')
        if first is None or first != second or not 0 <= first <= 6000:
            raise RuntimeError('Garden weekly progress not confirmed after resumed round')
        completed = first == 6000
        report.update(garden_points=first, garden_completed=completed, rewards_require_visual_review=True,
                      outcome='reward_review_required' if completed else 'unconfirmed')
    finally:
        device.armed = False
