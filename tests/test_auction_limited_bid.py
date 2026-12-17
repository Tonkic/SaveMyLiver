from pathlib import Path
from runpy import run_path

BID = run_path(str(Path(__file__).parents[1] / 'event_packs/zzz/auction-tycoon/skills/limited_bid.py'))
LimitedBid = BID['LimitedBid']
CAP = 174_146


def action(bid, quote, cap=CAP, can_raise=True):
    return bid.plan(quote=quote, cap=cap, can_raise=can_raise)


def opened():
    bid = LimitedBid()
    assert action(bid, 80_000) == ('raise', 100_000)
    bid.selected(80_000, 100_000)
    assert action(bid, 80_000) is None
    assert action(bid, 100_000) == ('submit', 100_000)
    bid.submitted(100_000)
    return bid


def lead(bid):
    for _ in range(2):
        bid.observe(leading=True, open_for_bid=False)


def reopened(bid):
    bid.observe(leading=False, open_for_bid=True)


def test_opening_does_not_chase_an_unverified_submission():
    bid = opened()
    for _ in range(4):
        reopened(bid)
    assert action(bid, 120_000) is None
    assert bid.follows == 0


def test_two_confirmed_followups_then_stop():
    bid = opened()
    lead(bid)
    reopened(bid)
    assert action(bid, 100_000) is None
    reopened(bid)
    assert action(bid, 100_000) == ('raise', 120_000)
    bid.selected(100_000, 120_000)
    assert action(bid, 120_000) == ('submit', 120_000)
    bid.submitted(120_000)
    bid.rejected()
    assert action(bid, 140_000) == ('submit', 140_000)
    bid.submitted(140_000)
    bid.rejected()
    assert action(bid, 140_000) is None
    assert action(bid, 160_000) is None
    assert bid.follows == 2


def test_rejection_does_not_allow_jump_or_lift_cap():
    bid = opened()
    bid.rejected()
    assert action(bid, 160_000, 200_000) is None
    assert action(bid, 100_000, 119_000) is None
    assert action(bid, 100_000, 200_000) is None
    assert bid.ceiling == 119_000


def test_unexpected_price_after_selection_blocks_all_submissions():
    bid = opened()
    bid.rejected()
    assert action(bid, 100_000) == ('raise', 120_000)
    bid.selected(100_000, 120_000)
    assert action(bid, 140_000) is None
    assert action(bid, 120_000) is None


def test_lead_glitch_then_open_is_not_evidence():
    bid = opened()
    bid.observe(leading=True, open_for_bid=False)
    for _ in range(3):
        reopened(bid)
    assert action(bid, 100_000) is None


def test_return_to_lead_clears_follow_permission():
    bid = opened()
    lead(bid)
    reopened(bid)
    reopened(bid)
    assert action(bid, 120_000) == ('submit', 120_000)
    lead(bid)
    assert action(bid, 120_000) is None


def test_opening_reaches_highest_affordable_step_before_submission():
    bid = LimitedBid(opening_to_cap=True)
    for quote in range(80_000, 200_000, 20_000):
        expected = quote + 20_000
        assert action(bid, quote, 212_306) == ('raise', expected)
        bid.selected(quote, expected)
        assert action(bid, quote, 212_306) is None
    assert action(bid, 200_000, 212_306) == ('submit', 200_000)
    bid.submitted(200_000)
    bid.rejected()
    assert action(bid, 220_000, 300_000) is None
    assert bid.follows == 0


def test_opening_step_rejects_a_jump_even_below_cap():
    bid = LimitedBid(opening_to_cap=True)
    assert action(bid, 80_000, 212_306) == ('raise', 100_000)
    bid.selected(80_000, 100_000)
    assert action(bid, 120_000, 212_306) is None
    assert action(bid, 100_000, 212_306) is None


def test_opening_step_does_not_submit_above_reduced_cap():
    bid = LimitedBid(opening_to_cap=True)
    assert action(bid, 80_000, 212_306) == ('raise', 100_000)
    bid.selected(80_000, 100_000)
    assert action(bid, 100_000, 95_000) is None
    assert action(bid, 100_000, 212_306) is None


def test_opening_can_submit_in_two_actions_using_verified_large_button():
    bid = LimitedBid(opening_to_cap=True)
    assert bid.plan(quote=80_000, cap=194_586, can_raise=True, can_raise_large=True) == ('raise', 180_000)
    bid.selected(80_000, 180_000)
    assert bid.plan(quote=80_000, cap=194_586, can_raise=True, can_raise_large=True) is None
    assert bid.plan(quote=180_000, cap=194_586, can_raise=True, can_raise_large=True) == ('submit', 180_000)


def test_large_button_is_not_used_above_cap_or_to_chase():
    bid = LimitedBid(opening_to_cap=True)
    assert bid.plan(quote=80_000, cap=179_999, can_raise=True, can_raise_large=True) == ('raise', 100_000)
    bid = LimitedBid(opening_to_cap=True)
    assert bid.plan(quote=80_000, cap=420_000, can_raise=True, can_raise_large=True) == ('raise', 180_000)
    bid.selected(80_000, 180_000)
    assert bid.plan(quote=180_000, cap=420_000, can_raise=False) == ('submit', 180_000)
    bid.submitted(180_000)
    bid.rejected()
    assert bid.plan(quote=180_000, cap=420_000, can_raise=True, can_raise_large=True) == ('raise', 200_000)


def test_opening_large_step_never_retries_or_submits_after_wrong_price():
    bid = LimitedBid(opening_to_cap=True)
    assert bid.plan(quote=80_000, cap=210_000, can_raise=False, can_raise_large=True) == ('raise', 180_000)
    bid.selected(80_000, 180_000)
    assert bid.plan(quote=80_000, cap=210_000, can_raise=True, can_raise_large=True) is None
    assert bid.plan(quote=200_000, cap=210_000, can_raise=True, can_raise_large=True) is None
    assert bid.plan(quote=180_000, cap=210_000, can_raise=True, can_raise_large=True) is None


def test_opening_large_step_still_respects_lowered_cap():
    bid = LimitedBid(opening_to_cap=True)
    assert bid.plan(quote=80_000, cap=210_000, can_raise=True, can_raise_large=True) == ('raise', 180_000)
    bid.selected(80_000, 180_000)
    assert bid.plan(quote=180_000, cap=179_999, can_raise=True, can_raise_large=True) is None
    assert bid.plan(quote=180_000, cap=210_000, can_raise=True, can_raise_large=True) is None


def test_large_step_is_ignored_without_opening_to_cap():
    bid = LimitedBid()
    assert bid.plan(quote=80_000, cap=210_000, can_raise=True, can_raise_large=True) == ('raise', 100_000)


def pending_large_opening():
    bid = LimitedBid(opening_to_cap=True)
    assert bid.plan(quote=80_000, cap=287_425, can_raise=True, can_raise_large=True) == ('raise', 180_000)
    bid.selected(80_000, 180_000)
    return bid


def test_opening_recheck_can_submit_one_stable_step_after_real_transition():
    bid = pending_large_opening()
    assert bid.can_recheck_opening(196_253, 200_000, cap=287_425)
    assert bid.recover_opening(196_253, 200_000, verified=200_000, cap=287_425) == ('submit', 200_000)
    assert not bid.can_recheck_opening(196_253, 200_000, cap=287_425)


def test_opening_recheck_requires_between_tiers_motion_and_exactly_one_step():
    bid = pending_large_opening()
    assert not bid.can_recheck_opening(180_000, 200_000, cap=287_425)
    assert not bid.can_recheck_opening(200_000, 200_000, cap=287_425)
    assert not bid.can_recheck_opening(196_253, 220_000, cap=287_425)
    assert not bid.can_recheck_opening(None, 200_000, cap=287_425)
    assert not bid.can_recheck_opening(196_253, 200_000, cap=199_999)


def test_failed_opening_recheck_stops_without_repeating_or_lifting_cap():
    for verified, cap in ((None, 287_425), (220_000, 287_425), (200_000, 199_999)):
        bid = pending_large_opening()
        assert bid.recover_opening(196_253, 200_000, verified=verified, cap=cap) is None
        assert bid.stopped
        assert action(bid, 180_000, 350_000) is None


def test_recheck_not_available_on_small_step_or_followup():
    bid = LimitedBid(opening_to_cap=True)
    assert action(bid, 80_000, 287_425) == ('raise', 100_000)
    bid.selected(80_000, 100_000)
    assert not bid.can_recheck_opening(112_000, 120_000, cap=287_425)
    bid = pending_large_opening()
    bid.submitted(180_000)
    bid.rejected()
    bid.selected(180_000, 200_000)
    assert not bid.can_recheck_opening(213_000, 220_000, cap=287_425)
