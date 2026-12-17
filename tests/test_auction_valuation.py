from pathlib import Path
from runpy import run_path

VALUATION = run_path(str(Path(__file__).parents[1] / "event_packs/zzz/auction-tycoon/skills/valuation.py"))
compare = VALUATION["compare_layouts"]
stable = VALUATION["stable_layout"]
GOOD = "RYBB###B" + "#" * 8 + "." * 104
OTHER = "RY......" + "#" * 12 + "." * 100
CLUE = "RYBG###B" + "?" * 112


def sample(match, cells=GOOD, value=300_000, scope="formal-public"):
    return {"match": match, "cells": cells, "value": value, "scope": scope}


def test_stable_layout_accepts_only_agreed_occupancy():
    assert stable(GOOD, "RBBB###B" + GOOD[8:]) == "R#BB###B" + GOOD[8:]
    assert stable(GOOD, OTHER) is None
    assert stable("." * 120, "." * 120) is None


def test_one_color_conflict_does_not_discard_the_closest_layout():
    out = compare(CLUE, [sample("m1"), sample("m2", OTHER)])
    assert out["best"] == {"cost": 1, "empty": 0, "color": 1, "values": [300_000]}
    assert out["shadow_estimate"] is None


def test_shadow_requires_distinct_formal_matches_and_tight_values():
    rows = [sample("m1"), sample("m2", OTHER), sample("m1"), sample("tutorial", scope="tutorial")]
    assert compare(CLUE, rows)["shadow_estimate"] is None
    assert compare(CLUE, [*rows, sample("m3", value=306_000)])["shadow_estimate"] == 303_000
    assert compare(CLUE, [*rows, sample("m3", value=450_000)])["shadow_estimate"] is None


def test_ambiguous_or_insufficient_clues_do_not_produce_shadow_estimates():
    same_visible = "RYBB###BR" + GOOD[9:]
    rows = [sample("m1"), sample("m2"), sample("m3", same_visible)]
    assert compare(CLUE, rows)["shadow_estimate"] is None
    assert compare("R?" * 2 + "?" * 116, rows)["shadow_estimate"] is None
