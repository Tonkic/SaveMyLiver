"""Export a read-only static snapshot of the SML roadmap for GitHub Pages.

Publishes only the curated public capability map (seed.py) and public Git HEAD
commit history. Never reads local SQLite archives or private prompts.
"""
import argparse
import json
import shutil
from pathlib import Path

from seed import initial
from server import HERE, STATUSES, git, history, validate

REPO_URL = 'https://github.com/Tonkic/SaveMyLiver'
STATIC_ASSETS = ('app.js', 'map.js', 'style.css', 'map.css')
MAX_COMMITS = 200


def export_static(out_dir: Path, *, repo_url: str = REPO_URL, max_commits: int = MAX_COMMITS) -> dict:
    out = Path(out_dir)
    out.mkdir(parents=True, exist_ok=True)
    for name in STATIC_ASSETS:
        shutil.copy2(HERE / name, out / name)

    html = (HERE / 'index.html').read_text(encoding='utf-8')
    meta = '  <meta name="roadmap-static" content="./static-state.json">\n'
    if 'roadmap-static' not in html:
        html = html.replace('</head>', meta + '</head>', 1)
    (out / 'index.html').write_text(html, encoding='utf-8')

    data = initial()
    validate(data)
    commits = history()[:max_commits]
    branch = git('branch', '--show-current').strip() or 'main'
    payload = {
        'readonly': True,
        'repoUrl': repo_url,
        'rev': 0,
        'branch': branch,
        'statuses': STATUSES,
        'pending': 0,
        'data': data,
        'commits': commits,
    }
    (out / 'static-state.json').write_text(
        json.dumps(payload, ensure_ascii=False, separators=(',', ':')),
        encoding='utf-8',
    )
    return {
        'out_dir': str(out),
        'goals': len(data['goals']),
        'modules': len(data['modules']),
        'commits': len(commits),
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--out', type=Path, required=True, help='Target output directory')
    parser.add_argument('--repo-url', default=REPO_URL)
    parser.add_argument('--max-commits', type=int, default=MAX_COMMITS)
    args = parser.parse_args()
    summary = export_static(args.out, repo_url=args.repo_url, max_commits=args.max_commits)
    print(json.dumps(summary, ensure_ascii=False))


if __name__ == '__main__':
    main()
