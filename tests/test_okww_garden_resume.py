from types import SimpleNamespace

import pytest


@pytest.mark.parametrize('case', ['ready', 'read_only', 'changed', 'other_card', 'ambiguous', 'no_start', 'no_round'])
def test_only_resume_confirmed_garden_blessing(monkeypatch, case):
    from pathlib import Path

    monkeypatch.syspath_prepend(str(Path(__file__).resolve().parents[1] / 'tools'))
    from okww.garden_resume import resume_blessing

    frames, clicks, labels, report = [], [], [], {}
    device = SimpleNamespace(armed=False, permit=lambda: None)
    start = SimpleNamespace(name='garden_start_game')
    day = SimpleNamespace(name='garden_next_day')
    confirm = SimpleNamespace(name='确认')

    def ocr(x, y, right, bottom, **kwargs):
        if y < .3:
            return [] if case == 'changed' and len(frames) == 2 else [SimpleNamespace(name='幻梦祝福')]
        if y < .5:
            return [SimpleNamespace(name='祝福·幻梦机遇')]
        if y < .7:
            return [] if case == 'other_card' else [SimpleNamespace(name='已装备')]
        return [confirm] * (2 if case == 'ambiguous' else 1)

    def find_one(name, **kwargs):
        if name == 'garden_start_game':
            return start if clicks == [confirm] and case != 'no_start' else None
        return day if clicks == [confirm, start] and case != 'no_round' else None

    def click(box, **kwargs):
        assert device.armed
        clicks.append(box)
        return True

    task = SimpleNamespace(next_frame=lambda: frames.append(1), ocr=ocr, click=click,
                           find_one=find_one, wait_until=lambda check, **kw: check())
    if case in {'ready', 'read_only'}:
        resume_blessing(task, device, labels.append, report, execute=case == 'ready')
        assert report['equipped_blessing_verified'] and len(frames) >= 2
        assert clicks == ([confirm, start] if case == 'ready' else [])
        if case == 'read_only':
            assert report['outcome'] == 'observation_only'
    else:
        with pytest.raises(RuntimeError):
            resume_blessing(task, device, labels.append, report, execute=True)
        assert clicks == {'no_start': [confirm], 'no_round': [confirm, start]}.get(case, [])
    assert not device.armed


@pytest.mark.parametrize('scores, outcome', [((6000, 6000), 'reward_review_required'),
                                            ((3000, 3000), 'unconfirmed'),
                                            ((3000, 6000), None), ((None, None), None)])
def test_resume_never_restarts_after_settlement(monkeypatch, scores, outcome):
    from pathlib import Path

    monkeypatch.syspath_prepend(str(Path(__file__).resolve().parents[1] / 'tools'))
    from okww.garden_resume import finish_one_round

    actions, report = [], {}
    device = SimpleNamespace(armed=False, permit=lambda: None)
    points = iter(scores)
    task = SimpleNamespace(run_garden_loop=lambda: actions.append('round'),
                           ensure_main=lambda **kw: actions.append('main'),
                           open_garden_weekly_page=lambda: actions.append('claim'),
                           next_frame=lambda: actions.append('frame'), read_weekly_garden_progress=lambda: next(points))
    if outcome is None:
        with pytest.raises(RuntimeError, match='weekly progress'):
            finish_one_round(task, device, actions.append, report)
    else:
        finish_one_round(task, device, actions.append, report)
        assert report['outcome'] == outcome and report['rewards_require_visual_review']
    assert not device.armed
    assert actions == ['round', 'main', 'claim', 'frame', 'frame', 'garden-verification']
