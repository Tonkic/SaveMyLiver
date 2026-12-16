from pathlib import Path
from runpy import run_path

import pytest

PAYOFF = run_path(str(Path(__file__).parents[1] / 'event_packs/zzz/auction-tycoon/skills/payoff.py'))
settlement_net = PAYOFF['settlement_net']
public_bid_cap = PAYOFF['public_bid_cap']


@pytest.mark.parametrize(('bid', 'winner_net', 'other_net'), [
    (280_000, 16_000, -4_000),
    (300_000, -4_000, -4_000),
    (340_000, -44_000, 6_000),
    (300_007, -4_007, -3_999),
])
def test_settlement_pays_a_quarter_of_overbid_only(bid, winner_net, other_net):
    assert settlement_net(won=True, value=300_000, winning_bid=bid, own_fees=4_000) == winner_net
    assert settlement_net(won=False, value=300_000, winning_bid=bid, own_fees=4_000) == other_net


def test_settlement_does_not_refund_winner_or_apply_their_fees_to_losers():
    assert settlement_net(won=True, value=300_000, winning_bid=298_000, own_fees=8_000) == -6_000
    assert settlement_net(won=False, value=300_000, winning_bid=298_000, own_fees=3_000) == -3_000


def test_quote_can_reach_estimated_break_even_with_opt_in_only():
    args = {'baseline': 311_000, 'bounded_estimate': 350_000, 'clue_cost': 4_000, 'wallet': 7_350_000}
    assert public_bid_cap(**args) == 219_920
    assert public_bid_cap(**args, bid_to_estimate=True) == 307_000
    assert settlement_net(won=True, value=311_000, winning_bid=307_000, own_fees=4_000) == 0


def test_estimate_is_bounded_and_existing_wallet_protection_stays_in_force():
    args = {'baseline': 700_000, 'bounded_estimate': 320_000, 'clue_cost': 4_000, 'bid_to_estimate': True}
    assert public_bid_cap(**args, wallet=2_000_000) == 316_000
    assert public_bid_cap(**args, wallet=500_000) == 150_000
    assert public_bid_cap(**args, wallet=170_000) == 10_000
    assert public_bid_cap(**{**args, 'bounded_estimate': 700_000}, wallet=2_000_000) == 420_000


def test_negative_cost_is_not_a_credit_to_the_bid_budget():
    with pytest.raises(ValueError):
        public_bid_cap(baseline=300_000, bounded_estimate=300_000, clue_cost=-4_000, wallet=500_000)
    with pytest.raises(ValueError):
        settlement_net(won=False, value=300_000, winning_bid=340_000, own_fees=-4_000)
