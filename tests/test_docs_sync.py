"""Offline documentation-policy tests; git fixtures never use the project repository."""

import importlib.util
import json
import subprocess
import sys
from pathlib import Path

import pytest
import yaml

ROOT = Path(__file__).resolve().parents[1]
SPEC = importlib.util.spec_from_file_location("docs_sync", ROOT / "tools/docs_sync.py")
assert SPEC is not None and SPEC.loader is not None
sync = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(sync)


def git(root, *args):
    return subprocess.check_output(
        ["git", "-c", "core.hooksPath=/dev/null", *args], cwd=root, stderr=subprocess.PIPE
    ).decode().strip()


def save(root, name, content):
    path = root / name
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(content, encoding="utf-8")


def commit(root, name, content):
    save(root, name, content)
    git(root, "add", "--", name)
    git(root, "commit", "-qm", "fixture")
    return git(root, "rev-parse", "HEAD")


@pytest.fixture
def repo(tmp_path):
    root = tmp_path / "repository"
    root.mkdir()
    git(root, "init", "-q", "--initial-branch=main")
    git(root, "config", "user.name", "Offline fixture")
    git(root, "config", "user.email", "fixture@example.invalid")
    git(root, "config", "commit.gpgsign", "false")
    git(root, "config", "core.autocrlf", "false")
    before = commit(root, "README.md", "# Example\n")
    head = commit(root, "src/example.py", "VALUE = 1\n")
    return root, before, head


def event(before, head, **extra):
    return {"before": before, "after": head, "ref": "refs/heads/main", **extra}


def report(before, head, changed=None):
    changed = changed or []
    return {"before": before, "head": head, "status": "建议修改" if changed else "无需修改",
            "changed_files": changed, "reason": "已检查当前实现；内部重构不改变操作。",
            "verification": ["源码与文档静态对照"], "test_evidence": "unavailable",
            "limitations": ["项目测试及真实运行未验证。"]}


def test_multi_commit_push_uses_full_range(repo):
    root, before, head = repo
    head = commit(root, "src/second.py", "SECOND = 2\n")
    context = sync.review_range(root, event(before, head), head)
    assert context["changed_files"] == ["src/example.py", "src/second.py"]
    assert context["base"] == before


def test_new_branch_reviews_full_tree(repo):
    root, _, head = repo
    context = sync.review_range(root, event("0" * 40, head), head)
    assert context["mode"] == "new_branch_full_tree"
    assert context["changed_files"] == ["src/example.py"]


def test_review_excludes_withdrawn_content_from_context_and_patch(repo, tmp_path):
    root, _, _ = repo
    commit(root, "tools/promo/local.py", "PRIVATE_FILE\n")
    before = commit(root, "tools/roadmap/public.json", '"WITHDRAWN_RECORD"\n')
    git(root, "rm", "tools/promo/local.py")
    commit(root, "tools/roadmap/public.json", "[]\n")
    commit(root, "README.md", "# Human update\n")
    head = commit(root, "src/example.py", "# Public update\n")
    payload = tmp_path / "event.json"
    payload.write_text(json.dumps(event(before, head)), encoding="utf-8")
    assert sync.main(["prepare", "--root", str(root), "--event", str(payload),
                      "--head", head, "--output", str(tmp_path)]) == 0
    context = json.loads((tmp_path / "context.json").read_text(encoding="utf-8"))
    assert context["changed_files"] == ["src/example.py"]
    patch = (tmp_path / "changes.diff").read_text(encoding="utf-8")
    assert "Public update" in patch and "Human update" not in patch
    assert "PRIVATE_FILE" not in patch and "WITHDRAWN_RECORD" not in patch


def test_human_only_push_skips_model_but_still_checks_links(repo, tmp_path, monkeypatch):
    root, _, _ = repo
    monkeypatch.syspath_prepend(str(ROOT / "tools"))
    import tonkic_docs_sync as api

    before = commit(root, "llmdoc/architecture.mdx", "# Overview\n")
    for name in ("README.md", "INSTALL.md", "docs/design.md", "docs/developer/developer.html",
                 "docs/developer/map.js", "docs/developer/map.css", "llmdoc/meta.json"):
        commit(root, name, "Human only\n")
    head = commit(root, "docs/user/index.html", '<img src="missing.png">')
    save(tmp_path, "event.json", json.dumps(event(before, head)))
    common = ["--root", str(root), "--event", str(tmp_path / "event.json"), "--head", head]
    assert sync.main(["prepare", *common, "--output", str(tmp_path)]) == 0
    context = json.loads((tmp_path / "context.json").read_text(encoding="utf-8"))
    assert context["changed_files"] == [] and context["reference_documents"] == {}
    assert (tmp_path / "changes.diff").read_bytes() == b""
    for var, name in [("DOCS_CONTEXT", "context.json"), ("DOCS_DIFF", "changes.diff"), ("DOCS_REPORT", "report.json")]:
        monkeypatch.setenv(var, str(tmp_path / name))
    monkeypatch.setattr(api, "call_api", lambda _: pytest.fail("unexpected model request"))
    assert api.main() == 0
    output = tmp_path / "report.json"
    assert "跳过模型" in output.read_text(encoding="utf-8")
    assert sync.main(["guard", *common, "--report", str(output)]) == 1
    save(root, "docs/user/missing.png", "fixture")
    assert sync.local_checks(root) == 1


def test_local_html_assets_and_cross_page_anchors(repo):
    root, _, _ = repo
    commit(root, "docs/user/index.html", '<a href="../developer/developer.html#flow">map</a>')
    commit(root, "docs/developer/developer.html", '<div id="flow"></div><script src="map.js"></script>')
    with pytest.raises(sync.ReviewError, match="map.js"):
        sync.local_checks(root)
    save(root, "docs/developer/map.js", "")
    assert sync.local_checks(root) == 2
    save(root, "docs/developer/developer.html", '<div id="changed"></div>')
    with pytest.raises(sync.ReviewError, match="Missing HTML anchor"):
        sync.local_checks(root)


@pytest.mark.parametrize("extra", [
    {"ref": "refs/heads/gh-aw/docs-sync/example"},
    {"ref": "refs/tags/v1"},
    {"deleted": True},
    {"before": "a" * 40},
    {"before": "main"},
    {"after": "b" * 40},
])
def test_invalid_or_agent_push_fails_closed(repo, extra):
    root, before, head = repo
    payload = event(before, head)
    payload.update(extra)
    with pytest.raises(sync.ReviewError):
        sync.review_range(root, payload, head)


def test_force_push_compares_explicit_trees(repo):
    root, before, old = repo
    git(root, "checkout", "-q", before)
    new = commit(root, "src/replacement.py", "REPLACEMENT = 1\n")
    context = sync.review_range(root, event(old, new, forced=True), new)
    assert context["changed_files"] == ["src/example.py", "src/replacement.py"]


@pytest.mark.parametrize("name", [
    "src/example.py", "tests/extra.py", "AGENTS.md", "uv.lock", "pyproject.toml",
    "tools/docs_sync.py", ".github/workflows/docs-sync.md",
    "docs/documentation-standard.md", "docs/documentation-workflow.md",
    "docs/live.md", "event_packs/demo/graph.json", "runs/evidence/frame.json",
    "data/event_memory/memory.json", "local/reviewed-daily.json", "Cargo.toml", "Cargo.lock",
    "docs/user/index.html", "docs/developer/developer.html", "llmdoc/runtime/input.mdx", "llmdoc/meta.json",
])
def test_forbidden_proposals_are_rejected(repo, name):
    root, _, head = repo
    save(root, name, "forbidden change\n")
    with pytest.raises(sync.ReviewError, match="Read-only"):
        sync.validate_proposal(root, head)


def test_committed_and_uncommitted_docs_are_checked(repo):
    root, _, head = repo
    commit(root, "README.md", "# Updated\n")
    save(root, "docs/design.md", "# Design\n")
    with pytest.raises(sync.ReviewError, match="Read-only"):
        sync.validate_proposal(root, head)


def test_deletion_is_rejected(repo):
    root, _, head = repo
    (root / "README.md").unlink()
    with pytest.raises(sync.ReviewError, match="Read-only"):
        sync.validate_proposal(root, head)


def test_renaming_source_to_document_cannot_bypass_allowlist(repo):
    root, _, head = repo
    git(root, "mv", "src/example.py", "example.md")
    with pytest.raises(sync.ReviewError, match="Read-only"):
        sync.validate_proposal(root, head)


def test_executable_index_mode_is_rejected(repo):
    root, _, head = repo
    git(root, "update-index", "--chmod=+x", "README.md")
    with pytest.raises(sync.ReviewError, match="Read-only"):
        sync.validate_proposal(root, head)


@pytest.mark.parametrize("link", ["missing.md", "../outside.md", "#missing-heading"])
def test_broken_links_fail(repo, link):
    root, _, head = repo
    save(root, "README.md", f"# Example\n[Bad]({link})\n")
    with pytest.raises(sync.ReviewError, match="link|heading"):
        sync.local_checks(root)


def test_unicode_heading_links_pass(repo):
    root, _, head = repo
    save(root, "README.md", "# 查看结果\n[结果](#查看结果)\n")
    assert sync.local_checks(root) == 1


@pytest.mark.parametrize("patch", [
    {"head": "b" * 40}, {"reason": ""}, {"test_evidence": "passed"},
    {"limitations": []}, {"limitations": ["Everything passed"]},
    {"status": "建议修改"}, {"status": "已更新"}, {"verification": []}, {"changed_files": ["README.md"]},
    {"status": "受阻"},
])
def test_false_or_incomplete_reports_fail(repo, patch):
    root, before, head = repo
    context = sync.review_range(root, event(before, head), head)
    proposal = report(before, head)
    proposal.update(patch)
    with pytest.raises(sync.ReviewError):
        sync.validate_report(proposal, context, [])


def test_no_change_report_requires_reason_and_unverified_limits(repo):
    root, before, head = repo
    context = sync.review_range(root, event(before, head), head)
    sync.validate_report(report(before, head), context, [])


def test_prepare_and_guard_cli_write_commit_bound_summary(repo, tmp_path, monkeypatch):
    root, before, head = repo
    payload = tmp_path / "event.json"
    payload.write_text(json.dumps(event(before, head)), encoding="utf-8")
    output = tmp_path / "context"
    common = ["--root", str(root), "--event", str(payload), "--head", head]
    assert sync.main(["prepare", *common, "--output", str(output)]) == 0
    assert json.loads((output / "context.json").read_text())["head"] == head
    proposal = tmp_path / "report.json"
    proposal.write_text(json.dumps(report(before, head)), encoding="utf-8")
    summary = tmp_path / "summary.md"
    monkeypatch.setenv("GITHUB_STEP_SUMMARY", str(summary))
    assert sync.main(["guard", *common, "--report", str(proposal)]) == 0
    assert head in summary.read_text(encoding="utf-8")
    assert "未验证" in summary.read_text(encoding="utf-8")
    assert "无需修改（仅报告，未写入仓库）" in summary.read_text(encoding="utf-8")
    proposal.unlink()
    assert sync.main(["guard", *common, "--report", str(proposal)]) == 1


def test_tonkic_workflow_only_uploads_read_only_reports():
    workflow = yaml.safe_load((ROOT / ".github/workflows/docs-sync-tonkic.yml").read_text(
        encoding="utf-8"))
    jobs = workflow["jobs"]
    assert jobs["review"]["permissions"] == {"contents": "read"}
    assert set(jobs) == {"review"}
    steps = jobs["review"]["steps"]
    assert steps[0]["with"]["persist-credentials"] is False
    review_text = (ROOT / ".github/workflows/docs-sync-tonkic.yml").read_text(encoding="utf-8")
    assert "TONKIC_API_KEY: ${{ secrets.TONKIC_API_KEY }}" in review_text
    api_step = next(s for s in jobs["review"]["steps"] if "TONKIC_API_MODEL" in s.get("env", {}))
    assert api_step["env"]["TONKIC_API_MODEL"] == "gpt-6.2-sol"
    assert api_step["env"]["DOCS_BEFORE"] == "${{ github.event.before }}"
    failure_upload, = (s for s in jobs["review"]["steps"] if s.get("if") == "failure()")
    assert failure_upload["with"]["path"] == api_step["env"]["DOCS_REPORT"]
    uploads = [s for s in steps if s.get("uses", "").startswith("actions/upload-artifact@")]
    assert len(uploads) == 2 and all(s["with"]["path"] == api_step["env"]["DOCS_REPORT"] for s in uploads)
    assert "if" not in uploads[0] and steps.index(uploads[0]) > steps.index(api_step)
    assert "python3 -I tools/tonkic_docs_sync.py" in review_text
    assert "python3 -I tools/docs_sync.py guard" in review_text
    assert review_text.index("tools/docs_sync.py guard") < review_text.index("actions/upload-artifact@")
    assert "--check-remote" in review_text
    for forbidden in (": write", "gh pr ", "git push", "git commit", "git switch", "github.token", "GH_TOKEN"):
        assert forbidden not in review_text
    assert "COPILOT_GITHUB_TOKEN" not in review_text


def test_guard_script_cli_is_standalone():
    result = subprocess.run([sys.executable, "-I", str(ROOT / "tools/docs_sync.py"), "--help"],
                            capture_output=True, check=False)
    assert result.returncode == 0


def test_staged_forbidden_change_cannot_hide_behind_restored_worktree(repo):
    root, _, head = repo
    save(root, "src/example.py", "FORBIDDEN = True\n")
    git(root, "add", "src/example.py")
    save(root, "src/example.py", "VALUE = 1\n")
    with pytest.raises(sync.ReviewError, match="Read-only"):
        sync.validate_proposal(root, head)


def test_project_documentation_links():
    assert sync.main(["links", "--root", str(ROOT)]) == 0


def test_renamed_heading_breaks_link_from_unchanged_page(repo):
    root, _, _ = repo
    head = commit(root, "docs/help.md", "[Example](../README.md#example)\n")
    save(root, "README.md", "# Renamed heading\n")
    with pytest.raises(sync.ReviewError, match="Missing heading in docs/help.md"):
        sync.local_checks(root)


def test_blocked_review_retains_reason_and_stops_publication(repo, tmp_path, monkeypatch):
    root, before, head = repo
    monkeypatch.syspath_prepend(str(ROOT / "tools"))
    import tonkic_docs_sync as api

    context = {"before": before, "head": head, "changed_files": ["src/example.py"],
               "reference_documents": {"llmdoc/architecture.mdx": "# Overview"},
               "reference_files": ["llmdoc/architecture.mdx"]}
    save(tmp_path, "context.json", json.dumps(context))
    save(tmp_path, "changes.diff", "")
    for var, name in [("DOCS_CONTEXT", "context.json"), ("DOCS_DIFF", "changes.diff"), ("DOCS_REPORT", "report.json")]:
        monkeypatch.setenv(var, str(tmp_path / name))
    monkeypatch.chdir(root)
    model = {**report(before, head), "status": "受阻", "edits": {}, "reason": "缺少版本记录"}
    def review(prompt):
        example = json.loads(next(line for line in prompt.splitlines() if line.startswith('{"status":')))
        for field in ("verification", "limitations"):
            assert isinstance(example[field], list) and example[field]
            assert all(isinstance(item, str) and item.strip() for item in example[field])
        return model

    monkeypatch.setattr(api, "call_api", review)
    assert api.main() == 1
    actual = json.loads((tmp_path / "report.json").read_text(encoding="utf-8"))
    assert actual == {**{k: v for k, v in model.items() if k != "edits"},
                      "reference_files": context["reference_files"], "manual_suggestions": {}}
    with pytest.raises(sync.ReviewError, match="缺少版本记录"):
        sync.validate_report(actual, context, [])

    for invalid in ("已对照文档", [], [""]):
        model.update(status="无需修改", verification=invalid)
        assert api.main() == 1
        rejected = json.loads((tmp_path / "report.json").read_text(encoding="utf-8"))
        assert rejected["status"] == "受阻" and "verification" in rejected["reason"]


def test_reference_selection_uses_commit_and_closes_prerequisites(repo, tmp_path, capsys):
    root, _, _ = repo
    commit(root, "docs/user/index.html", "HUMAN GUIDE\n")
    commit(root, "llmdoc/architecture.mdx", "# Overview\n")
    # Exercise CRLF even on Linux and ensure * does not consume a directory separator.
    (root / "llmdoc/other.mdx").write_bytes(b"---\r\ncode:\r\n  paths:\r\n    - src/*.rs\r\n---\r\nUNRELATED\r\n")
    git(root, "add", "llmdoc/other.mdx")
    commit(root, "llmdoc/meta.json", "LEDGER\n")
    for name, other in (("a", "b"), ("b", "a")):
        commit(root, f"llmdoc/{name}.mdx", f"---\nrelations:\n  requires:\n    - {other}.mdx\n"
               f"code:\n  paths:\n    - src/{name}/**/*.rs\n---\n# {name}\n")
    before = commit(root, "llmdoc/direct.mdx", "# Old\n")
    commit(root, "llmdoc/direct.mdx", "---\ncode:\n  paths:\n    - tools/elsewhere.py\n---\n# New\n")
    head = commit(root, "src/a/step.rs", "// feature\n")
    save(root, "docs/user/index.html", "LOCAL DRAFT")
    save(root, "llmdoc/private.mdx", "LOCAL DRAFT")
    save(tmp_path, "push.json", json.dumps(event(before, head)))
    assert sync.main(["prepare", "--root", str(root), "--event", str(tmp_path / "push.json"),
                      "--head", head, "--output", str(tmp_path)]) == 0
    context = json.loads((tmp_path / "context.json").read_text(encoding="utf-8"))
    refs = context["reference_documents"]
    assert context["reference_files"] == sorted(refs)
    assert set(refs) == {"llmdoc/architecture.mdx", "llmdoc/direct.mdx", "llmdoc/a.mdx", "llmdoc/b.mdx"}
    assert "HUMAN GUIDE" not in json.dumps(context)
    assert "REFERENCE ONLY" not in capsys.readouterr().out
    for word in ("UNRELATED", "LOCAL DRAFT", "LEDGER"):
        assert word not in json.dumps(context)


def test_reference_limits_and_unsafe_git_mode(repo, monkeypatch):
    root, _, before = repo
    head = commit(root, "llmdoc/architecture.mdx", "# Overview\n")
    with monkeypatch.context() as m:
        m.setattr(sync, "MAX_REFERENCE_BYTES", 2)
        with pytest.raises(sync.ReviewError, match="budget"):
            sync.reference_documents(root, sync.review_range(root, event(before, head), head))
    git(root, "update-index", "--chmod=+x", "llmdoc/architecture.mdx")
    git(root, "commit", "-qm", "executable")
    head = git(root, "rev-parse", "HEAD")
    with pytest.raises(sync.ReviewError, match="Unsafe"):
        sync.reference_documents(root, sync.review_range(root, event(before, head), head))


def test_mixed_push_only_reviews_llmdoc_and_never_writes(repo, tmp_path, monkeypatch):
    root, _, _ = repo
    monkeypatch.syspath_prepend(str(ROOT / "tools"))
    import tonkic_docs_sync as api

    topic = "llmdoc/architecture.mdx"
    page = "docs/developer/developer.html"
    commit(root, topic, "# Agent topic\n")
    before = commit(root, page, "<p>OLD HUMAN PAGE</p>\n")
    commit(root, page, "<p>NEW HUMAN PAGE</p>\n")
    commit(root, "README.md", "HUMAN INTRO\n")
    head = commit(root, "src/nested/example.rs", "// IMPLEMENTATION EVIDENCE\n")
    save(tmp_path, "push.json", json.dumps(event(before, head)))
    common = ["--root", str(root), "--event", str(tmp_path / "push.json"), "--head", head]
    assert sync.main(["prepare", *common, "--output", str(tmp_path)]) == 0
    for var, name in [("DOCS_CONTEXT", "context.json"), ("DOCS_DIFF", "changes.diff"),
                      ("DOCS_REPORT", "report.json"), ("GITHUB_STEP_SUMMARY", "summary.md")]:
        monkeypatch.setenv(var, str(tmp_path / name))
    monkeypatch.chdir(root)
    model = {**report(before, head), "status": "建议修改", "manual_suggestions": {topic: "核对入口"}}

    def review(prompt):
        assert "Agent topic" in prompt and "IMPLEMENTATION EVIDENCE" in prompt
        assert "HUMAN" not in prompt and page not in prompt and "README.md" not in prompt
        return model

    monkeypatch.setattr(api, "call_api", review)
    assert api.main() == 0
    path = tmp_path / "report.json"
    actual = json.loads(path.read_text(encoding="utf-8"))
    assert actual["changed_files"] == []
    assert actual["reference_files"] == [topic] and "Agent topic" not in json.dumps(actual)
    assert sync.main(["guard", *common, "--report", str(path)]) == 0
    assert "核对入口" in (tmp_path / "summary.md").read_text(encoding="utf-8")
    context = {"before": before, "head": head, "reference_files": [topic]}
    for bad in ({"reference_files": []}, {"status": "无需修改"},
                {"manual_suggestions": {"tools/docs_sync.py": "改规则"}},
                {"manual_suggestions": {topic: " "}}, {"changed_files": [page]},
                {"manual_suggestions": {page: "修改页面"}}, {"edits": {topic: "change"}}):
        with pytest.raises(sync.ReviewError):
            sync.validate_report({**actual, **bad}, context, [])
    for target in (topic, page, "README.md"):
        model.update(edits={target: "forbidden"}, changed_files=[target])
        assert api.main() == 1
        assert not sync.proposal_paths(root, head)
    model.update(edits={}, changed_files=[], manual_suggestions={page: "不应评阅"})
    assert api.main() == 1
