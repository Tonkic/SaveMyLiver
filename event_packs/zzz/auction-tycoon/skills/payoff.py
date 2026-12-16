"""Coin settlement and supervised public-room bid caps; no game input."""


def settlement_net(*, won: bool, value: int, winning_bid: int, own_fees: int) -> int:
    """Project the coin equivalent before optionally keeping items.

    Use the actual clearing price, not the winner's total expenses. Own fees
    include any entry, clues and early auction already paid by this player.
    """
    if min(value, winning_bid, own_fees) < 0:
        raise ValueError("auction amounts must be nonnegative")
    gap = value - winning_bid
    return (gap if won else max(0, -gap) // 4) - own_fees


def public_bid_cap(*, baseline: int, bounded_estimate: int, clue_cost: int, wallet: int,
                   bid_to_estimate: bool = False) -> int:
    """Default to the existing discount; opt in to estimated win break-even.

    The wallet is read after fees. Clue cost is deducted from the value budget,
    not a second time from the wallet. A cap below one legal step means no bid.
    """
    if min(baseline, bounded_estimate, clue_cost, wallet) < 0:
        raise ValueError("auction amounts must be nonnegative")
    estimate = min(baseline, bounded_estimate)
    value_budget = estimate if bid_to_estimate else estimate * 72 // 100
    return min(420_000, value_budget - clue_cost, wallet * 30 // 100, wallet - 160_000)
