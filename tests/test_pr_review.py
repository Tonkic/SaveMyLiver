"""Offline tests for TonKic PR review secret-allowlist and per-PR round-cap gates."""

from __future__ import annotations

import importlib.util
import json
from pathlib import Path

import pytest

_SPEC = importlib.util.spec_from_file_location(
    "tonkic_pr_review",
    Path(__file__).resolve().parents[1] / "tools" / "tonkic_pr_review.py",
)
assert _SPEC and _SPEC.loader
pr_review = importlib.util.module_from_spec(_SPEC)
_SPEC.loader.exec_module(pr_review)


def _bot_comment(body: str) -> dict[str, object]:
    return {"user": {"login": "github-actions[bot]", "type": "Bot"}, "body": body}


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


def test_count_prior_auto_reviews_ignores_spoofed_and_cap_comments() -> None:
    pages = [
        [
            _bot_comment(f"{pr_review.AUTO_REVIEW_HEADER}\n- **结论**：需修改"),
            {"user": {"login": "random-user", "type": "User"}, "body": f"{pr_review.AUTO_REVIEW_HEADER}\nspoofed"},
            {"user": {"login": "random-user", "type": "User"}, "body": f"{pr_review.CAP_MARKER}\nspoofed cap"},
            {"user": {"login": "github-actions", "type": "User"}, "body": f"{pr_review.AUTO_REVIEW_HEADER}\nspoofed"},
        ],
        [
            _bot_comment(f"{pr_review.AUTO_REVIEW_HEADER}\n- **结论**：需修改"),
            _bot_comment("unrelated bot comment"),
        ],
    ]
    count, cap_posted = pr_review.count_prior_auto_reviews(pages)
    assert count == 2
    assert cap_posted is False

    pages.append([_bot_comment(f"{pr_review.CAP_MARKER}\n{pr_review.AUTO_REVIEW_HEADER}\n- **结论**：已达上限")])
    count2, cap_posted2 = pr_review.count_prior_auto_reviews(pages)
    assert count2 == 2
    assert cap_posted2 is True


def test_review_cap_rejects_and_closes_non_allowlisted_pr() -> None:
    assert (
        pr_review.evaluate_review_cap(
            prior_reviews=4,
            max_reviews=5,
            author="contributor",
            same_repo=True,
            allowlist_raw="Tonkic",
        )
        is None
    )

    decision = pr_review.evaluate_review_cap(
        prior_reviews=5,
        max_reviews=5,
        author="contributor",
        same_repo=True,
        allowlist_raw="Tonkic",
    )
    assert decision is not None
    assert decision["verdict"] == "cap_rejected"
    assert decision["close_pr"] is True
    assert decision["allow_auto_merge"] is False
    assert decision["post_comment"] is True
    assert pr_review.CAP_MARKER in decision["comment"]

    # Re-opening an already rejected PR still closes it without spamming duplicate cap notices.
    reopened = pr_review.evaluate_review_cap(
        prior_reviews=5,
        max_reviews=5,
        author="contributor",
        same_repo=True,
        allowlist_raw="Tonkic",
        cap_already_posted=True,
    )
    assert reopened is not None
    assert reopened["close_pr"] is True
    assert reopened["post_comment"] is False


def test_review_cap_also_closes_external_fork_matching_allowlist_name() -> None:
    decision = pr_review.evaluate_review_cap(
        prior_reviews=5,
        max_reviews=5,
        author="Tonkic",
        same_repo=False,
        allowlist_raw="Tonkic",
    )
    assert decision is not None
    assert decision["verdict"] == "cap_rejected"
    assert decision["close_pr"] is True


def test_review_cap_keeps_allowlisted_maintainer_open_and_avoids_comment_spam() -> None:
    first = pr_review.evaluate_review_cap(
        prior_reviews=5,
        max_reviews=5,
        author="Tonkic",
        same_repo=True,
        allowlist_raw="tonkic",
        cap_already_posted=False,
    )
    assert first is not None
    assert first["verdict"] == "cap_manual"
    assert first["close_pr"] is False
    assert first["allow_auto_merge"] is False
    assert first["post_comment"] is True

    second = pr_review.evaluate_review_cap(
        prior_reviews=5,
        max_reviews=5,
        author="Tonkic",
        same_repo=True,
        allowlist_raw="tonkic",
        cap_already_posted=True,
    )
    assert second is not None
    assert second["close_pr"] is False
    assert second["post_comment"] is False


def test_main_skips_api_call_when_cap_reached(monkeypatch: pytest.MonkeyPatch, tmp_path: Path) -> None:
    comments = [_bot_comment(f"{pr_review.AUTO_REVIEW_HEADER}\nround {i}") for i in range(5)]
    comments_file = tmp_path / "comments.json"
    comment_out = tmp_path / "comment.md"
    gh_output = tmp_path / "gh_output.txt"
    comments_file.write_text(json.dumps([comments]), encoding="utf-8")

    def fail_if_called(**kwargs: object) -> dict[str, object]:
        raise AssertionError("TonKic API must not be called once review cap is reached")

    monkeypatch.setattr(pr_review, "call_tonkic_review", fail_if_called)
    monkeypatch.delenv("TONKIC_API_KEY", raising=False)
    monkeypatch.setenv("PR_COMMENTS_FILE", str(comments_file))
    monkeypatch.setenv("PR_COMMENT_FILE", str(comment_out))
    monkeypatch.setenv("GITHUB_OUTPUT", str(gh_output))
    monkeypatch.setenv("PR_MAX_REVIEWS", "5")
    monkeypatch.setenv("PR_AUTHOR", "outsider")
    monkeypatch.setenv("PR_SAME_REPO", "true")
    monkeypatch.setenv("AUTO_MERGE_ALLOWLIST", "Tonkic")

    assert pr_review.main() == 0
    assert comment_out.is_file()
    outputs = dict(line.split("=", 1) for line in gh_output.read_text(encoding="utf-8").splitlines() if "=" in line)
    assert outputs["verdict"] == "cap_rejected"
    assert outputs["close_pr"] == "true"
    assert outputs["allow_auto_merge"] == "false"
    assert outputs["post_comment"] == "true"


def test_parse_max_reviews_validation() -> None:
    assert pr_review.parse_max_reviews(None) == 5
    assert pr_review.parse_max_reviews("  ") == 5
    assert pr_review.parse_max_reviews("3") == 3
    with pytest.raises(ValueError, match=">= 1"):
        pr_review.parse_max_reviews("0")
    with pytest.raises(ValueError, match="positive integer"):
        pr_review.parse_max_reviews("abc")
