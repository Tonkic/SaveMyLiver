"""Derive a beta display version without writing to Git, a counter or a Release."""
import json
import os
import re
import subprocess
from urllib.parse import urlencode


TAG = re.compile(r'v(?:0|[1-9][0-9]{0,5})(?:\.(?:0|[1-9][0-9]{0,5})){2}')


def display_version(history, introduced, releases, created, resolve, before):
    """history is newest first; a release on HEAD cannot renumber HEAD itself."""
    if not history or introduced not in history:
        raise ValueError('Missing development numbering boundary')
    index = {sha: n for n, sha in enumerate(history)}
    for release in sorted(releases, key=lambda r: r.get('published_at') or '', reverse=True):
        tag = release['tag_name']
        if (release['draft'] or release['prerelease'] or not TAG.fullmatch(tag)
                or not release['published_at'] or release['published_at'] > created):
            continue
        distance = index.get(resolve(tag))
        if not distance:  # unrelated branch, or this very commit
            continue
        # A draft can sit unpublished while main continues building. Those
        # commits still belonged to the previous release cycle.
        number = min(distance, index[introduced] + 1)
        if distance <= index[introduced] and number > 1:
            for run in before(release['published_at']):
                if run['event'] in ('push', 'repository_dispatch') and run['head_branch'] == 'main':
                    number = min(number, index.get(run['head_sha'], number))
            if not number:
                continue
        return f'{tag[1:]}.dev{number}'
    raise ValueError('No published stable release on the main first-parent chain')


def output(*args):
    return subprocess.check_output(args, text=True, encoding='utf-8', timeout=90).strip()


def main():
    history = output('git', 'rev-list', '--first-parent', 'HEAD').splitlines()
    if history[0] != os.environ['GITHUB_SHA'] or output('git', 'rev-parse', '--is-shallow-repository') != 'false':
        raise ValueError('Expected the complete checked-out main history')
    introduced = output('git', 'log', '--first-parent', '--diff-filter=A', '--format=%H',
                        '--', 'tools/release/dev_version.py').splitlines()[-1]
    repo = os.environ['GITHUB_REPOSITORY']
    run = os.environ['GITHUB_RUN_ID']
    created = output('gh', 'api', f'repos/{repo}/actions/runs/{run}', '--jq', '.created_at')
    pages = json.loads(output('gh', 'api', '--paginate', '--slurp', f'repos/{repo}/releases?per_page=100'))
    releases = [r for page in pages for r in page]

    def before(published):
        query = urlencode({'branch': 'main', 'created': '<' + published, 'per_page': 100})
        url = f'repos/{repo}/actions/workflows/windows-product.yml/runs?{query}'
        return json.loads(output('gh', 'api', url))['workflow_runs']

    print(display_version(history, introduced, releases, created,
                          lambda tag: output('git', 'rev-parse', '--verify', f'refs/tags/{tag}^{{commit}}'), before))


if __name__ == '__main__':
    main()
