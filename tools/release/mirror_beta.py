"""Copy the original Actions ZIP to Pages. Never extract or execute the artifact."""
import hashlib
import json
from pathlib import Path
import re
import subprocess

REPO = 'Tonkic/SaveMyLiver'
WORKFLOW = 'windows-product.yml'
NAME = 'sml-beta-windows-x64'
MAX_BYTES = 128 * 1024 * 1024


def get(path):
    return subprocess.check_output(['gh', 'api', f'repos/{REPO}/{path}'])


def mirror(folder, fetch=get):
    runs = json.loads(fetch(f'actions/workflows/{WORKFLOW}/runs?branch=main&status=success&per_page=20'))['workflow_runs']
    runs = [run for run in runs if run['event'] != 'workflow_dispatch']
    if not runs:
        return
    run = runs[0]
    if not (run['head_repository']['full_name'] == REPO and run['head_branch'] == 'main'
            and run['event'] in ('push', 'repository_dispatch') and run['status'] == 'completed' and run['conclusion'] == 'success'
            and run['path'] == f'.github/workflows/{WORKFLOW}' and re.fullmatch('[a-f0-9]{40}', run['head_sha'])):
        raise ValueError('Untrusted Windows build')
    artifacts = json.loads(fetch(f"actions/runs/{int(run['id'])}/artifacts"))['artifacts']
    candidates = [item for item in artifacts if item['name'] == NAME and item['expired'] is False]
    if not candidates:
        return  # No eligible build yet, or retention expired. Do not block the catalog.
    asset, = candidates
    if not 0 < asset['size_in_bytes'] <= MAX_BYTES:
        raise ValueError('Invalid archive size')
    data = fetch(f"actions/artifacts/{int(asset['id'])}/zip")
    if len(data) != asset['size_in_bytes'] or 'sha256:' + hashlib.sha256(data).hexdigest() != asset['digest']:
        raise ValueError('Actions archive verification failed')
    folder.mkdir(parents=True, exist_ok=True)
    (folder / f"{int(asset['id'])}.zip").write_bytes(data)


if __name__ == '__main__':
    mirror(Path('site/updates'))
