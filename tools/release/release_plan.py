"""Gate stable promotion on a reviewed main plan, an exact tag and a successful Windows run."""
import hashlib
import json
import os
import re
import subprocess
import sys
from pathlib import Path
from zipfile import ZipFile

ROOT = Path(__file__).resolve().parents[2]
REPO = 'Tonkic/SaveMyLiver'
TAGS = ROOT / '.github/gitee-release-tags.txt'
STABLE_TAG = re.compile(r'v(?:0|[1-9][0-9]{0,5})(?:\.(?:0|[1-9][0-9]{0,5})){2}')
PREVIEW_TAG = re.compile(r'v(?:0|[1-9][0-9]{0,5})(?:\.(?:0|[1-9][0-9]{0,5})){2}-preview\.[1-9][0-9]{0,5}')
DIRECT_ASSETS = ('SaveMyLiver-Setup.exe', 'SaveMyLiver-windows-x64-portable.zip')
SHA256_LINE = re.compile(r'([0-9a-fA-F]{64})\s+\*?([^\s`]+)')


def require(condition, message):
    if not condition:
        raise ValueError(message)


def run(*args):
    return subprocess.check_output(args, encoding='utf-8', cwd=ROOT).strip()


def validate(plan, tags, rows):
    tag, commit = plan['version'], plan['commit']
    stable = bool(STABLE_TAG.fullmatch(tag))
    require(stable or (tag in tags and bool(PREVIEW_TAG.fullmatch(tag))),
            'Only stable versions or explicitly listed previews are allowed')
    require(re.fullmatch('[a-f0-9]{40}', commit) and re.fullmatch('[a-f0-9]{64}', plan['sha256']), 'Invalid digest')
    row, = [r for r in rows if r['version'] == tag]
    require(row['commit'] == commit and row['channel'] == ('stable' if stable else 'preview'), 'Catalog mismatch')
    if 'run_id' in plan:
        require(type(plan['run_id']) is int and plan['run_id'] > 0, 'Invalid promotion run')
    return row


def check_owner_plan(plan, tag, commit):
    require('run_id' in plan and (plan['version'], plan['commit']) == (tag, commit),
            'Published tag or commit does not match the reviewed Windows CI plan')


def check_run(info, plan):
    require(info['id'] == plan['run_id'] and info['head_repository']['full_name'] == REPO
            and info['head_branch'] == 'main' and info['head_sha'] == plan['commit']
            and info['path'] == '.github/workflows/windows-product.yml' and info['event'] == 'workflow_dispatch'
            and info['status'] == 'completed' and info['conclusion'] == 'success', 'Untrusted Windows build')


def check_draft_tag(tag, commit):
    require(STABLE_TAG.fullmatch(tag) or PREVIEW_TAG.fullmatch(tag), 'Invalid release tag format')
    require(re.fullmatch('[a-f0-9]{40}', commit), 'Invalid release commit')
    ref = f'refs/tags/{tag}'
    peeled = ref + '^{}'
    # Only a successful empty lookup means the draft can use a new tag.
    output = run('git', 'ls-remote', '--tags', f'https://github.com/{REPO}.git', ref, peeled)
    if not output:
        return
    refs = {}
    for line in output.splitlines():
        sha, name = line.split('\t')
        require(name in (ref, peeled) and name not in refs and re.fullmatch('[a-f0-9]{40}', sha),
                'Invalid remote tag response')
        refs[name] = sha
    require(ref in refs and refs.get(peeled, refs[ref]) == commit,
            'Existing GitHub tag does not match the Windows build commit')


def check_owner_release_metadata(release, tag):
    preview = '-preview.' in tag
    require(
        isinstance(release, dict)
        and release.get('tag_name') == tag
        and release.get('draft') is False
        and release.get('prerelease') is preview
        and isinstance(release.get('published_at'), str)
        and bool(release['published_at']),
        'GitHub Release must be published (non-draft) with matching release channel',
    )


def write_approved_plan(stage, *, version, commit, sha256, source, run_id=None):
    payload = {
        'version': version,
        'commit': commit,
        'sha256': sha256,
        'source': source,
    }
    if run_id is not None:
        payload['run_id'] = run_id
    (stage / 'approved-plan.json').write_text(json.dumps(payload, indent=2) + '\n', encoding='utf-8')


def github(plan, row, *, create):
    from domestic_publish import candidate, verify_file

    tag = plan['version']
    require('run_id' in plan, 'Only approved CI builds may create a release')
    preview = '-preview.' in tag
    require(not (preview and create), 'Only the owner can publish a preview on GitHub')
    staged, path = candidate(ROOT / 'stage', tag, plan['commit'])
    require(staged['offline_package']['sha256'] == plan['sha256'], 'Unexpected package')
    dest = ROOT / 'originals'
    dest.mkdir(exist_ok=True)
    files = []
    with ZipFile(path) as archive:
        for key in ('bundle', 'installer'):
            require(staged[key] == row[key], 'Unapproved original')
            target = Path(archive.extract(row[key]['filename'], dest))
            verify_file(target, row[key])
            files.append(str(target))
    files.extend([str(path), str(path) + '.sha256'])
    releases = json.loads(run('gh', 'api', '--paginate', '--slurp', f'repos/{REPO}/releases?per_page=100'))
    matches = [r for page in releases for r in page if r['tag_name'] == tag]
    if not matches:
        require(create, 'Missing GitHub release; single-channel retries are read-only on GitHub')
        run('gh', 'release', 'create', tag, '--verify-tag', '--title', 'SaveMyLiver ' + tag,
            '--notes', 'Windows x64 offline ZIP SHA-256: ' + plan['sha256'], *files)
    else:
        existing, = matches
        require(existing['draft'] is False and existing['prerelease'] is preview, 'Unexpected draft or release channel')
    for filename in files:
        local = Path(filename)
        run('gh', 'release', 'download', tag, '--pattern', local.name, '--dir', 'readback', '--clobber')
        require((ROOT / 'readback' / local.name).read_bytes() == local.read_bytes(), 'GitHub readback mismatch')


def parse_body_sha256(body):
    found = {}
    for digest, name in SHA256_LINE.findall(body or ''):
        found[name] = digest.lower()
    return found


def prepare_owner_github_release(tag, commit, stage):
    from domestic_publish import LIMIT, candidate

    require(bool(STABLE_TAG.fullmatch(tag) or PREVIEW_TAG.fullmatch(tag)),
            'Invalid release tag format')
    require(bool(re.fullmatch('[a-f0-9]{40}', commit)), 'Invalid release commit')
    require(run('git', 'rev-parse', f'refs/tags/{tag}^{{commit}}') == commit, 'Tag mismatch')
    run('git', 'merge-base', '--is-ancestor', commit, 'HEAD')

    release = json.loads(run('gh', 'api', f'repos/{REPO}/releases/tags/{tag}'))
    check_owner_release_metadata(release, tag)

    assets_by_name = {a['name']: a for a in release.get('assets', [])}
    stage.mkdir(parents=True, exist_ok=True)

    if all(name in assets_by_name for name in DIRECT_ASSETS):
        body_sums = parse_body_sha256(release.get('body', ''))
        approved_assets = []
        for name in DIRECT_ASSETS:
            run('gh', 'release', 'download', tag, '--pattern', name, '--dir', str(stage), '--clobber')
            path = stage / name
            require(path.is_file() and not path.is_symlink(), f'Missing downloaded asset {name}')
            size = path.stat().st_size
            require(0 < size <= LIMIT, f'Invalid asset size for {name}')
            with path.open('rb') as stream:
                sha = hashlib.file_digest(stream, 'sha256').hexdigest()
            gh_digest = assets_by_name[name].get('digest')
            if isinstance(gh_digest, str) and gh_digest.startswith('sha256:'):
                require(gh_digest[7:].lower() == sha, f'GitHub API digest mismatch for {name}')
            if name in body_sums:
                require(body_sums[name] == sha, f'Release notes SHA-256 mismatch for {name}')
            approved_assets.append({'filename': name, 'size': size, 'sha256': sha})
        payload = {
            'version': tag,
            'commit': commit,
            'channel': 'preview' if '-preview.' in tag else 'stable',
            'source': 'owner_github_release_direct',
            'assets': approved_assets,
        }
        (stage / 'approved-plan.json').write_text(json.dumps(payload, indent=2) + '\n', encoding='utf-8')
        return

    package_name = f'SaveMyLiver-{tag}-offline-x64.zip'
    required_assets = [package_name, package_name + '.sha256', 'windows-x64.candidate.json']
    missing = [name for name in required_assets if name not in assets_by_name]
    require(not missing, f"Owner GitHub Release missing expected assets: {', '.join(missing)}")

    for name in required_assets:
        run('gh', 'release', 'download', tag, '--pattern', name, '--dir', str(stage), '--clobber')

    staged, _ = candidate(stage, tag, commit)
    write_approved_plan(
        stage,
        version=tag,
        commit=commit,
        sha256=staged['offline_package']['sha256'],
        source='owner_github_release',
    )


def main(mode):
    if mode == 'check-draft':
        check_draft_tag(os.environ['RELEASE_TAG'], os.environ['RELEASE_COMMIT'])
        return
    if mode == 'owner':
        tag = os.environ.get('MIRROR_RELEASE_TAG', '')
        commit = os.environ.get('MIRROR_EVENT_COMMIT', '')
        plan_path = ROOT / '.github/domestic-release.json'
        plan = json.loads(plan_path.read_bytes()) if plan_path.is_file() else {}
        stage = ROOT / 'stage'
        if plan.get('version') == tag and plan.get('commit') == commit and 'run_id' in plan:
            tags = TAGS.read_text(encoding='utf8').splitlines()
            row = validate(plan, tags, json.loads((ROOT / 'releases/windows-x64.json').read_bytes())['releases'])
            check_owner_plan(plan, tag, commit)
            require(run('git', 'rev-parse', f'refs/tags/{tag}^{{commit}}') == plan['commit'], 'Tag mismatch')
            run('git', 'merge-base', '--is-ancestor', plan['commit'], 'HEAD')
            info = json.loads(run('gh', 'api', f"repos/{REPO}/actions/runs/{plan['run_id']}"))
            check_run(info, plan)
            from domestic_publish import candidate

            run('gh', 'run', 'download', str(plan['run_id']), '--name', 'savemyliver-windows-x64-offline', '--dir', 'stage')
            staged, package = candidate(stage, tag, plan['commit'])
            require({p.name for p in stage.iterdir()} == {package.name, package.name + '.sha256',
                                                         'windows-x64.candidate.json'}, 'Unexpected CI files')
            require(staged['offline_package']['sha256'] == plan['sha256'] and
                    all(staged[key] == row[key] for key in ('installer', 'bundle')), 'Unapproved CI package')
            require(staged['offline_package'] == row['offline_package'], 'Wrong offline package metadata')
            github(plan, row, create=False)
            write_approved_plan(
                stage,
                version=tag,
                commit=commit,
                sha256=plan['sha256'],
                source='reviewed_ci_plan',
                run_id=plan['run_id'],
            )
            return
        prepare_owner_github_release(tag, commit, stage)
        return

    plan = json.loads((ROOT / '.github/domestic-release.json').read_bytes())
    tags = TAGS.read_text(encoding='utf8').splitlines()
    row = validate(plan, tags, json.loads((ROOT / 'releases/windows-x64.json').read_bytes())['releases'])
    tag = plan['version']
    require(run('git', 'rev-parse', f'refs/tags/{tag}^{{commit}}') == plan['commit'], 'Tag mismatch')
    run('git', 'merge-base', '--is-ancestor', plan['commit'], 'HEAD')
    if mode == 'mirror':
        if tag not in tags:
            # Only the ephemeral runner copy is extended, never the source branch.
            with TAGS.open('a', encoding='utf8') as out:
                out.write('\n' + tag + '\n')
        return
    if 'run_id' in plan:
        info = json.loads(run('gh', 'api', f"repos/{REPO}/actions/runs/{plan['run_id']}"))
        check_run(info, plan)
    if mode in ('github', 'readback'):
        github(plan, row, create=mode == 'github')
    elif mode == 'prepare':
        if 'run_id' in plan:
            from domestic_publish import candidate

            run('gh', 'run', 'download', str(plan['run_id']), '--name', 'savemyliver-windows-x64-offline', '--dir', 'stage')
            stage = ROOT / 'stage'
            staged, package = candidate(stage, tag, plan['commit'])
            require({p.name for p in stage.iterdir()} == {package.name, package.name + '.sha256',
                                                         'windows-x64.candidate.json'}, 'Unexpected CI files')
            require(staged['offline_package']['sha256'] == plan['sha256'] and
                    all(staged[key] == row[key] for key in ('installer', 'bundle')), 'Unapproved CI package')
        else:
            run('gh', 'release', 'download', tag, '--pattern', row['bundle']['filename'],
                '--pattern', 'Install-SaveMyLiver.ps1', '--dir', 'originals')
    else:
        raise ValueError('Unknown mode')


if __name__ == '__main__':
    sys.path.insert(0, str(Path(__file__).resolve().parent))
    main(sys.argv[1])
