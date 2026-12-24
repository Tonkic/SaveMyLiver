"""Copy the original Actions ZIP to Pages. Never extract or execute the artifact."""
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess

REPO = 'Tonkic/SaveMyLiver'
WORKFLOW = 'windows-product.yml'
NAME = 'sml-beta-windows-x64'
MAX_BYTES = 128 * 1024 * 1024


def get(path):
    return subprocess.check_output(['gh', 'api', f'repos/{REPO}/{path}'])


def mirror(folder, fetch=get, *, current_run=None, sha=None):
    if current_run is not None:
        # Called by the Windows workflow after its package job succeeds. The
        # enclosing run cannot be marked successful until Pages has deployed.
        run = json.loads(fetch(f'actions/runs/{current_run}'))
        if not (run['id'] == current_run and run['head_sha'] == sha
                and run['status'] == 'in_progress' and run['conclusion'] is None):
            raise ValueError('Expected the calling Windows build')
    else:
        runs = json.loads(fetch(f'actions/workflows/{WORKFLOW}/runs?branch=main&status=success&per_page=20'))['workflow_runs']
        run = next((r for r in runs if r['event'] != 'workflow_dispatch'), None)
        if run is None:
            return
        if run['status'] != 'completed' or run['conclusion'] != 'success':
            raise ValueError('Expected a successful Windows build')
    if not (run['head_repository']['full_name'] == REPO and run['head_branch'] == 'main'
            and run['event'] in ('push', 'repository_dispatch')
            and run['path'] == f'.github/workflows/{WORKFLOW}' and re.fullmatch('[a-f0-9]{40}', run['head_sha'])):
        raise ValueError('Untrusted Windows build')
    artifacts = json.loads(fetch(f"actions/runs/{int(run['id'])}/artifacts"))['artifacts']
    candidates = [item for item in artifacts if item['name'] == NAME]
    if len(candidates) > 1:
        raise ValueError('Ambiguous beta archive')
    if not candidates or candidates[0]['expired'] is not False:
        if current_run is not None:
            raise ValueError('Missing or expired beta archive for the calling Windows build')
        return  # No eligible build yet, or retention expired. Do not block the catalog.
    asset, = candidates
    if not 0 < asset['size_in_bytes'] <= MAX_BYTES:
        raise ValueError('Invalid archive size')
    data = fetch(f"actions/artifacts/{int(asset['id'])}/zip")
    if len(data) != asset['size_in_bytes'] or 'sha256:' + hashlib.sha256(data).hexdigest() != asset['digest']:
        raise ValueError('Actions archive verification failed')
    folder.mkdir(parents=True, exist_ok=True)
    (folder / f"{int(asset['id'])}.zip").write_bytes(data)
    print(f"Mirrored {run['head_sha']} as {asset['id']}.zip ({asset['digest']})")


if __name__ == '__main__':
    if os.environ.get('SML_PUBLISH_BETA') == 'true':
        mirror(Path('site/updates'), current_run=int(os.environ['GITHUB_RUN_ID']), sha=os.environ['GITHUB_SHA'])
    else:
        mirror(Path('site/updates'))
