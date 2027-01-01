"""Prepare read-only llmdoc reviews and check local documentation links without a model."""

from __future__ import annotations

import argparse
from fnmatch import fnmatchcase
import json
import os
import re
from html.parser import HTMLParser
import subprocess
import sys
from pathlib import Path
from urllib.parse import unquote, urlsplit

# One pathspec for both the name list and the patch (including deleted lines).
# Human documentation is checked locally and is never model review input.
REVIEW_PATHS = (
    "llmdoc/*.mdx", "llmdoc.probes.json", "Cargo.toml", "Cargo.lock", "build.rs",
    "src/*.rs", "src/*.py", "tests/*.rs", "tests/*.py", "tools/*.py", "tools/*.ps1",
    "tools/*.iss", "tools/*.cmd", ".github/workflows/*.yml", "event_packs/*/graph.json",
    "catalog/*.json", "examples/*.json", ":(exclude,top,icase)tools/promo/",
)
TOPIC = re.compile(r"llmdoc/(?:[a-z0-9_-]+/)*[a-z0-9_-]+\.mdx")
MAX_REFERENCE_BYTES = 200_000
SHA = re.compile(r"[0-9a-f]{40}\Z")
MAX_DOCUMENT_BYTES = 120_000


class ReviewError(ValueError):
    """A missing fact or unsafe change prevents validation."""


def git(root: Path, *args: str, input_data: bytes | None = None) -> bytes:
    result = subprocess.run(
        ["git", "-c", "core.fsmonitor=false", "-c", "core.hooksPath=/dev/null", *args],
        cwd=root,
        input=input_data,
        capture_output=True,
        check=False,
        timeout=60,
    )
    if result.returncode:
        raise ReviewError(f"git {args[0]} failed: {result.stderr.decode('utf-8', 'replace').strip()}")
    return result.stdout


def commit(root: Path, value: str) -> str:
    if not isinstance(value, str) or not SHA.fullmatch(value):
        raise ReviewError("Expected a full lowercase 40-character commit SHA")
    resolved = git(root, "rev-parse", "--verify", f"{value}^{{commit}}").decode().strip()
    if resolved != value:
        raise ReviewError("Commit identity mismatch")
    return value


def paths(data: bytes) -> list[str]:
    return sorted({part.decode("utf-8", "strict") for part in data.split(b"\0") if part})


def review_range(root: Path, event: dict, expected_head: str) -> dict:
    ref = event.get("ref", "")
    if not isinstance(ref, str) or not ref.startswith("refs/heads/"):
        raise ReviewError("Only branch push events are supported")
    branch = ref.removeprefix("refs/heads/")
    if event.get("deleted") or event.get("after") == "0" * 40:
        raise ReviewError("Deleted branches have no reviewable head")
    if branch.startswith("gh-aw/"):
        raise ReviewError("Agent-generated branches are excluded to prevent loops")
    if git(root, "check-ref-format", ref):
        raise ReviewError("Invalid branch ref")
    head = commit(root, expected_head)
    if event.get("after") != head:
        raise ReviewError("Push after SHA does not match the workflow SHA")
    before = event.get("before")
    if not isinstance(before, str) or not SHA.fullmatch(before):
        raise ReviewError("Push before SHA is missing or invalid; do not guess a parent")
    if before == "0" * 40:
        default_branch = (event.get("repository") or {}).get("default_branch")
        merge_base = None
        if isinstance(default_branch, str) and default_branch and branch != default_branch:
            for ref in (f"refs/remotes/origin/{default_branch}", f"refs/heads/{default_branch}"):
                try:
                    candidate = git(root, "merge-base", ref, head).decode().strip()
                except ReviewError:
                    continue
                if SHA.fullmatch(candidate) and candidate != head:
                    merge_base = candidate
                    break
        if merge_base:
            base = merge_base
            mode = "new_branch_merge_base"
        else:
            base = git(root, "hash-object", "-t", "tree", "--stdin", input_data=b"").decode().strip()
            mode = "new_branch_full_tree"
    else:
        base = commit(root, before)
        mode = "push_range"
    changed = paths(git(root, "diff", "--no-ext-diff", "--no-textconv", "--no-renames",
                        "--name-only", "-z", base, head, "--", *REVIEW_PATHS))
    return {"before": before, "base": base, "head": head, "branch": branch,
            "mode": mode, "changed_files": changed, "test_evidence": "unavailable"}


def topic_matches(path: str, pattern: str) -> bool:
    # fnmatch alone lets a single star consume a slash. Only **/ spans directories.
    if "**/" in pattern:
        return fnmatchcase(path, pattern) or fnmatchcase(path, pattern.replace("**/", ""))
    return path.count("/") == pattern.count("/") and fnmatchcase(path, pattern)


def reference_documents(root: Path, context: dict) -> dict[str, str]:
    """Read only ordinary blobs from the reviewed commit, never a working copy or a path from MDX."""
    if not context["changed_files"]:
        return {}
    tree = git(root, "ls-tree", "-rlz", context["head"], "--", "llmdoc/")
    documents = {}
    size = 0
    for entry in tree.split(b"\0"):
        if not entry:
            continue
        info, path = entry.split(b"\t", 1)
        name = path.decode("utf-8")
        if not TOPIC.fullmatch(name):
            continue
        mode, kind, oid, length = info.split()
        if mode != b"100644" or kind != b"blob" or int(length) > MAX_DOCUMENT_BYTES:
            raise ReviewError(f"Unsafe or oversized review reference: {name}")
        size += int(length)
        if size > MAX_REFERENCE_BYTES or len(documents) >= 100:
            raise ReviewError("Review reference inventory exceeds its budget")
        blob = git(root, "cat-file", "blob", oid.decode("ascii"))
        documents[name] = blob.decode("utf-8").replace("\r\n", "\n")

    # SML uses plain, indented lists for code.paths and relations.requires.
    # This selects extra context only. Unknown path syntax includes the topic;
    # llmdoc validate/eval remain responsible for schema and routing checks.
    selected = {"llmdoc/architecture.mdx"}
    requires = {}
    changed = context["changed_files"]
    for name, text in documents.items():
        header = text.split("\n---\n", 1)
        fields = header[0] + "\n" if len(header) == 2 and text.startswith("---\n") else ""
        lists = dict(re.findall(r"(?m)^  (paths|requires):\n((?:    - [^\n]+\n)+)", fields))
        patterns = [line[6:] for line in lists.get("paths", "").splitlines()]
        requires[name] = {"llmdoc/" + line[6:] for line in lists.get("requires", "").splitlines()}
        if (name in changed or not patterns
                or any(not re.fullmatch(r"[\w./*-]+", p) for p in patterns)
                or any(topic_matches(path, pattern) for pattern in patterns for path in changed)):
            selected.add(name)
    pending = list(selected)
    while pending:
        for prerequisite in requires.get(pending.pop(), set()) - selected:
            selected.add(prerequisite)
            pending.append(prerequisite)
    return {name: documents[name] for name in sorted(selected & documents.keys())}


def markdown_headings(text: str) -> set[str]:
    text = re.sub(r"(?ms)^\s*(`{3,}|~{3,}).*?^\s*\1\s*$", "", text)
    seen: dict[str, int] = {}
    anchors = set()
    for match in re.finditer(r"(?m)^#{1,6}\s+(.+?)\s*#*\s*$", text):
        slug = re.sub(r"[^\w\s-]", "", match.group(1).strip().lower()).replace(" ", "-")
        count = seen.get(slug, 0)
        seen[slug] = count + 1
        anchors.add(slug if count == 0 else f"{slug}-{count}")
    return anchors


def tracked_markdown(root: Path) -> list[str]:
    tracked = set(paths(git(root, "ls-files", "-z", "--", "*.md")))
    deleted = set(paths(git(root, "ls-files", "--deleted", "-z", "--", "*.md")))
    untracked = set(paths(git(root, "ls-files", "--others", "--exclude-standard", "-z", "--", "*.md")))
    return sorted((tracked - deleted) | untracked)


class GuideLinks(HTMLParser):
    """Collect only static links and anchors; never render or run page scripts."""

    def __init__(self, text: str):
        super().__init__()
        self.anchors = set()
        self.targets = []
        self.feed(text)
        self.close()

    def handle_starttag(self, tag, attrs):
        for key, value in attrs:
            if key == "id" and value:
                self.anchors.add(value)
            if key in ("href", "src") and value:
                self.targets.append(value)


def local_checks(root: Path) -> int:
    pages = paths(git(root, "ls-files", "-z", "--", "docs/user/*.html", "docs/developer/*.html"))
    return check_links(root, tracked_markdown(root) + pages)


def check_links(root: Path, names: list[str] | tuple[str, ...]) -> int:
    count = 0
    for name in names:
        page = root / name
        if page.is_symlink() or not page.resolve().is_relative_to(root.resolve()):
            raise ReviewError(f"Document escapes repository: {name}")
        if not page.is_file() or page.stat().st_size > MAX_DOCUMENT_BYTES:
            raise ReviewError(f"Missing or oversized document: {name}")
        text = page.read_text(encoding="utf-8")
        if page.suffix == ".html":
            targets = GuideLinks(text).targets
        else:
            text = re.sub(r"(?ms)^\s*(`{3,}|~{3,}).*?^\s*\1\s*$", "", text)
            text = re.sub(r"`[^`\n]+`", "", text)
            targets = re.findall(r"\[[^\]\n]*\]\(([^\s)]+)\)", text)
            targets.extend(re.findall(r'<(?:img|a)\b[^>]*?\b(?:src|href)="([^"]+)"', text))
        for target in targets:
            link = urlsplit(target.strip("<>"))
            if link.scheme or link.netloc:
                continue
            relative = unquote(link.path)
            destination = (page.parent / relative).resolve() if relative else page.resolve()
            if not destination.is_relative_to(root.resolve()) or not destination.exists():
                raise ReviewError(f"Broken or out-of-root local link in {name}: {target}")
            if (link.fragment and destination.suffix == ".md"
                    and unquote(link.fragment) not in markdown_headings(
                        destination.read_text(encoding="utf-8")
                    )):
                raise ReviewError(f"Missing heading in {name}: {target}")
            if link.fragment and destination.suffix == ".html":
                anchors = GuideLinks(destination.read_text(encoding="utf-8")).anchors
                if unquote(link.fragment) not in anchors:
                    raise ReviewError(f"Missing HTML anchor in {name}: {target}")
            count += 1
    return count


def proposal_paths(root: Path, head: str) -> list[str]:
    commit(root, head)
    tracked = git(root, "diff", "--no-ext-diff", "--no-textconv", "--no-renames",
                  "--name-only", "-z", head, "--")
    staged = git(root, "diff", "--cached", "--no-ext-diff", "--no-textconv", "--no-renames",
                 "--name-only", "-z", head, "--")
    untracked = git(root, "ls-files", "--others", "--exclude-standard", "-z")
    return sorted(set(paths(tracked) + paths(staged) + paths(untracked)))


def validate_proposal(root: Path, head: str) -> list[str]:
    changed = proposal_paths(root, head)
    if changed:
        raise ReviewError("Read-only review modified the repository: " + ", ".join(changed))
    local_checks(root)
    return changed


def validate_report(report: dict, context: dict, changed: list[str]) -> None:
    if report.get("before") != context["before"] or report.get("head") != context["head"]:
        raise ReviewError("Report does not describe this exact push range")
    if report.get("status") not in {"建议修改", "无需修改", "受阻"}:
        raise ReviewError("Report must state 建议修改, 无需修改, or 受阻")
    if changed or report.get("changed_files") != [] or report.get("edits", {}) != {}:
        raise ReviewError("Read-only reviews cannot include edits")
    if not isinstance(report.get("reason"), str) or not report["reason"].strip():
        raise ReviewError("Report must explain the documentation impact or no-change decision")
    for field in ("verification", "limitations"):
        items = report.get(field)
        if not isinstance(items, list) or not items or any(
            not isinstance(item, str) or not item.strip() for item in items
        ):
            raise ReviewError(f"Report must provide a nonempty {field} list")
    # This workflow deliberately never runs project or game code. Do not accept invented CI claims.
    if report.get("test_evidence") != "unavailable":
        raise ReviewError("This workflow has no project test evidence; mark it unavailable")
    if not any("未验证" in item for item in report["limitations"]):
        raise ReviewError("Missing test evidence must be explicitly labelled 未验证")
    if report["status"] == "受阻":
        raise ReviewError("Agent reported a blocker: " + report["reason"])
    if report.get("reference_files", []) != context.get("reference_files", []):
        raise ReviewError("Report read-only references do not match this commit")
    manual = report.get("manual_suggestions", {})
    if not isinstance(manual, dict) or any(
        not TOPIC.fullmatch(name) or name not in context.get("reference_files", [])
        or not isinstance(note, str) or not note.strip()
        for name, note in manual.items()
    ):
        raise ReviewError("Manual suggestions must refer to supplied read-only documents")
    if bool(manual) != (report["status"] == "建议修改"):
        raise ReviewError("Report status disagrees with actual documentation changes")


def write_summary(context: dict, report: dict, changed: list[str]) -> None:
    summary = os.environ.get("GITHUB_STEP_SUMMARY")
    if not summary:
        return
    lines = ["## SaveMyLiver · llmdoc 静态审阅", "",
             f"检查范围：`{context['before']}` → `{context['head']}`",
             f"文档结果：{report['status']}（仅报告，未写入仓库）", f"审阅说明：{report['reason']}",
             "知识库主题：" + (", ".join(context.get("reference_files", [])) or "无"),
             "人类文档由维护者审阅；程序只核对本地链接和资源。项目测试与实机未验证。"]
    if report.get("manual_suggestions"):
        lines.extend(["", "### 需人工跟进（未编辑）"])
        lines.extend(f"- `{name}`：{note}" for name, note in report["manual_suggestions"].items())
    lines.extend(["", "### 静态核对与限制"])
    lines.extend("- " + item for item in report["verification"])
    lines.extend("- " + item for item in report["limitations"])
    with Path(summary).open("a", encoding="utf-8") as stream:
        stream.write("\n".join(lines) + "\n")


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("command", choices=["prepare", "guard", "links"])
    parser.add_argument("--root", type=Path, default=Path.cwd())
    parser.add_argument("--event", type=Path)
    parser.add_argument("--head")
    parser.add_argument("--output", type=Path)
    parser.add_argument("--report", type=Path)
    parser.add_argument("--check-remote", action="store_true")
    args = parser.parse_args(argv)
    try:
        root = args.root.resolve()
        if args.command == "links":
            print(json.dumps({"status": "ok", "local_links": local_checks(root)}))
            return 0
        if args.event is None or args.head is None:
            raise ReviewError("--event and --head are required")
        event = json.loads(args.event.read_text(encoding="utf-8"))
        context = review_range(root, event, args.head)
        references = reference_documents(root, context)
        context["reference_files"] = list(references)
        if args.command == "prepare":
            if args.output is None:
                raise ReviewError("--output is required")
            args.output.mkdir(parents=True, exist_ok=True)
            (args.output / "context.json").write_text(
                json.dumps({**context, "reference_documents": references}, ensure_ascii=False, indent=2) + "\n",
                encoding="utf-8"
            )
            # Keep the same privacy exclusions for paths and patch, including deleted lines.
            patch = git(root, "diff", "--no-ext-diff", "--no-textconv", "--no-renames",
                        context["base"], context["head"], "--", *REVIEW_PATHS)
            if len(patch) > 1_000_000:
                raise ReviewError("Push diff exceeds 1 MB; split the review instead of truncating it")
            (args.output / "changes.diff").write_bytes(patch)
        else:
            if args.report is None or args.report.stat().st_size > 32_000:
                raise ReviewError("A bounded --report JSON is required")
            report = json.loads(args.report.read_text(encoding="utf-8"))
            changed = validate_proposal(root, context["head"])
            validate_report(report, context, changed)
            if args.check_remote:
                remote = git(root, "ls-remote", "--exit-code", "origin",
                             "refs/heads/" + context["branch"]).decode().split()
                if not remote or remote[0] != context["head"]:
                    raise ReviewError("Target branch advanced; this report cannot approve its new SHA")
            write_summary(context, report, changed)
        print(json.dumps({"status": "ok", "range": context}, ensure_ascii=False))
        return 0
    except (ReviewError, OSError, ValueError, subprocess.TimeoutExpired) as exc:
        message = f"文档结果：受阻\n验证与限制：{exc}"
        print(message, file=sys.stderr)
        summary = os.environ.get("GITHUB_STEP_SUMMARY")
        if summary:
            with Path(summary).open("a", encoding="utf-8") as stream:
                stream.write("\n" + message + "\n")
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
