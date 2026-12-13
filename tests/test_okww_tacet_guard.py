from pathlib import Path
from types import SimpleNamespace

import pytest


@pytest.fixture
def fight(monkeypatch):
    monkeypatch.syspath_prepend(str(Path(__file__).resolve().parents[1] / 'tools'))
    from okww.tacet_guard import guard_tacet

    events, report = [], {}
    char = SimpleNamespace(name='Aemeath', index=0, is_current_char=True, liberation_available=lambda: True)
    state = SimpleNamespace(enemy=True, team=True, reward=False, animation=False)

    def native_cast(wait_if_cd_ready=0.1):
        while char.liberation_available():
            events.append('cast')
            if state.animation:
                return True
            if events.count('cast') > 4:
                raise AssertionError('upstream would keep clicking for 15 s')
        return False

    char.click_liberation = native_cast
    task = SimpleNamespace(load_chars=lambda: True, chars=[char], combat_once=lambda **kw: True,
                           next_frame=lambda: events.append('frame'), check_health_bar=lambda: state.enemy,
                           in_team=lambda: (state.team, 0, 3), get_target_names=lambda: ('locked', 'free'),
                           get_box_by_name=lambda _: SimpleNamespace(scale=lambda _: None),
                           find_best_match_in_box=lambda *a, **kw: None,
                           find_treasure_icon=lambda: state.reward, in_liberation=False,
                           log_info=lambda msg: None)
    guard_tacet(task, events.append, report)
    task.load_chars()
    task.load_chars()
    return task, char, state, events, report


def test_stuck_ready_icon_yields_without_loop_or_false_success(fight):
    _, char, _, events, report = fight
    assert not char.click_liberation()
    assert not char.click_liberation()
    assert events.count('cast') == 1
    assert report['tacet']['unconfirmed'] == {'Aemeath': 1}
    assert char.liberation_available()


def test_confirmed_animation_uses_native_return(fight):
    _, char, state, events, report = fight
    state.animation = True
    assert char.click_liberation()
    assert events.count('cast') == 1
    assert report['tacet']['confirmed'] == {'Aemeath': 1}


def test_missing_enemy_after_failed_cast_never_blindly_continues(fight):
    _, char, state, events, _ = fight
    state.enemy = False
    with pytest.raises(RuntimeError, match='unconfirmed'):
        char.click_liberation()
    assert events.count('cast') == 1


@pytest.mark.parametrize('enemy,team,reward', [(True, True, True), (False, True, False), (False, False, True)])
def test_combat_return_without_reward_witness_blocks_navigation(fight, enemy, team, reward):
    task, _, state, events, report = fight
    state.enemy, state.team, state.reward = enemy, team, reward
    with pytest.raises(RuntimeError, match='reward'):
        task.combat_once(target=True)
    assert report['tacet']['reward_signals'] == 0
    assert 'combat-unconfirmed' in events


def test_reward_requires_consecutive_clear_frames(fight):
    task, _, state, events, report = fight
    state.enemy = False
    readings = iter([True, False, True, True])
    task.find_treasure_icon = lambda: next(readings)
    assert task.combat_once(target=True)
    assert events.count('frame') == 4
    assert report['tacet']['reward_signals'] == 1
