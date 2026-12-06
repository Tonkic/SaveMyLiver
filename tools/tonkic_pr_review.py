"""TonKic API PR review and secret-allowlist auto-merge gate for SaveMyLiver."""

from __future__ import annotations

import json
import os
import re
import sys
import urllib.error
import urllib.request
from pathlib import Path
from typing import Any

DEFAULT_API_BASE = "https://tonkicapi.xyz/v1"
DEFAULT_MODEL = "gpt-6.2-sol"
MAX_DIFF_CHARS = 120_000


def parse_allowlist(raw: str) -> set[str]:
    """Parse comma/whitespace-separated GitHub usernames without logging them."""
    return {item.strip().lower() for item in re.split(r"[,\s;]+", raw) if item.strip()}


def should_auto_merge(
    *,
    author: str,
    same_repo: bool,
    allowlist_raw: str,
    verdict: str,
    blocking_issues: list[str],
) -> bool:
    """Only allow auto-merge for same-repo PRs by allowlisted authors with clean approval."""
    if not same_repo or verdict != "approve" or blocking_issues:
        return False
    allowlist = parse_allowlist(allowlist_raw)
    return bool(author.strip()) and author.strip().lower() in allowlist


def extract_json_object(text: str) -> dict[str, Any]:
    cleaned = text.strip()
    fenced = re.search(r"```(?:json)?\s*(\{.*?\})\s*```", cleaned, re.DOTALL)
    if fenced:
        cleaned = fenced.group(1)
    data = json.loads(cleaned)
    if not isinstance(data, dict):
        raise TypeError("Model response is not a JSON object")
    return data


def call_tonkic_review(
    *,
    api_key: str,
    api_base: str,
    model: str,
    title: str,
    body: str,
    diff_text: str,
) -> dict[str, Any]:
    system_prompt = (
        "You are the SaveMyLiver repository PR reviewer. "
        "Review the pull request diff pragmatically and concisely.\n"
        "Use blocking_issues ONLY for real hard blockers:\n"
        "1. Explicit plaintext credentials/secrets/tokens or unmasked game UIDs in text/logs.\n"
        "2. Malicious or out-of-bounds code: anti-cheat bypass, unauthorized network calls, "
        "or host file exfiltration in event_packs/*/skills/*.py.\n"
        "3. Clear crashes, syntax errors, or broken runtime contracts.\n"
        "Put everything else in suggestions (DO NOT block on them): "
        "heuristic/threshold/naming tweaks in `status: draft` event packs, "
        "binary PNG visual UID checks, hypothetical local symlink threat models, "
        "or requests for extra edge-case tests.\n"
        "If there are no hard blockers, return verdict='approve' and blocking_issues=[].\n"
        "Respond ONLY with a JSON object:\n"
        '{"verdict": "approve" | "request_changes" | "comment", '
        '"summary": "short Chinese summary", '
        '"blocking_issues": ["..."], '
        '"suggestions": ["..."]}'
    )
    truncated = diff_text[:MAX_DIFF_CHARS]
    if len(diff_text) > MAX_DIFF_CHARS:
        truncated += "\n\n[diff truncated at 120000 chars]"
    user_prompt = f"PR Title: {title}\n\nPR Body:\n{body or '(empty)'}\n\nDiff:\n```diff\n{truncated}\n```"
    payload = json.dumps(
        {
            "model": model,
            "temperature": 0,
            "messages": [
                {"role": "system", "content": system_prompt},
                {"role": "user", "content": user_prompt},
            ],
        }
    ).encode("utf-8")
    url = api_base.rstrip("/") + "/chat/completions"
    req = urllib.request.Request(
        url,
        data=payload,
        headers={
            "Authorization": f"Bearer {api_key}",
            "Content-Type": "application/json",
        },
        method="POST",
    )
    try:
        with urllib.request.urlopen(req, timeout=120) as resp:
            raw = json.loads(resp.read().decode("utf-8"))
    except urllib.error.HTTPError as exc:
        raise RuntimeError(f"TonKic API HTTP {exc.code}") from exc
    except urllib.error.URLError as exc:
        raise RuntimeError(f"TonKic API connection error: {exc.reason}") from exc
    content = raw["choices"][0]["message"]["content"]
    result = extract_json_object(content)
    verdict = str(result.get("verdict", "comment")).strip().lower()
    if verdict not in {"approve", "request_changes", "comment"}:
        verdict = "comment"
    blocking = [str(x) for x in (result.get("blocking_issues") or []) if str(x).strip()]
    suggestions = [str(x) for x in (result.get("suggestions") or []) if str(x).strip()]
    summary = str(result.get("summary") or "").strip() or "已完成自动审阅。"
    return {
        "verdict": verdict,
        "summary": summary,
        "blocking_issues": blocking,
        "suggestions": suggestions,
    }


def format_comment(review: dict[str, Any], *, auto_merge: bool) -> str:
    verdict_map = {
        "approve": "通过（APPROVE）",
        "request_changes": "需修改（REQUEST_CHANGES）",
        "comment": "待人工确认（COMMENT）",
    }
    lines = [
        "### SaveMyLiver Agent PR 自动审阅",
        f"- **结论**：{verdict_map.get(review['verdict'], review['verdict'])}",
        f"- **摘要**：{review['summary']}",
    ]
    if review["blocking_issues"]:
        lines.append("\n**阻塞项**")
        lines.extend(f"- {item}" for item in review["blocking_issues"])
    if review["suggestions"]:
        lines.append("\n**建议**")
        lines.extend(f"- {item}" for item in review["suggestions"])
    if auto_merge:
        lines.append("\n> 已通过自动审阅并满足维护者白名单条件，将自动合并。")
    else:
        lines.append("\n> 请仓库维护者人工确认后再合并。")
    return "\n".join(lines) + "\n"


def main() -> int:
    api_key = os.environ.get("TONKIC_API_KEY", "").strip()
    if not api_key:
        print("TONKIC_API_KEY is missing", file=sys.stderr)
        return 1
    api_base = os.environ.get("TONKIC_API_BASE", "").strip() or DEFAULT_API_BASE
    model = os.environ.get("TONKIC_API_MODEL", "").strip() or DEFAULT_MODEL
    diff_path = Path(os.environ["PR_DIFF_FILE"])
    comment_path = Path(os.environ["PR_COMMENT_FILE"])
    review = call_tonkic_review(
        api_key=api_key,
        api_base=api_base,
        model=model,
        title=os.environ.get("PR_TITLE", ""),
        body=os.environ.get("PR_BODY", ""),
        diff_text=diff_path.read_text(encoding="utf-8", errors="replace"),
    )
    auto_merge = should_auto_merge(
        author=os.environ.get("PR_AUTHOR", ""),
        same_repo=os.environ.get("PR_SAME_REPO", "").lower() == "true",
        allowlist_raw=os.environ.get("AUTO_MERGE_ALLOWLIST", ""),
        verdict=review["verdict"],
        blocking_issues=review["blocking_issues"],
    )
    comment_path.write_text(format_comment(review, auto_merge=auto_merge), encoding="utf-8")
    github_output = os.environ.get("GITHUB_OUTPUT")
    if github_output:
        with open(github_output, "a", encoding="utf-8") as fh:
            fh.write(f"verdict={review['verdict']}\n")
            fh.write(f"allow_auto_merge={'true' if auto_merge else 'false'}\n")
    print(f"verdict={review['verdict']} allow_auto_merge={auto_merge}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
