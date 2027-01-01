"""Build and verify the SaveMyLiver community catalog from declarative event_packs."""

from __future__ import annotations

import argparse
import html
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path
from typing import Any

PACK_ID_RE = re.compile(r"^[a-z0-9][a-z0-9_-]{0,63}$")
RESERVED_IDS = frozenset(
    {"con", "prn", "aux", "nul"}
    | {f"com{i}" for i in range(10)}
    | {f"lpt{i}" for i in range(10)}
)
SEMVER_RE = re.compile(
    r"^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)"
    r"(?:-[0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*)?$"
)
OFFICIAL_FEED_URL = "https://tonkic.github.io/SaveMyLiver/community/index.json"


def is_valid_pack_id(pack_id: str) -> bool:
    return bool(PACK_ID_RE.fullmatch(pack_id)) and pack_id not in RESERVED_IDS


def load_versions(path: Path) -> dict[str, str]:
    if not path.is_file():
        return {}
    raw = json.loads(path.read_text(encoding="utf-8"))
    if not isinstance(raw, dict):
        raise ValueError(f"{path} must be a JSON object mapping pack id to semver")
    out: dict[str, str] = {}
    for k, v in raw.items():
        if not isinstance(k, str) or not is_valid_pack_id(k):
            raise ValueError(f"Invalid pack id in {path}: {k!r}")
        if not isinstance(v, str) or not SEMVER_RE.fullmatch(v) or len(v) > 64:
            raise ValueError(f"Invalid semver for {k!r} in {path}: {v!r}")
        out[k] = v
    return out


def resolve_exe(root: Path, explicit: str | None) -> Path:
    if explicit:
        p = Path(explicit)
        if not p.is_file():
            raise FileNotFoundError(f"savemyliver executable not found: {p}")
        return p.resolve()
    candidates = [
        root / "target" / "release" / "savemyliver.exe",
        root / "target" / "release" / "savemyliver",
        root / "target" / "debug" / "savemyliver.exe",
        root / "target" / "debug" / "savemyliver",
    ]
    for candidate in candidates:
        if candidate.is_file():
            return candidate.resolve()
    raise FileNotFoundError("Could not locate compiled savemyliver binary; pass --exe")


def run_sml(exe: Path, args: list[str], *, env: dict[str, str], cwd: Path) -> Any:
    proc = subprocess.run(
        [str(exe), *args],
        cwd=cwd,
        env=env,
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
        timeout=60,
        check=False,
    )
    if proc.returncode != 0:
        detail = (proc.stderr or proc.stdout).strip()
        raise RuntimeError(f"savemyliver {' '.join(args)} failed: {detail}")
    return json.loads(proc.stdout)


def render_landing_html(entries: list[dict[str, Any]]) -> str:
    rows: list[str] = []
    groups: dict[str, list[dict[str, Any]]] = {}
    for item in entries:
        groups.setdefault(item.get("game_name") or "未分类", []).append(item)
    for name in sorted(groups, key=lambda key: (key == "未分类", key)):
        glyph = "📁" if name == "未分类" else "🎮"
        rows.append(
            '<tbody><tr><th class="game" scope="rowgroup" colspan="5">'
            f'<span aria-hidden="true">{glyph}</span>{html.escape(name)}</th></tr>'
        )
        items = sorted(groups[name], key=lambda item: item.get("start_date") or "", reverse=True)
        rows.extend(render_pack_row(item) for item in items)
        rows.append("</tbody>")
    table_body = "\n".join(rows) or (
        '<tbody><tr><td colspan="5">当前目录暂无已发布活动包。欢迎通过 PR 或投稿邮箱提交声明式活动包。</td></tr></tbody>'
    )
    return f"""<!doctype html>
<html lang="zh-CN">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <title>护肝酱 · SaveMyLiver 社区活动目录</title>
  <style>
    :root {{ color-scheme: light dark; font-family: system-ui, -apple-system, "Microsoft YaHei", sans-serif; }}
    body {{ max-width: 960px; margin: 2rem auto; padding: 0 1rem; line-height: 1.6; }}
    code, pre {{ font-family: ui-monospace, SFMono-Regular, Consolas, monospace; }}
    pre {{ padding: 0.85rem 1rem; border-radius: 8px; overflow-x: auto; border: 1px solid #8884; }}
    table {{ width: 100%; border-collapse: collapse; margin-top: 1rem; }}
    th, td {{ text-align: left; padding: 0.65rem 0.75rem; border-bottom: 1px solid #8884; vertical-align: top; }}
    .game {{ font-size: 1.25rem; padding-top: 1.4rem; overflow-wrap: anywhere; }}
    .game span {{ display: inline-grid; place-items: center; margin-right: .55rem; width: 2rem; height: 2rem; border-radius: .6rem; background: #408cff22; }}
    .catalog {{ overflow-x: auto; }}
    .catalog td {{ overflow-wrap: anywhere; min-width: 6rem; }}
    .meta {{ color: #666; font-size: 0.95rem; }}
  </style>
</head>
<body>
  <h1>护肝酱 · SaveMyLiver 社区活动目录</h1>
  <nav aria-label="项目文档"><a href="docs/user/">用户图解</a> · <a href="docs/developer/developer.html">开发者架构图</a> · <a href="roadmap/">在线开发路线图 ↗</a></nav>
  <p class="meta">仅收录纯数据声明式活动包（<code>.smlpack</code>），无可执行代码、路径或账号信息。所有包均经 Rust 校验器与 SHA-256 摘要校验。</p>
  <h2>在 SaveMyLiver 中订阅</h2>
  <p>在桌面端「社区 → 发现」点击<strong>获取官方社区目录</strong>，或通过 CLI 获取：</p>
  <pre>savemyliver.exe plugin community {OFFICIAL_FEED_URL}</pre>
  <p>目录索引 JSON：<a href="community/index.json"><code>community/index.json</code></a>（共 {len(entries)} 个公开活动包）</p>
  <h2>已发布活动包</h2>
  <div class="catalog">
  <table>
    <thead>
      <tr>
        <th>活动</th>
        <th>版本</th>
        <th>开始日期</th>
        <th>SHA-256</th>
        <th>下载</th>
      </tr>
    </thead>
    {table_body}
  </table>
  </div>
  <h2>提交活动包</h2>
  <ul>
    <li><strong>GitHub PR</strong>：在 <a href="https://github.com/Tonkic/SaveMyLiver">Tonkic/SaveMyLiver</a> 提交 <code>event_packs/&lt;id&gt;/graph.json</code>，通过离线 Rust 校验与 AI 审阅后自动发布。</li>
    <li><strong>邮箱投稿</strong>：将 <code>.smlpack</code> 或 <code>graph.json</code> 作为附件发送至 <code>savemyliver@163.com</code>，流水线剥离邮件个人信息后由 Rust 校验器与 AI 自动审核并上架。</li>
  </ul>
</body>
</html>
"""


def render_pack_row(item: dict[str, Any]) -> str:
    activity = html.escape(str(item.get("activity_name") or item["id"]))
    start = html.escape(str(item.get("start_date") or "日期未公布"))
    pack_id = html.escape(str(item["id"]))
    version = html.escape(str(item["version"]))
    sha = html.escape(str(item["sha256"]))
    file_name = html.escape(str(item["file"]))
    return (
        "<tr>"
        f"<td><strong>{activity}</strong><br><code>{pack_id}</code></td>"
        f"<td>v{version}</td>"
        f"<td>{start}</td>"
        f"<td><code>{sha[:16]}…</code></td>"
        f'<td><a href="community/{file_name}">{file_name}</a></td>'
        "</tr>"
    )


def game_directory(path: Path) -> bytes:
    """Only public display names and aliases may be published, never launch data."""
    raw = path.read_bytes()
    if len(raw) > 256 * 1024:
        raise ValueError("Game directory too large")
    feed = json.loads(raw.decode("utf-8"))
    if (not isinstance(feed, dict) or set(feed) != {"format", "games"}
            or type(feed["format"]) is not int or feed["format"] != 1
            or not isinstance(feed["games"], list) or not 1 <= len(feed["games"]) <= 2048):
        raise ValueError("Invalid game directory")
    keys = {}
    names = set()
    for row in feed["games"]:
        if not isinstance(row, dict) or set(row) - {"name", "aliases"}:
            raise ValueError("Unexpected game metadata")
        name, aliases = row.get("name"), row.get("aliases", [])
        if (not isinstance(name, str) or name in names or not isinstance(aliases, list)
                or len(aliases) > 24):
            raise ValueError("Invalid or duplicate game")
        names.add(name)
        for text in [name, *aliases]:
            if (not isinstance(text, str) or not 1 <= len(text) <= 64 or text != text.strip()
                    or not text.isprintable() or any(c in text for c in '/\\<>|"`')):
                raise ValueError("Invalid game name")
            key = re.sub(r"[\s:：·™®-]", "", text).lower()
            if not key or keys.setdefault(key, name) != name:
                raise ValueError("Ambiguous game alias")
    return raw


def build_catalog(
    *,
    root: Path,
    out_dir: Path,
    exe: Path,
    versions_file: Path,
    include_unnamed: bool = False,
) -> dict[str, Any]:
    packs_dir = (root / "event_packs").resolve()
    if not packs_dir.is_dir():
        raise FileNotFoundError(f"event_packs directory not found: {packs_dir}")

    versions = load_versions(versions_file)
    community_dir = out_dir / "community"
    if community_dir.exists():
        shutil.rmtree(community_dir)
    community_dir.mkdir(parents=True, exist_ok=True)

    with tempfile.TemporaryDirectory(prefix="sml-catalog-home-") as tmp_home:
        env = os.environ.copy()
        env["SML_HOME"] = str(Path(tmp_home).resolve())
        env["SML_PACKS"] = str(packs_dir)

        inspected: list[dict[str, Any]] = []
        published: list[dict[str, Any]] = []

        for child in sorted(packs_dir.iterdir(), key=lambda p: p.name):
            if not child.is_dir():
                raise ValueError(f"Unexpected non-directory in event_packs/: {child.name}")
            pack_id = child.name
            if not is_valid_pack_id(pack_id):
                raise ValueError(f"Invalid pack directory name: {pack_id}")

            info = run_sml(exe, ["plugin", "inspect", str(child)], env=env, cwd=root)
            inspected.append(info)

            activity_name = info.get("activity_name")
            if not include_unnamed and not activity_name:
                continue

            version = versions.get(pack_id, "1.0.0")
            archive = community_dir / f"{pack_id}.smlpack"
            packed = run_sml(
                exe,
                ["plugin", "pack", str(child), version, str(archive)],
                env=env,
                cwd=root,
            )
            published.append(packed)

        entries = run_sml(exe, ["plugin", "index", str(community_dir)], env=env, cwd=root)
        index_path = community_dir / "index.json"
        verified = run_sml(exe, ["plugin", "community", str(index_path)], env=env, cwd=root)
        if len(verified) != len(entries):
            raise RuntimeError("Verified community catalog count mismatch")

    (community_dir / "games.json").write_bytes(game_directory(root / "catalog" / "games.json"))
    (out_dir / "index.html").write_text(render_landing_html(entries), encoding="utf-8")
    (out_dir / ".nojekyll").write_text("", encoding="utf-8")
    roadmap_script = root / "tools" / "roadmap" / "export_static.py"
    if roadmap_script.is_file():
        subprocess.run(
            [sys.executable, "-B", str(roadmap_script), "--out", str(out_dir / "roadmap")],
            cwd=root,
            check=True,
        )
    subprocess.run(
        [sys.executable, "-B", str(root / "tools/roadmap/export_guide.py"), "--out", str(out_dir / "docs")],
        cwd=root,
        check=True,
    )
    return {
        "inspected_count": len(inspected),
        "published_count": len(entries),
        "published_ids": [item["id"] for item in entries],
        "index_path": str(community_dir / "index.json"),
    }


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Build and verify SaveMyLiver community catalog")
    parser.add_argument("--root", default=".", help="Repository root directory")
    parser.add_argument("--out", default="site", help="Output directory for GitHub Pages artifact")
    parser.add_argument("--exe", default="", help="Path to compiled savemyliver binary")
    parser.add_argument(
        "--versions",
        default="tools/community_versions.json",
        help="Path to community_versions.json",
    )
    parser.add_argument(
        "--check",
        action="store_true",
        help="Validate all packs and build catalog in a temporary directory without modifying workspace",
    )
    args = parser.parse_args(argv)

    root = Path(args.root).resolve()
    exe = resolve_exe(root, args.exe or None)
    versions_file = (root / args.versions).resolve()

    if args.check:
        with tempfile.TemporaryDirectory(prefix="sml-catalog-check-") as tmp_out:
            summary = build_catalog(
                root=root,
                out_dir=Path(tmp_out),
                exe=exe,
                versions_file=versions_file,
            )
    else:
        summary = build_catalog(
            root=root,
            out_dir=(root / args.out).resolve(),
            exe=exe,
            versions_file=versions_file,
        )

    print(json.dumps(summary, ensure_ascii=False, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
