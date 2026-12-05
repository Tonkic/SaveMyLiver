"""Replay eligibility rules; evaluating a manifest does not authorize input."""


def rejection_reasons(manifest, *, status, backend, game_version, resolution):
    """Return compatibility failures in the public search result's original order."""
    reasons = []
    if status != "verified":
        reasons.append("not_verified")
    if backend is None:
        reasons.append("backend_unspecified")
    elif backend not in manifest["execution"]["supported_backends"]:
        reasons.append("backend_unsupported")
    expected = manifest["compatibility"]
    if not game_version or game_version == "unknown" or expected["game_version"] == "unknown":
        reasons.append("game_version_unknown")
    elif game_version != expected["game_version"]:
        reasons.append("game_version_mismatch")
    if resolution is None:
        reasons.append("resolution_unspecified")
    elif list(resolution) != expected["resolution"]:
        reasons.append("resolution_mismatch")
    return reasons
