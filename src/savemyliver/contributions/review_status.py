"""Public contribution review status. No private record fields cross this boundary."""

# Public replies are selected, not typed: there is no channel for private reviewer notes.
REASONS = {
    "approved": {
        "reviewed": "Reviewed and approved for a maintainer draft pull request.",
    },
    "needs_changes": {
        "compatibility": "Please show which game version and window settings were verified.",
        "evidence": "Please provide the requested redacted evidence for verification.",
        "privacy": "Please remove personal information before submitting a new copy.",
        "structure": "Please fix the package structure and submit a new copy.",
    },
    "rejected": {
        "duplicate": "This contribution duplicates an existing submission.",
        "out_of_scope": "This contribution is outside the supported submission scope.",
        "safety": "This contribution did not pass the review checks.",
    },
}


STATUSES = frozenset({"pending", "published", *REASONS})


def review_details(row: dict, status: str) -> dict:
    if status == "pending":
        return {}
    result = {}
    reviewed_at = row.get("reviewed_at_ms")
    if type(reviewed_at) is int and 0 <= reviewed_at <= 2**53 - 1:
        result["reviewed_at_ms"] = reviewed_at
    code = row.get("review_reason_code")
    reason = REASONS.get(status, {}).get(code) if isinstance(code, str) else None
    if reason is not None:
        result.update(review_reason_code=code, review_reason=reason)
    return result
