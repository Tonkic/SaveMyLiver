"""Instance-local safeguards for the Yomori OKWW daily Tacet task."""
from __future__ import annotations

import time
from functools import wraps


def _enemy_visible(task):
    if task.check_health_bar():
        return True
    # has_target() may press Esc; use only the native template matcher here.
    locked, free = task.get_target_names()
    match = task.find_best_match_in_box(task.get_box_by_name(locked).scale(1.1), [locked, free], threshold=0.6)
    return bool(match and match.name == locked)


def _guard_character(task, char, checkpoint, stats):
    native = char.click_liberation
    if getattr(native, '_tacet_guard', False):
        return
    retry_after = 0.0

    @wraps(native)
    def cast(*args, **kwargs):
        nonlocal retry_after
        if time.monotonic() < retry_after or not char.is_current_char or task.in_liberation:
            return False
        # Preserve the native animation check, but do not loop on an unchanged icon
        # or probe the key when the native cooldown/availability check failed.
        ready = char.liberation_available
        attempted = False

        def once(*a, **kw):
            nonlocal attempted
            if attempted or not ready(*a, **kw):
                return False
            attempted = True
            return True

        if len(args) >= 3:
            args = (*args[:2], 0, *args[3:])
        else:
            kwargs['wait_if_cd_ready'] = 0
        char.liberation_available = once
        try:
            confirmed = native(*args, **kwargs)
        finally:
            char.liberation_available = ready
        if not attempted:
            return confirmed
        status = 'confirmed' if confirmed else 'unconfirmed'
        counts = stats[status]
        counts[char.name] = counts.get(char.name, 0) + 1
        task.log_info(f'Tacet liberation {char.name}: {status}')
        if confirmed:
            return True
        # A missed cast is not the end of combat. Do not continue on an unknown screen.
        retry_after = time.monotonic() + 2.5
        for _ in range(8):
            task.next_frame()
            visible, index, _ = task.in_team()
            if visible and index == char.index and _enemy_visible(task):
                if counts[char.name] == 1:
                    checkpoint(f'liberation-unconfirmed-{char.name}')
                return False
        checkpoint('combat-unconfirmed')
        raise RuntimeError('Tacet combat unconfirmed after liberation; stopped before reward navigation')

    cast._tacet_guard = True
    char.click_liberation = cast


def guard_tacet(task, checkpoint, report):
    """Keep OKWW in charge of combat; require fresh reward evidence before navigation."""
    load = task.load_chars
    combat = task.combat_once
    stats = report['tacet'] = {'confirmed': {}, 'unconfirmed': {}, 'reward_signals': 0}

    @wraps(load)
    def load_chars(*args, **kwargs):
        result = load(*args, **kwargs)
        if result:
            for char in task.chars:
                if char is not None and char.name in {'Aemeath', 'Linnai', 'Verina'}:
                    _guard_character(task, char, checkpoint, stats)
        return result

    @wraps(combat)
    def combat_once(*args, **kwargs):
        result = combat(*args, **kwargs)
        # Upstream also returns after catching NotInCombatException on skill timeout.
        consecutive = 0
        deadline = time.monotonic() + 5
        for _ in range(60):
            task.next_frame()
            if time.monotonic() >= deadline:
                break
            if task.in_team()[0] and not _enemy_visible(task) and task.find_treasure_icon():
                consecutive += 1
                if consecutive == 2:
                    stats['reward_signals'] += 1
                    checkpoint(f"tacet-reward-{stats['reward_signals']}")
                    return result
            else:
                consecutive = 0
        checkpoint('combat-unconfirmed')
        raise RuntimeError('Tacet reward icon not confirmed after combat; no reward navigation')

    task.load_chars = load_chars
    task.combat_once = combat_once
