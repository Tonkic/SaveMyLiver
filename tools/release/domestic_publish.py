"""Maintainer-only delivery of one reviewed Windows CI archive. No repository writes."""
import argparse
import hashlib
import http.client
import json
import os
import re
import secrets
import subprocess
import sys
import time
from pathlib import Path
from urllib.parse import urlencode, urljoin, urlsplit
from zipfile import ZipFile

ROOT = Path(__file__).resolve().parents[2]
PROJECT = 'savemyliver/SaveMyLiver'
BASE = f'https://gitee.com/{PROJECT}'
API = f'/api/v5/repos/{PROJECT}'
LIMIT = 100_000_000
UPLOAD_SECONDS = 30 * 60


def progress(phase, started, size=0, status=None):
    # Do not log request bodies, authenticated URLs, response text or redirect destinations.
    elapsed = time.monotonic() - started
    http = '' if status is None else f' http={status}'
    print(f'Gitee {phase} elapsed={elapsed:.1f}s bytes={size} '
          f'KiB/s={size / 1024 / max(elapsed, 0.001):.1f}{http}', file=sys.stderr, flush=True)


def require(ok, message):
    if not ok:
        raise ValueError(message)


def check_readme(root):
    text = (root / 'README.md').read_text(encoding='utf8')
    require(BASE + '/releases' in text and '(INSTALL.md)' in text, 'Missing domestic install links')
    require(not re.search(r'https://(?:raw\.)?github(?:usercontent)?\.com/tonkic/savemyliver/', text, re.I),
            'Use relative project links or official Gitee links in README')


def verify_file(path, asset):
    require(path.name == asset['filename'] and path.is_file() and not path.is_symlink()
            and 0 < path.stat().st_size == asset['size'] <= LIMIT, 'Invalid package name or size')
    with path.open('rb') as source:
        require(hashlib.file_digest(source, 'sha256').hexdigest() == asset['sha256'], 'ZIP SHA-256 mismatch')


def candidate(folder, version, commit):
    require(re.fullmatch(r'v\d+\.\d+\.\d+(?:-preview\.[1-9]\d*)?', version, re.ASCII)
            and re.fullmatch('[0-9a-f]{40}', commit), 'Invalid version or commit')
    row, = json.loads((folder / 'windows-x64.candidate.json').read_bytes())['releases']
    require(row['version'] == version and row['commit'] == commit and
            row['channel'] == ('preview' if '-preview.' in version else 'stable'), 'Wrong release identity')
    asset = row['offline_package']
    name = f'SaveMyLiver-{version}-offline-x64.zip'
    path = folder / name
    verify_file(path, asset)
    require((folder / (name + '.sha256')).read_text().split() == [asset['sha256'], name], 'Wrong checksum file')
    base_ver = version[1:].split("-")[0]
    layouts = (
        ('SaveMyLiver-Setup.exe', f'SaveMyLiver-{base_ver}-{commit[:12]}-windows-x64-portable.zip'),
        ('Install-SaveMyLiver.ps1', f'SaveMyLiver-{base_ver}-{commit[:12]}-windows-x64.zip'),
    )
    with ZipFile(path) as z:
        members = sorted(z.namelist())
        expected = None
        for pair in layouts:
            if members == sorted([*pair, 'INSTALL.zh-CN.txt', 'SHA256SUMS.txt']):
                expected = pair
                break
        require(expected is not None, 'Unexpected members')
        expected_sums = {}
        for key, member in zip(('installer', 'bundle'), expected, strict=True):
            item = row[key]
            require(item['filename'] == member and 0 < z.getinfo(member).file_size == item['size'] <= LIMIT,
                    'Invalid inner asset')
            with z.open(member) as stream:
                require(hashlib.file_digest(stream, 'sha256').hexdigest() == item['sha256'], 'Inner hash mismatch')
            expected_sums[member] = item['sha256']
        checksum_lines = [line.strip() for line in z.read('SHA256SUMS.txt').decode('utf-8').splitlines() if line.strip()]
        parsed_sums = {}
        for line in checksum_lines:
            parts = line.split()
            require(len(parts) == 2 and parts[1] not in parsed_sums, 'Invalid SHA256SUMS.txt')
            parsed_sums[parts[1]] = parts[0].lower()
        require(parsed_sums == expected_sums, 'SHA256SUMS.txt mismatch')
    return row, path


def gitee(path, *, fields=None, archive=None, missing=False):
    # No redirects or secrets in URLs. Only POST carries an access token.
    started = time.monotonic()
    phase = 'upload' if archive is not None else ('create' if fields is not None else 'lookup')
    sent = 0
    conn = http.client.HTTPSConnection('gitee.com', timeout=90)
    headers = {'Accept': 'application/json'}
    data = None
    if fields is not None:
        require(bool(os.getenv('GITEE_TOKEN')), 'Missing Gitee release authorization')
        form = dict(fields, access_token=os.environ['GITEE_TOKEN'])
        if archive is None:
            data = urlencode(form).encode()
            headers['Content-Type'] = 'application/x-www-form-urlencoded'
        else:
            boundary = secrets.token_hex(24)
            headers['Content-Type'] = 'multipart/form-data; boundary=' + boundary
            ctype = 'application/zip' if archive.suffix.lower() == '.zip' else 'application/octet-stream'
            prefix = (f'--{boundary}\r\nContent-Disposition: form-data; name="access_token"\r\n\r\n'
                      f'{form["access_token"]}\r\n--{boundary}\r\nContent-Disposition: form-data; name="file"; '
                      f'filename="{archive.name}"\r\nContent-Type: {ctype}\r\n\r\n').encode()
            suffix = f'\r\n--{boundary}--\r\n'.encode()
            headers['Content-Length'] = str(len(prefix) + archive.stat().st_size + len(suffix))

            # One multipart POST, but bound each socket write instead of timing the entire ZIP.
            def multipart():
                nonlocal sent
                last = time.monotonic()
                yield prefix
                with archive.open('rb') as stream:
                    while chunk := stream.read(256 * 1024):
                        yield chunk
                        sent += len(chunk)
                        now = time.monotonic()
                        if now - started >= UPLOAD_SECONDS:
                            raise TimeoutError('Upload budget exhausted')
                        if now - last >= 30:
                            progress('sending', started, sent)
                            last = now
                yield suffix

            data = multipart()
    try:
        progress(phase + ' connecting', started)
        conn.connect()
        progress(phase + ' connected', started)
        conn.request('GET' if data is None else 'POST', API + path, data, headers)
        progress(phase + ' waiting', started, sent)
        reply = conn.getresponse()
        progress(phase + ' response', started, sent, reply.status)
        if missing and reply.status == 404:
            return None
        require(reply.status in (200, 201), f'Gitee API HTTP {reply.status}; inspect permissions or quota')
        return json.loads(reply.read(2_000_000))
    except TimeoutError:
        progress(phase + ' timeout', started, sent)
        raise
    finally:
        conn.close()


def verify_public_asset(tag, asset):
    started = last = time.monotonic()
    progress('anonymous download', started)
    name = asset['filename']
    start = f'{BASE}/releases/download/{tag}/{name}'
    url = start
    for _ in range(5):
        u = urlsplit(url)
        canonical = u.netloc == 'gitee.com' and not u.query and (
            url == start or re.fullmatch(f'/{PROJECT}/attach_files/[0-9]+/download/' + re.escape(name), u.path))
        cdn = u.netloc == 'foruda.gitee.com' and re.fullmatch(r'/attach_file/[0-9]+/[^/]+', u.path) and (
            u.path.split('/')[-1] in (name, name.lower()))
        require(u.scheme == 'https' and not u.fragment and (canonical or cdn), 'Unexpected public redirect')
        conn = http.client.HTTPSConnection(u.netloc, timeout=90)
        try:
            conn.request('GET', u.path + ('?' + u.query if u.query else ''))
            reply = conn.getresponse()
            progress('anonymous response', started, status=reply.status)
            if reply.status in (301, 302, 303, 307, 308):
                url = urljoin(url, reply.getheader('Location'))
                continue
            require(reply.status == 200, f'Anonymous download HTTP {reply.status}')
            size, digest = 0, hashlib.sha256()
            while chunk := reply.read(262144):
                size += len(chunk)
                require(size <= asset['size'], 'Oversize public response')
                digest.update(chunk)
                if time.monotonic() - last >= 30:
                    progress('downloading', started, size)
                    last = now if (now := time.monotonic()) else last
            require(size == asset['size'] and digest.hexdigest() == asset['sha256'], 'Public download mismatch')
            progress('verified', started, size)
            return start
        finally:
            conn.close()
    raise ValueError('Too many redirects')


def verify_public(row):
    return verify_public_asset(row['version'], row['offline_package'])


def remote_tag(row):
    ref = 'refs/tags/' + row['version']
    out = subprocess.check_output(['git', 'ls-remote', BASE + '.git', ref, ref + '^{}'],
                                  text=True, timeout=35, env={**os.environ, 'GIT_TERMINAL_PROMPT': '0'})
    refs = {key: sha for sha, key in (line.split() for line in out.splitlines())}
    return refs.get(ref + '^{}', refs.get(ref))


def check_tag(row):
    for _ in range(13 if os.getenv('GITHUB_ACTIONS') == 'true' else 1):
        sha = remote_tag(row)
        if sha is not None:
            require(sha == row['commit'], 'Gitee tag points to a different commit')
            return
        if os.getenv('GITHUB_ACTIONS') == 'true':
            time.sleep(10)
    raise ValueError('Mirror the exact reviewed tag first')


def publish_gitee(row, path, write=False):
    verify_file(path, row['offline_package'])
    check_tag(row)
    tag = row['version']
    asset = row['offline_package']
    release = gitee('/releases/tags/' + tag, missing=True)
    if release is None:
        require(write, 'Release not present')
        release = gitee('/releases', fields={
            'tag_name': tag, 'target_commitish': row['commit'], 'name': 'SaveMyLiver Windows x64 ' + tag,
            'prerelease': str(row['channel'] == 'preview').lower(),
            'body': f"Windows x64 离线包：{asset['filename']} ({asset['size']} bytes)\n\n"
                    f"SHA-256: `{asset['sha256']}`\n\n核验后解压一次，运行 `SaveMyLiver-Setup.exe` 或阅读 `INSTALL.zh-CN.txt`。"
                    f"[国内安装指南]({BASE}/blob/main/INSTALL.md)；预览版不代表实机验收。"})
    ident = release['id']
    require(type(ident) is int and ident > 0 and release['tag_name'] == tag
            and release['prerelease'] == (row['channel'] == 'preview'), 'Release identity mismatch')
    names = [a['name'].casefold() for a in release.get('assets', [])]
    require(names.count(path.name.casefold()) <= 1, 'Ambiguous Gitee attachments')
    if path.name.casefold() not in names:
        require(write, 'Attachment missing')
        verify_file(path, asset)
        try:
            gitee(f'/releases/{ident}/attach_files', fields={}, archive=path)
        except (TimeoutError, ConnectionError, http.client.IncompleteRead) as exc:
            print(f'Gitee {type(exc).__name__}; checking existing attachment only', file=sys.stderr, flush=True)
            # A lost reply is not proof of a failed upload. Never blindly repeat the POST.
            current = gitee('/releases/tags/' + tag)
            require(current.get('id') == ident and current.get('tag_name') == tag
                    and current.get('prerelease') is release['prerelease']
                    and sum(a['name'].casefold() == path.name.casefold() for a in current.get('assets', [])) == 1,
                    'Gitee attachment upload not confirmed; inspect the release before retrying')
    # Never replace an existing file. A failed readback cannot produce a catalog entry.
    check_tag(row)
    return {'offline': verify_public(row)}


def publish_gitee_assets(plan, folder, write=False):
    tag = plan['version']
    commit = plan['commit']
    preview = plan.get('channel', 'preview' if '-preview.' in tag else 'stable') == 'preview'
    assets = plan['assets']
    require(isinstance(assets, list) and len(assets) >= 1, 'Missing release assets')
    for asset in assets:
        verify_file(folder / asset['filename'], asset)
    check_tag({'version': tag, 'commit': commit})

    sums = '\n'.join(f"{a['sha256']}  {a['filename']}" for a in assets)
    release = gitee('/releases/tags/' + tag, missing=True)
    if release is None:
        require(write, 'Release not present')
        body = (
            f"SaveMyLiver {tag} (Windows x64 Rust)\n\n"
            f"### 下载说明（二选一）\n"
            f"- `SaveMyLiver-Setup.exe`：Windows x64 一键安装程序，支持升级回滚与可选 Yomori 导入。\n"
            f"- `SaveMyLiver-windows-x64-portable.zip`：免安装绿色便携版，解压即用。\n\n"
            f"### SHA-256 校验值\n"
            f"```text\n{sums}\n```\n\n"
            f"[安装指南]({BASE}/blob/main/INSTALL.md)"
        )
        release = gitee('/releases', fields={
            'tag_name': tag,
            'target_commitish': commit,
            'name': 'SaveMyLiver ' + tag,
            'prerelease': str(preview).lower(),
            'body': body,
        })
    ident = release['id']
    require(type(ident) is int and ident > 0 and release['tag_name'] == tag
            and release['prerelease'] == preview, 'Release identity mismatch')

    existing = [a['name'].casefold() for a in release.get('assets', [])]
    results = {}
    for asset in assets:
        path = folder / asset['filename']
        require(existing.count(path.name.casefold()) <= 1, 'Ambiguous Gitee attachments')
        if path.name.casefold() not in existing:
            require(write, 'Attachment missing')
            verify_file(path, asset)
            try:
                gitee(f'/releases/{ident}/attach_files', fields={}, archive=path)
            except (TimeoutError, ConnectionError, http.client.IncompleteRead) as exc:
                print(f'Gitee {type(exc).__name__}; checking existing attachment only', file=sys.stderr, flush=True)
                current = gitee('/releases/tags/' + tag)
                require(current.get('id') == ident and current.get('tag_name') == tag
                        and current.get('prerelease') is release['prerelease']
                        and sum(a['name'].casefold() == path.name.casefold() for a in current.get('assets', [])) == 1,
                        'Gitee attachment upload not confirmed; inspect the release before retrying')
            existing.append(path.name.casefold())
        results[asset['filename']] = verify_public_asset(tag, asset)
    check_tag({'version': tag, 'commit': commit})
    return results


def main():
    p = argparse.ArgumentParser()
    p.add_argument('mode', choices=['check-links', 'dry-run', 'gitee', 'verify', 'lanzou', 'login'])
    p.add_argument('--folder', type=Path, default=Path('stage'))
    p.add_argument('--plan', type=Path, default=ROOT / '.github/domestic-release.json')
    p.add_argument('--version')
    p.add_argument('--commit')
    args = p.parse_args()
    if args.mode == 'check-links':
        check_readme(ROOT)
        return
    if args.mode in ('login', 'lanzou'):
        sys.path.insert(0, str(Path(__file__).resolve().parent))
    if args.mode == 'login':
        from lanzou_browser import login
        login()
        return
    if args.mode == 'dry-run' and args.version and args.commit:
        row, _ = candidate(args.folder, args.version, args.commit)
        print(json.dumps(row['offline_package']))
        return
    plan = json.loads(args.plan.read_bytes())
    if 'assets' in plan:
        if args.mode == 'dry-run':
            for asset in plan['assets']:
                verify_file(args.folder / asset['filename'], asset)
            print(json.dumps(plan['assets']))
            return
        require(args.mode in ('gitee', 'verify'), 'Direct asset plan only supports gitee/verify/dry-run')
        result = publish_gitee_assets(plan, args.folder, args.mode == 'gitee')
        report = {
            'version': plan['version'],
            'commit': plan['commit'],
            'assets': plan['assets'],
            'result': result,
            'anonymous_verified': True,
        }
        Path('delivery.json').write_text(json.dumps(report, indent=2) + '\n', encoding='utf8')
        print(json.dumps(report))
        return
    row, path = candidate(args.folder, args.version or plan['version'], args.commit or plan['commit'])
    require((row['version'], row['commit'], row['offline_package']['sha256']) ==
            (plan['version'], plan['commit'], plan['sha256']), 'Unapproved release candidate')
    if args.mode == 'dry-run':
        print(json.dumps(row['offline_package']))
        return
    if args.mode == 'lanzou':
        from lanzou_browser import publish
        result = publish(path, row['offline_package'])
    else:
        result = publish_gitee(row, path, args.mode == 'gitee')
    report = {'version': row['version'], 'commit': row['commit'], 'offline_package': row['offline_package'],
              'result': result, 'anonymous_verified': args.mode != 'lanzou'}
    Path('delivery.json').write_text(json.dumps(report, indent=2) + '\n', encoding='utf8')
    print(json.dumps(report))


if __name__ == '__main__':
    try:
        main()
    except Exception as exc:
        print('Delivery stopped:', str(exc) if type(exc) is ValueError else type(exc).__name__, file=sys.stderr)
        sys.exit(1)
