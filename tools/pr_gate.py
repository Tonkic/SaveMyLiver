"""Final, base-branch-only PR checks. Never check out or execute the proposed code."""
from __future__ import annotations

import json
import os
import re
import subprocess
from pathlib import Path

PACK = re.compile(r"event_packs/[a-z0-9][a-z0-9_-]{0,63}/graph\.json")
DOC = re.compile(r"(?:README|docs/[a-z0-9_-]+)\.md")
RUST = re.compile(r"(?:src|tests)/(?:[a-z0-9_]+/)*[a-z0-9_]+\.rs")
# Keep access control, dispatch and installation changes under manual review.
MANUAL_RUST = re.compile(r"src/(?:admin|channel|repair|service|update_gate|desktop/update)(?:\.rs|/)")
ROADMAP = re.compile(r"tools/roadmap/(?:[a-z0-9_-]+\.(?:py|js|css|html)|public\.json)")
ARCHITECTURE = {'tools/check_architecture.py', 'tools/test_architecture.py'}


def development_file(path: str) -> bool:
    """Positive scope only: no catch-all for tools, repository settings or workflow code."""
    if RUST.fullmatch(path):
        return not MANUAL_RUST.match(path)
    return bool(DOC.fullmatch(path) or ROADMAP.fullmatch(path) or path in ARCHITECTURE)


def eligible(event, pr, branch, files, maintainer):
    """Require fresh evidence; unknown file types, moves and deletions need a human."""
    original = event['pull_request']
    repo = event['repository']['full_name']
    head, base = original['head']['sha'], original['base']['sha']
    if not (pr['state'] == 'open' and pr['draft'] is False
            and pr['base']['ref'] == original['base']['ref'] == 'main'
            and pr['head']['repo']['full_name'] == original['head']['repo']['full_name'] == repo
            and pr['head']['sha'] == head and pr['base']['sha'] == branch['commit']['sha'] == base
            and branch['protected'] is True and pr['user']['login'] == original['user']['login']
            and len(files) == pr['changed_files'] > 0):
        return False
    if any(f['status'] not in ('added', 'modified') or 'previous_filename' in f for f in files):
        return False
    paths = {f['filename'] for f in files}
    if len(paths) != len(files):
        return False
    graphs = paths - {'tools/community_versions.json'}
    packs = bool(graphs) and all(PACK.fullmatch(p) for p in graphs)
    if pr['user']['login'] == 'github-actions[bot]':
        # The first two lines come from intake, never from user-supplied metadata.
        marker = f'<!-- mail-mode:auto_publish:{head} -->'
        return (packs and len(graphs) == 1 and pr['head']['ref'].startswith('mail-intake/')
                and all((p.get('body') or '').splitlines()[1:2] == [marker] for p in (original, pr)))
    return packs or (maintainer and all(development_file(p) for p in paths))


def api(path, *args):
    data = subprocess.check_output(['gh', 'api', path, *args], encoding='utf-8')
    return json.loads(data) if data.strip() else None


def run(event, maintainer):
    repo = 'repos/' + event['repository']['full_name']
    pull = f"{repo}/pulls/{int(event['number'])}"
    pages = api(pull + '/files?per_page=100', '--paginate', '--slurp')
    files = [f for page in pages for f in page]
    pr = api(pull)
    branch = api(repo + '/branches/main')
    if not eligible(event, pr, branch, files, maintainer):
        print('Not merged: check PR state, reviewed revisions and allowed file scope. '
              'A successful job does not imply a merge.')
        return
    # One conditional merge, not a queued request that could apply to a later SHA.
    result = api(pull + '/merge', '--method', 'PUT', '-f', 'merge_method=squash',
                 '-f', 'sha=' + pr['head']['sha'])
    if not result or result.get('merged') is not True or not result.get('sha'):
        raise RuntimeError('Merge not confirmed; no distribution requested')
    if api(repo + '/branches/main')['commit']['sha'] != result['sha']:
        print('Main advanced; do not dispatch a build for another commit.')
        return
    api(repo + '/dispatches', '--method', 'POST', '-f', 'event_type=sml-main-updated')


if __name__ == '__main__':
    if os.environ['GITHUB_EVENT_NAME'] != 'pull_request':
        raise SystemExit('Expected pull_request')
    run(json.loads(Path(os.environ['GITHUB_EVENT_PATH']).read_text(encoding='utf-8')),
        os.environ.get('MAINTAINER') == 'true')
