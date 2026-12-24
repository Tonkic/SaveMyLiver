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


def test_count_prior_auto_reviews_ignores_spoofed_and_body_quoted_markers() -> None:
    pages = [
        [
            _bot_comment(f"{pr_review.AUTO_REVIEW_HEADER}\n- **结论**：需修改"),
            # Normal review whose LLM body mentions CAP_MARKER must still count as a review round, NOT a cap notice.
            _bot_comment(f"{pr_review.AUTO_REVIEW_HEADER}\n- **建议**：不要在正文误用 {pr_review.CAP_MARKER}"),
            {"user": {"login": "random-user", "type": "User"}, "body": f"{pr_review.AUTO_REVIEW_HEADER}\nspoofed"},
            {"user": {"login": "random-user", "type": "User"}, "body": f"{pr_review.CAP_MARKER}\nspoofed cap"},
            {"user": {"login": "github-actions", "type": "User"}, "body": f"{pr_review.AUTO_REVIEW_HEADER}\nspoofed"},
        ],
        [
            _bot_comment("unrelated bot comment"),
        ],
    ]
    count, cap_posted, last_sha = pr_review.count_prior_auto_reviews(pages)
    assert count == 2
    assert cap_posted is False
    assert last_sha is None

    # Pure cap notice (line 1 == CAP_MARKER) does not increment review_count.
    pages.append([_bot_comment(f"{pr_review.CAP_MARKER}\n{pr_review.AUTO_REVIEW_HEADER}\n- **结论**：已达上限")])
    count2, cap_posted2, _ = pr_review.count_prior_auto_reviews(pages)
    assert count2 == 2
    assert cap_posted2 is True

    # Final-round marker (line 1 == CAP_FINAL_ROUND_MARKER) counts as both a round and a posted cap notice.
    count3, cap_posted3, sha3 = pr_review.count_prior_auto_reviews(
        [_bot_comment(f"{pr_review.CAP_FINAL_ROUND_MARKER}\n{pr_review.AUTO_REVIEW_HEADER}\n- **轮次**：5/5")]
    )
    assert count3 == 1
    assert cap_posted3 is True
    assert sha3 is None

    # Approved marker records the approved head SHA and clears if a newer unapproved review follows.
    approved_line = f"{pr_review.APPROVED_MARKER_PREFIX}deadbeef1234{pr_review.APPROVED_MARKER_SUFFIX}"
    count4, cap4, sha4 = pr_review.count_prior_auto_reviews(
        [_bot_comment(f"{approved_line}\n{pr_review.AUTO_REVIEW_HEADER}\n- **结论**：通过")]
    )
    assert count4 == 1 and cap4 is False and sha4 == "deadbeef1234"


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


def test_fifth_round_unapproved_triggers_immediate_close_or_manual_handoff(
    monkeypatch: pytest.MonkeyPatch, tmp_path: Path
) -> None:
    four_rounds = [_bot_comment(f"{pr_review.AUTO_REVIEW_HEADER}\nround {i}") for i in range(4)]
    comments_file = tmp_path / "comments.json"
    diff_file = tmp_path / "pr.diff"
    comments_file.write_text(json.dumps([four_rounds]), encoding="utf-8")
    diff_file.write_text("diff --git a/a.py b/a.py\n", encoding="utf-8")

    def fake_review(**kwargs: object) -> dict[str, object]:
        return {
            "verdict": "request_changes",
            "summary": "still has blocker",
            "blocking_issues": ["broken contract"],
            "suggestions": [],
        }

    monkeypatch.setattr(pr_review, "call_tonkic_review", fake_review)
    monkeypatch.setenv("TONKIC_API_KEY", "test-key")
    monkeypatch.setenv("PR_COMMENTS_FILE", str(comments_file))
    monkeypatch.setenv("PR_DIFF_FILE", str(diff_file))
    monkeypatch.setenv("PR_MAX_REVIEWS", "5")
    monkeypatch.setenv("PR_SAME_REPO", "true")
    monkeypatch.setenv("AUTO_MERGE_ALLOWLIST", "Tonkic")

    # Non-allowlisted PR failing its 5th review is rejected and closed in the same run.
    comment_non = tmp_path / "comment_non.md"
    out_non = tmp_path / "out_non.txt"
    monkeypatch.setenv("PR_AUTHOR", "outsider")
    monkeypatch.setenv("PR_COMMENT_FILE", str(comment_non))
    monkeypatch.setenv("GITHUB_OUTPUT", str(out_non))
    assert pr_review.main() == 0
    non_outputs = dict(line.split("=", 1) for line in out_non.read_text(encoding="utf-8").splitlines() if "=" in line)
    assert non_outputs["verdict"] == "cap_rejected"
    assert non_outputs["close_pr"] == "true"
    assert non_outputs["review_round"] == "5"
    assert comment_non.read_text(encoding="utf-8").startswith(pr_review.CAP_FINAL_ROUND_MARKER)

    # Allowlisted maintainer failing 5th review hands off to manual merge without closing.
    comment_maint = tmp_path / "comment_maint.md"
    out_maint = tmp_path / "out_maint.txt"
    monkeypatch.setenv("PR_AUTHOR", "Tonkic")
    monkeypatch.setenv("PR_COMMENT_FILE", str(comment_maint))
    monkeypatch.setenv("GITHUB_OUTPUT", str(out_maint))
    assert pr_review.main() == 0
    maint_outputs = dict(
        line.split("=", 1) for line in out_maint.read_text(encoding="utf-8").splitlines() if "=" in line
    )
    assert maint_outputs["verdict"] == "cap_manual"
    assert maint_outputs["close_pr"] == "false"
    assert maint_outputs["review_round"] == "5"
    assert comment_maint.read_text(encoding="utf-8").startswith(pr_review.CAP_FINAL_ROUND_MARKER)

    # Non-allowlisted PR that PASSES on its 5th review stays open for maintainer confirmation,
    # and re-running the workflow on the same approved SHA keeps it open without calling API.
    monkeypatch.setattr(
        pr_review,
        "call_tonkic_review",
        lambda **kw: {"verdict": "approve", "summary": "looks good", "blocking_issues": [], "suggestions": []},
    )
    comment_pass = tmp_path / "comment_pass.md"
    out_pass = tmp_path / "out_pass.txt"
    monkeypatch.setenv("PR_AUTHOR", "outsider")
    monkeypatch.setenv("PR_HEAD_SHA", "abcdef123456")
    monkeypatch.setenv("PR_COMMENT_FILE", str(comment_pass))
    monkeypatch.setenv("GITHUB_OUTPUT", str(out_pass))
    assert pr_review.main() == 0
    pass_outputs = dict(line.split("=", 1) for line in out_pass.read_text(encoding="utf-8").splitlines() if "=" in line)
    assert pass_outputs["verdict"] == "approve"
    assert pass_outputs["close_pr"] == "false"
    assert pass_outputs["allow_auto_merge"] == "false"
    pass_text = comment_pass.read_text(encoding="utf-8")
    assert pass_text.startswith(f"{pr_review.APPROVED_MARKER_PREFIX}abcdef123456{pr_review.APPROVED_MARKER_SUFFIX}")

    # Rerun on the SAME approved commit: skips API AND keeps PR open (no false rejection).
    five_rounds = [*four_rounds, _bot_comment(pass_text)]
    comments_file.write_text(json.dumps([five_rounds]), encoding="utf-8")
    monkeypatch.setattr(
        pr_review,
        "call_tonkic_review",
        lambda **kw: (_ for _ in ()).throw(AssertionError("API must not be called")),
    )
    out_rerun = tmp_path / "out_rerun.txt"
    monkeypatch.setenv("GITHUB_OUTPUT", str(out_rerun))
    assert pr_review.main() == 0
    rerun_outputs = dict(
        line.split("=", 1) for line in out_rerun.read_text(encoding="utf-8").splitlines() if "=" in line
    )
    assert rerun_outputs["verdict"] == "cap_approved_manual"
    assert rerun_outputs["close_pr"] == "false"
    assert rerun_outputs["post_comment"] == "false"

    # Pushing a brand-new commit AFTER the 5th round still triggers rejection & close.
    out_new_sha = tmp_path / "out_new_sha.txt"
    monkeypatch.setenv("PR_HEAD_SHA", "999999999999")
    monkeypatch.setenv("GITHUB_OUTPUT", str(out_new_sha))
    assert pr_review.main() == 0
    new_sha_outputs = dict(
        line.split("=", 1) for line in out_new_sha.read_text(encoding="utf-8").splitlines() if "=" in line
    )
    assert new_sha_outputs["verdict"] == "cap_rejected"
    assert new_sha_outputs["close_pr"] == "true"


def test_parse_max_reviews_validation() -> None:
    assert pr_review.parse_max_reviews(None) == 5
    assert pr_review.parse_max_reviews("  ") == 5
    assert pr_review.parse_max_reviews("3") == 3
    with pytest.raises(ValueError, match=">= 1"):
        pr_review.parse_max_reviews("0")
    with pytest.raises(ValueError, match="positive integer"):
        pr_review.parse_max_reviews("abc")


def test_count_diff_changed_lines_and_dynamic_review_cap() -> None:
    diff = "\n".join(
        [
            "diff --git a/src/a.py b/src/a.py",
            "index 111..222 100644",
            "--- a/src/a.py",
            "+++ b/src/a.py",
            "@@ -1,3 +1,5 @@",
            " context line",
            "-old_line = 1",
            "+new_line = 2",
            "+   ",
            "+---",
            "\\ No newline at end of file",
        ]
    )
    # Counts old_line, new_line, and +--- inside hunk; ignores headers, context, blank line, and backslash marker
    assert pr_review.count_diff_changed_lines(diff) == 3

    # Allowlisted same-repo maintainer scales dynamically by changed lines: <=200 -> 5, 201..600 -> 7, >600 -> 10
    assert pr_review.resolve_max_reviews(None, changed_lines=0, allowlisted=True) == 5
    assert pr_review.resolve_max_reviews("auto", changed_lines=200, allowlisted=True) == 5
    assert pr_review.resolve_max_reviews("", changed_lines=201, allowlisted=True) == 7
    assert pr_review.resolve_max_reviews(None, changed_lines=600, allowlisted=True) == 7
    assert pr_review.resolve_max_reviews(None, changed_lines=601, allowlisted=True) == 10
    assert pr_review.resolve_max_reviews(None, changed_lines=5000, allowlisted=True) == 10

    # Non-allowlisted / external fork PRs ALWAYS stay at base limit (5) regardless of diff size
    assert pr_review.resolve_max_reviews(None, changed_lines=1500, allowlisted=False) == 5
    assert pr_review.resolve_max_reviews("auto", changed_lines=900, allowlisted=False) == 5

    # Explicit positive integer PR_MAX_REVIEWS overrides dynamic scaling
    assert pr_review.resolve_max_reviews("8", changed_lines=10, allowlisted=True) == 8
    assert pr_review.resolve_max_reviews("3", changed_lines=1500, allowlisted=True) == 3
    with pytest.raises(ValueError, match=">= 1"):
        pr_review.resolve_max_reviews("0", changed_lines=1000, allowlisted=True)


def test_main_allows_round_six_for_large_allowlisted_pr_and_blocks_external_pr(
    monkeypatch: pytest.MonkeyPatch,
    tmp_path: Path,
) -> None:
    five_rounds = [
        _bot_comment(f"{pr_review.AUTO_REVIEW_HEADER}\n- **结论**：需修改\n- **轮次**：第 {i}/5 次自动审阅")
        for i in range(1, 5)
    ] + [
        _bot_comment(f"{pr_review.CAP_FINAL_ROUND_MARKER}\n{pr_review.AUTO_REVIEW_HEADER}\n- **轮次**：第 5/5 次自动审阅")
    ]
    comments_file = tmp_path / "comments.json"
    comments_file.write_text(json.dumps([five_rounds]), encoding="utf-8")

    # Large diff with 700 non-blank added lines -> dynamic cap 10 for allowlisted maintainer, still 5 for outsider
    large_diff_lines = ["diff --git a/src/big.py b/src/big.py", "--- a/src/big.py", "+++ b/src/big.py", "@@ -0,0 +1,700 @@"]
    large_diff_lines.extend(f"+x_{i} = {i}" for i in range(700))
    diff_file = tmp_path / "large.diff"
    diff_file.write_text("\n".join(large_diff_lines) + "\n", encoding="utf-8")

    monkeypatch.delenv("PR_MAX_REVIEWS", raising=False)
    monkeypatch.setenv("TONKIC_API_KEY", "test-key")
    monkeypatch.setenv("PR_COMMENTS_FILE", str(comments_file))
    monkeypatch.setenv("PR_DIFF_FILE", str(diff_file))
    monkeypatch.setenv("PR_SAME_REPO", "true")
    monkeypatch.setenv("PR_HEAD_SHA", "cafebabe1234")
    monkeypatch.setenv("AUTO_MERGE_ALLOWLIST", "Tonkic")

    # 1) Round 6/10 earns review eligibility, not a merge receipt.
    called = {"n": 0}

    def fake_review(**_kw: object) -> dict[str, object]:
        called["n"] += 1
        return {"verdict": "approve", "summary": "all blockers fixed", "blocking_issues": [], "suggestions": []}

    monkeypatch.setattr(pr_review, "call_tonkic_review", fake_review)
    comment_maint = tmp_path / "comment_maint.md"
    out_maint = tmp_path / "out_maint.txt"
    monkeypatch.setenv("PR_AUTHOR", "Tonkic")
    monkeypatch.setenv("PR_COMMENT_FILE", str(comment_maint))
    monkeypatch.setenv("GITHUB_OUTPUT", str(out_maint))
    assert pr_review.main() == 0
    assert called["n"] == 1
    maint_outputs = dict(line.split("=", 1) for line in out_maint.read_text(encoding="utf-8").splitlines() if "=" in line)
    assert maint_outputs["verdict"] == "approve"
    assert maint_outputs["allow_auto_merge"] == "true"
    assert maint_outputs["maintainer"] == "true"
    assert "不代表已合并" in comment_maint.read_text(encoding="utf-8")
    assert maint_outputs["review_round"] == "6"
    assert maint_outputs["max_reviews"] == "10"
    assert maint_outputs["changed_lines"] == "700"
    assert "第 6/10 次自动审阅" in comment_maint.read_text(encoding="utf-8")

    # 2) Non-allowlisted contributor with the SAME 700-line diff stays capped at 5 -> skips API and closes PR
    monkeypatch.setattr(
        pr_review,
        "call_tonkic_review",
        lambda **_kw: (_ for _ in ()).throw(AssertionError("API must not be called for capped external PR")),
    )
    comment_ext = tmp_path / "comment_ext.md"
    out_ext = tmp_path / "out_ext.txt"
    monkeypatch.setenv("PR_AUTHOR", "outsider")
    monkeypatch.setenv("PR_COMMENT_FILE", str(comment_ext))
    monkeypatch.setenv("GITHUB_OUTPUT", str(out_ext))
    assert pr_review.main() == 0
    ext_outputs = dict(line.split("=", 1) for line in out_ext.read_text(encoding="utf-8").splitlines() if "=" in line)
    assert ext_outputs["verdict"] == "cap_rejected"
    assert ext_outputs["close_pr"] == "true"
    assert ext_outputs["max_reviews"] == "5"

    # 3) Allowlisted author submitting a 700-line diff from an EXTERNAL FORK (PR_SAME_REPO=false)
    #    MUST also stay capped at 5 and never reach round 6.
    comment_fork = tmp_path / "comment_fork.md"
    out_fork = tmp_path / "out_fork.txt"
    monkeypatch.setenv("PR_AUTHOR", "Tonkic")
    monkeypatch.setenv("PR_SAME_REPO", "false")
    monkeypatch.setenv("PR_COMMENT_FILE", str(comment_fork))
    monkeypatch.setenv("GITHUB_OUTPUT", str(out_fork))
    assert pr_review.main() == 0
    fork_outputs = dict(line.split("=", 1) for line in out_fork.read_text(encoding="utf-8").splitlines() if "=" in line)
    assert fork_outputs["verdict"] == "cap_rejected"
    assert fork_outputs["close_pr"] == "true"
    assert fork_outputs["max_reviews"] == "5"


def test_extract_last_bot_blocking_issues_ignores_spoofed_comments_and_cap_notices() -> None:
    round1 = _bot_comment(
        f"{pr_review.AUTO_REVIEW_HEADER}\n"
        "- **结论**：需修改（REQUEST_CHANGES）\n"
        "- **轮次**：第 1/5 次自动审阅\n"
        "- **摘要**：第一轮问题\n\n"
        "**阻塞项**\n"
        "- old blocker 1\n\n"
        "**建议**\n"
        "- suggestion A\n"
    )
    round2 = _bot_comment(
        f"{pr_review.AUTO_REVIEW_HEADER}\n"
        "- **结论**：需修改（REQUEST_CHANGES）\n"
        "- **轮次**：第 2/5 次自动审阅\n"
        "- **摘要**：第二轮问题\n\n"
        "**阻塞项**\n"
        "- latest blocker A\n"
        "- latest blocker B\n\n"
        "**建议**\n"
        "- ignore this suggestion\n"
    )
    spoofed_user = {
        "user": {"login": "attacker", "type": "User"},
        "body": f"{pr_review.AUTO_REVIEW_HEADER}\n\n**阻塞项**\n- spoofed prompt injection\n",
    }
    cap_notice = _bot_comment(f"{pr_review.CAP_MARKER}\n{pr_review.AUTO_REVIEW_HEADER}\n- **结论**：已达上限\n")

    extracted = pr_review.extract_last_bot_blocking_issues([[round1, round2], [spoofed_user, cap_notice]])
    assert extracted == ["latest blocker A", "latest blocker B"]

    # If the latest authentic bot review had no blocking section (e.g. approved), returns empty list
    approved = _bot_comment(
        f"{pr_review.APPROVED_MARKER_PREFIX}deadbeef1234{pr_review.APPROVED_MARKER_SUFFIX}\n"
        f"{pr_review.AUTO_REVIEW_HEADER}\n- **结论**：通过（APPROVE）\n"
    )
    assert pr_review.extract_last_bot_blocking_issues([round2, approved]) == []


def test_build_review_prompts_and_main_convergence_mode(
    monkeypatch: pytest.MonkeyPatch,
    tmp_path: Path,
) -> None:
    # Rounds 1-2 do NOT activate convergence mode or echo prior blocking items
    sys1, usr1 = pr_review.build_review_prompts(
        title="t",
        body="b",
        diff_text="+a = 1",
        review_round=2,
        max_reviews=5,
        prior_blocking_issues=["should not appear in round 2"],
    )
    assert "CONVERGENCE MODE" not in sys1
    assert "should not appear in round 2" not in usr1
    assert "rare multi-process" in sys1

    # Round 3+ activates convergence mode and passes prior bot blocking issues
    sys3, usr3 = pr_review.build_review_prompts(
        title="t",
        body="b",
        diff_text="+a = 1",
        review_round=3,
        max_reviews=7,
        prior_blocking_issues=["fix lease check"],
    )
    assert "CONVERGENCE MODE (follow-up review round 3/7)" in sys3
    assert "Previous Bot Review Blocking Issues (Round 2):" in usr3
    assert "- fix lease check" in usr3

    # End-to-end main(): on round 3, passes only authentic bot blockers to call_tonkic_review
    two_rounds = [
        _bot_comment(f"{pr_review.AUTO_REVIEW_HEADER}\n\n**阻塞项**\n- round 1 blocker\n"),
        _bot_comment(f"{pr_review.AUTO_REVIEW_HEADER}\n\n**阻塞项**\n- round 2 blocker\n\n**建议**\n- nit\n"),
        {"user": {"login": "outsider", "type": "User"}, "body": f"{pr_review.AUTO_REVIEW_HEADER}\n\n**阻塞项**\n- spoofed\n"},
    ]
    comments_file = tmp_path / "comments.json"
    comments_file.write_text(json.dumps([two_rounds]), encoding="utf-8")
    diff_file = tmp_path / "small.diff"
    diff_file.write_text("diff --git a/a.py b/a.py\n@@ -1 +1 @@\n-x=1\n+x=2\n", encoding="utf-8")
    comment_out = tmp_path / "out.md"
    gh_out = tmp_path / "gh_out.txt"

    seen: dict[str, object] = {}

    def fake_review(**kwargs: object) -> dict[str, object]:
        seen.update(kwargs)
        return {"verdict": "approve", "summary": "converged", "blocking_issues": [], "suggestions": []}

    monkeypatch.setattr(pr_review, "call_tonkic_review", fake_review)
    monkeypatch.delenv("PR_MAX_REVIEWS", raising=False)
    monkeypatch.setenv("TONKIC_API_KEY", "test-key")
    monkeypatch.setenv("PR_COMMENTS_FILE", str(comments_file))
    monkeypatch.setenv("PR_DIFF_FILE", str(diff_file))
    monkeypatch.setenv("PR_COMMENT_FILE", str(comment_out))
    monkeypatch.setenv("GITHUB_OUTPUT", str(gh_out))
    monkeypatch.setenv("PR_AUTHOR", "Tonkic")
    monkeypatch.setenv("PR_SAME_REPO", "true")
    monkeypatch.setenv("AUTO_MERGE_ALLOWLIST", "Tonkic")
    monkeypatch.setenv("PR_BASE_SHA", "a" * 40)
    monkeypatch.setenv("PR_HEAD_SHA", "b" * 40)
    assert pr_review.main() == 0
    assert seen["review_round"] == 3
    assert seen["max_reviews"] == 5
    assert seen["prior_blocking_issues"] == ["round 2 blocker"]
    body = comment_out.read_text(encoding="utf-8")
    assert "**规则基线**：`aaaaaaaaaaaa` · **被审提交**：`bbbbbbbbbbbb`" in body
    assert "**阻塞项数量**：0" in body
    assert pr_review.count_prior_auto_reviews([_bot_comment(body)]) == (1, False, "b" * 40)


def test_truncated_review_is_never_merge_eligible(tmp_path, monkeypatch):
    diff = tmp_path / "large.diff"
    diff.write_text("+" * (pr_review.MAX_DIFF_CHARS + 1), encoding="utf-8")
    out = tmp_path / "outputs"
    for key, value in {
        "PR_DIFF_FILE": diff, "PR_COMMENT_FILE": tmp_path / "comment", "GITHUB_OUTPUT": out,
        "PR_SAME_REPO": "true", "PR_AUTHOR": "trusted", "AUTO_MERGE_ALLOWLIST": "trusted",
        "PR_COMMENTS_FILE": "", "TONKIC_API_KEY": "test-key",
    }.items():
        monkeypatch.setenv(key, str(value))
    monkeypatch.setattr(pr_review, "call_tonkic_review", lambda **kw: {
        "verdict": "approve", "summary": "ok", "blocking_issues": [], "suggestions": [],
    })
    assert pr_review.main() == 0
    assert "allow_auto_merge=false" in out.read_text(encoding="utf-8").splitlines()


def test_public_contact_is_a_narrow_review_exception():
    for number in (1, 3):
        policy, request = pr_review.build_review_prompts(
            title="docs", body="", diff_text="+投稿邮箱：savemyliver@163.com", review_round=number,
            prior_blocking_issues=["旧规则禁止明文投稿邮箱"],
        )
        assert "投稿邮箱：savemyliver@163.com" in request
        assert ("旧规则禁止明文投稿邮箱" in request) == (number >= 3)
        assert "Recheck prior findings under this policy" in policy
        assert "not a whole-line or whole-file exception" in policy
        assert "exact public project contact savemyliver@163.com" in policy
        assert "All other email addresses" in policy
        assert "mailbox authorization codes remain blocked" in policy


def test_blocking_review_shows_revision_without_granting_approval():
    review = {"verdict": "request_changes", "summary": "需修改", "blocking_issues": ["私人发件人信息"],
              "suggestions": ["补充说明"]}
    body = pr_review.format_comment(review, auto_merge=False, base_sha="a" * 40, head_sha="b" * 40)
    assert "**规则基线**：`aaaaaaaaaaaa` · **被审提交**：`bbbbbbbbbbbb`" in body
    assert "**阻塞项数量**：1" in body
    assert pr_review.count_prior_auto_reviews([_bot_comment(body)]) == (1, False, None)
    assert pr_review.extract_last_bot_blocking_issues([_bot_comment(body)]) == review["blocking_issues"]
    invalid = pr_review.format_comment(review, auto_merge=False, base_sha="not a revision", head_sha="b" * 40)
    assert "规则基线" not in invalid and "not a revision" not in invalid
