"""Offline tests for TonKic PR review secret-allowlist gate."""

from __future__ import annotations

import importlib.util
from pathlib import Path

_SPEC = importlib.util.spec_from_file_location(
    "tonkic_pr_review",
    Path(__file__).resolve().parents[1] / "tools" / "tonkic_pr_review.py",
)
assert _SPEC and _SPEC.loader
pr_review = importlib.util.module_from_spec(_SPEC)
_SPEC.loader.exec_module(pr_review)


def test_allowlist_auto_merge_for_same_repo_maintainer() -> None:
    assert pr_review.should_auto_merge(
        author="Tonkic",
        same_repo=True,
        allowlist_raw="tonkic, trusted-dev",
        verdict="approve",
        blocking_issues=[],
    )


def test_external_fork_never_auto_merges_even_if_allowlisted() -> None:
    assert not pr_review.should_auto_merge(
        author="Tonkic",
        same_repo=False,
        allowlist_raw="Tonkic",
        verdict="approve",
        blocking_issues=[],
    )


def test_non_allowlisted_author_requires_manual_confirmation() -> None:
    assert not pr_review.should_auto_merge(
        author="external-contributor",
        same_repo=True,
        allowlist_raw="Tonkic",
        verdict="approve",
        blocking_issues=[],
    )


def test_blocking_issues_prevent_auto_merge() -> None:
    assert not pr_review.should_auto_merge(
        author="Tonkic",
        same_repo=True,
        allowlist_raw="Tonkic",
        verdict="approve",
        blocking_issues=["Unmasked UID in fixture"],
    )
