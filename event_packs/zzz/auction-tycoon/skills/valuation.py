"""Rank public warehouse clues without sending inputs or setting bid ceilings."""

from statistics import median

COLORS = frozenset("RYGBP")
SIZE = 120


def stable_layout(first: str, second: str) -> str | None:
    """Reject unstable occupancy; retain only color agreed by both frames."""
    if not all(len(x) == SIZE and set(x) <= COLORS | {"#", "."} for x in (first, second)):
        return None
    if first.count(".") not in range(1, 109):
        return None
    if any((a == ".") != (b == ".") for a, b in zip(first, second, strict=True)):
        return None
    return "".join(a if a == b else "#" for a, b in zip(first, second, strict=True))


def compare_layouts(partial: str, catalog: list[dict]) -> dict:
    """Suggest a shadow valuation only for independently repeated exact layouts."""
    if len(partial) != SIZE or not set(partial) <= COLORS | {"#", "?"}:
        raise ValueError("partial layout must contain 120 known/unknown cells")
    visible = [(i, symbol) for i, symbol in enumerate(partial) if symbol != "?"]
    groups: dict[str, list[dict]] = {}
    seen_matches = set()
    for row in catalog:
        match = row.get("match")
        if row.get("scope") != "formal-public" or not match or match in seen_matches:
            continue
        if stable_layout(row["cells"], row["cells"]) is None or not 0 < row["value"] <= 10_000_000:
            continue
        seen_matches.add(match)
        groups.setdefault(row["cells"], []).append(row)

    ranked = []
    for cells, rows in groups.items():
        empty = sum(cells[i] == "." for i, _ in visible)
        color = sum(c in COLORS and cells[i] in COLORS and c != cells[i] for i, c in visible)
        ranked.append({"cost": 4 * empty + color, "empty": empty, "color": color,
                       "values": [row["value"] for row in rows]})
    ranked.sort(key=lambda row: row["cost"])
    best = ranked[0] if ranked else None
    estimate = None
    if (best and len(ranked) > 1 and len(visible) >= 8 and sum(c in COLORS for _, c in visible) >= 2
            and best["empty"] == 0 and best["color"] <= 1 and ranked[1]["cost"] - best["cost"] >= 3):
        values = best["values"]
        if len(values) >= 2 and max(values) - min(values) <= .10 * median(values):
            estimate = int(median(values))
    return {"visible": len(visible), "layouts": len(ranked), "best": best, "shadow_estimate": estimate}
