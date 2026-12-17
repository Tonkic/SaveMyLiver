"""Decision state for supervised bidding; this module does not send inputs."""

STEP = 20_000
OPENING_STEP = 100_000
MAX_QUOTE = 1_000_000
MAX_FOLLOWS = 2


class LimitedBid:
    """Allow one opening bid and up to two evidence-backed, one-step follow bids."""

    def __init__(self, *, opening_to_cap=False):
        self.opening_to_cap = opening_to_cap
        self.ceiling = None
        self.last = None
        self.follows = 0
        self.pending = None
        self.trigger = None
        self.leading = False
        self.lead_frames = self.open_frames = 0
        self.stopped = False
        self.opening_rechecked = False

    def observe(self, *, leading, open_for_bid):
        """Consume one distinct, verified bidding-phase frame."""
        if self.last is None:
            return
        self.lead_frames = self.lead_frames + 1 if leading else 0
        self.open_frames = self.open_frames + 1 if open_for_bid and not leading else 0
        if leading:
            self.trigger = None
            if self.pending is not None:
                self.stopped = True
        if self.lead_frames >= 2:
            self.leading = True
        if self.leading and self.open_frames >= 2:
            self.leading = False
            self.trigger = 'lead-lost'

    def rejected(self):
        """A separately verified low-price rejection is evidence to reconsider once."""
        if self.last is not None:
            self.trigger = 'low-price'
            self.leading = False
            self.lead_frames = self.open_frames = 0

    def plan(self, *, quote, cap, can_raise, can_raise_large=False):
        """Return a single next action for a twice-read, non-leading bid panel."""
        self.ceiling = cap if self.ceiling is None else min(self.ceiling, cap)
        if self.stopped:
            return None
        if self.pending is not None and quote not in self.pending:
            self.stopped = True
            return None
        limit = min(self.ceiling, MAX_QUOTE)
        if not (STEP <= quote <= limit) or quote % STEP:
            return None
        if self.last is not None and (
            self.trigger is None or self.follows >= MAX_FOLLOWS or not self.last <= quote <= self.last + STEP
        ):
            return None
        if self.pending is not None:
            _, expected = self.pending
            if quote != expected:
                return None
            if self.last is not None or not self.opening_to_cap:
                return 'submit', quote
            self.pending = None
        if self.last is not None and quote == self.last + STEP:
            return 'submit', quote
        if self.last is None and self.opening_to_cap and can_raise_large and quote + OPENING_STEP <= limit:
            return 'raise', quote + OPENING_STEP
        if can_raise and quote + STEP <= limit:
            return 'raise', quote + STEP
        if self.last is None:
            return 'submit', quote
        return None

    def can_recheck_opening(self, transitional, candidate, *, cap):
        """Allow one extra observation for an exact one-step opening transition."""
        if (self.stopped or self.opening_rechecked or not self.opening_to_cap
                or self.last is not None or self.pending is None or self.ceiling is None
                or transitional is None or candidate is None):
            return False
        origin, target = self.pending
        return (target - origin == OPENING_STEP and target % STEP == 0
                and target < transitional < candidate == target + STEP <= min(cap, self.ceiling, MAX_QUOTE))

    def recover_opening(self, transitional, candidate, *, verified, cap):
        """Submit already selected price only after the extra frame agrees."""
        eligible = self.can_recheck_opening(transitional, candidate, cap=cap)
        self.ceiling = cap if self.ceiling is None else min(self.ceiling, cap)
        self.opening_rechecked = True
        if not eligible or verified != candidate:
            self.stopped = True
            return None
        return 'submit', candidate


    def selected(self, origin, target):
        self.pending = (origin, target)

    def submitted(self, price):
        self.follows += int(self.last is not None)
        self.last = price
        self.pending = self.trigger = None
        self.leading = False
        self.lead_frames = self.open_frames = 0
