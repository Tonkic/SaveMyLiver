import hashlib
import importlib.util
import json
from pathlib import Path
from unittest.mock import MagicMock

import pytest

ROOT = Path(__file__).resolve().parents[1]


def load(name):
    spec = importlib.util.spec_from_file_location(name, ROOT / 'tools/release' / (name + '.py'))
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


pub = load('domestic_publish')
cloud = load('lanzou_browser')


def test_release_plan_reads_github_json_as_utf8_on_windows(monkeypatch):
    import subprocess
    import sys

    gate = load('release_plan')
    check_output = subprocess.check_output

    def windows_output(*args, **kwargs):
        if kwargs.get('text') and not kwargs.get('encoding'):
            kwargs['encoding'] = 'cp1252'
        return check_output(*args, **kwargs)

    monkeypatch.setattr(subprocess, 'check_output', windows_output)
    payload = {'head_commit': {'message': '保持错误结果拦截'}}
    data = json.dumps(payload, ensure_ascii=False).encode('utf-8')
    # Simulate the UTF-8 JSON emitted by gh api, regardless of the runner's locale.
    result = gate.run(sys.executable, '-I', '-c', f'import sys; sys.stdout.buffer.write({data!r})')
    assert json.loads(result) == payload


def test_mirror_links_and_release_plan():
    pub.check_readme(ROOT)
    plan = json.loads((ROOT / '.github/domestic-release.json').read_bytes())
    tags = (ROOT / '.github/gitee-release-tags.txt').read_text().splitlines()
    load('release_plan').validate(plan, tags, json.loads((ROOT / 'releases/windows-x64.json').read_bytes())['releases'])
    rows = json.loads((ROOT / 'releases/windows-x64.json').read_bytes())['releases']
    assert any(r['commit'] == plan['commit'] and r['version'] == plan['version'] for r in rows)


@pytest.fixture
def package(tmp_path):
    path = tmp_path / 'SaveMyLiver.zip'
    path.write_bytes(b'fixture')
    row = {'commit': 'a' * 40, 'version': 'v1.2.3-preview.1', 'channel': 'preview',
           'offline_package': {'filename': path.name, 'size': 7, 'sha256': hashlib.sha256(b'fixture').hexdigest()}}
    return row, path


def test_wrong_tag_blocks_writes(monkeypatch, package):
    monkeypatch.setattr(pub, 'remote_tag', lambda row: 'b' * 40)
    monkeypatch.setattr(pub, 'gitee', lambda *_: pytest.fail('Unexpected API request'))
    with pytest.raises(ValueError, match='different commit'):
        pub.publish_gitee(*package, write=True)


def test_create_retry_and_anonymous_readback(monkeypatch, package):
    row, path = package
    release = dict(id=18, tag_name=row['version'], prerelease=True, assets=[])
    api = MagicMock(side_effect=[None, release, {}, {**release, 'assets': [{'name': path.name}]}])
    monkeypatch.setattr(pub, 'remote_tag', lambda row: row['commit'])
    monkeypatch.setattr(pub, 'gitee', api)
    monkeypatch.setattr(pub, 'verify_public', lambda row: 'checked')
    for _ in range(2):
        assert pub.publish_gitee(row, path, True) == {'offline': 'checked'}
    assert [c.args[0] for c in api.call_args_list][1:3] == ['/releases', '/releases/18/attach_files']
    assert api.call_count == 4


def test_gitee_upload_streams_one_fixed_length_request(monkeypatch, tmp_path, capsys):
    archive = tmp_path / 'offline.zip'
    original = b'x' * (2 * 1024 * 1024 + 1)
    archive.write_bytes(original)
    client = MagicMock()
    response = client.return_value.getresponse.return_value
    response.status = 201
    response.read.return_value = b'{}'
    monkeypatch.setenv('GITEE_TOKEN', 'fixture-only')
    monkeypatch.setattr(pub.http.client, 'HTTPSConnection', client)

    def receive(method, url, data, headers):
        assert method == 'POST' and 'fixture-only' not in url and not isinstance(data, bytes)
        chunks = list(data)
        assert all(len(chunk) <= 1024 * 1024 for chunk in chunks)
        body = b''.join(chunks)
        assert len(body) == int(headers['Content-Length']) and 'Transfer-Encoding' not in headers
        assert body.count(original) == 1 and body.count(b'fixture-only') == 1

    client.return_value.request.side_effect = receive
    assert pub.gitee('/releases/18/attach_files', fields={}, archive=archive) == {}
    client.return_value.request.assert_called_once()
    log = capsys.readouterr().err
    assert 'fixture-only' not in log and 'access_token' not in log
    assert 'connected' in log and f'bytes={len(original)}' in log
    assert 'waiting' in log and 'http=201' in log


def test_gitee_slow_upload_stops_before_sending_whole_file(monkeypatch, tmp_path, capsys):
    archive = tmp_path / 'offline.zip'
    archive.write_bytes(b'x' * 1024 * 1024)
    client = MagicMock()
    monkeypatch.setattr(pub.http.client, 'HTTPSConnection', client)
    monkeypatch.setenv('GITEE_TOKEN', 'never-log-this')
    clock = [0]
    monkeypatch.setattr(pub, 'time', MagicMock(monotonic=lambda: clock[0]))

    def slow(method, url, data, headers):
        next(data)  # multipart prefix
        next(data)  # first ZIP block
        clock[0] += 3600
        next(data)

    client.return_value.request.side_effect = slow
    with pytest.raises(TimeoutError):
        pub.gitee('/releases/18/attach_files', fields={}, archive=archive)
    client.return_value.close.assert_called_once()
    client.return_value.getresponse.assert_not_called()
    log = capsys.readouterr().err
    assert 'never-log-this' not in log and 'bytes=262144' in log and 'timeout' in log


@pytest.mark.parametrize('visible', [False, True])
def test_uncertain_upload_is_reconciled_without_second_post(monkeypatch, package, visible):
    row, path = package
    release = dict(id=18, tag_name=row['version'], prerelease=True, assets=[])
    known = {**release, 'assets': [{'name': path.name}]} if visible else release
    api = MagicMock(side_effect=[release, TimeoutError(), known])
    monkeypatch.setattr(pub, 'remote_tag', lambda row: row['commit'])
    monkeypatch.setattr(pub, 'gitee', api)
    monkeypatch.setattr(pub, 'verify_public', lambda row: 'checked')
    if visible:
        assert pub.publish_gitee(row, path, True) == {'offline': 'checked'}
    else:
        with pytest.raises(ValueError, match='not confirmed'):
            pub.publish_gitee(row, path, True)
    assert [c.args[0] for c in api.call_args_list] == [
        '/releases/tags/' + row['version'], '/releases/18/attach_files', '/releases/tags/' + row['version']]


@pytest.mark.parametrize('dest,body,ok', [
    ('https://foruda.gitee.com/attach_file/12/savemyliver.zip?temporary=1', b'fixture', True),
    ('https://foruda.gitee.com/attach_file/12/SaveMyLiver.zip', b'incorrect', False),
    ('https://foruda.gitee.com/attach_file/12/SaveMyLiver.zip', b'wrong!!', False),
    ('https://other.invalid/attach_file/12/SaveMyLiver.zip', b'fixture', False),
])
def test_cdn_check(monkeypatch, package, dest, body, ok, capsys):
    row, _ = package
    conn = MagicMock()
    redirect, response = MagicMock(status=302), MagicMock(status=200)
    redirect.getheader.return_value = dest
    response.read.side_effect = [body, b'']
    conn.return_value.getresponse.side_effect = [redirect, response]
    monkeypatch.setattr(pub.http.client, 'HTTPSConnection', conn)
    if ok:
        assert pub.verify_public(row).startswith(pub.BASE)
    else:
        with pytest.raises(ValueError):
            pub.verify_public(row)
    assert all(len(c.args) == 2 for c in conn.return_value.request.call_args_list)
    log = capsys.readouterr().err
    assert 'temporary' not in log and 'foruda' not in log
    if ok:
        assert 'verified' in log and 'bytes=7' in log


def test_project_share_only():
    url = 'https://savemyliver.lanzoul.com/example'
    assert cloud.share_url(url) == url
    for value in (url + '?foo', url + '\npassword: test', url.replace('savemyliver', 'other')):
        with pytest.raises(ValueError):
            cloud.share_url(value)


def test_local_candidate_rejects_change(tmp_path):
    from zipfile import ZipFile
    commit = 'a' * 40
    version = 'v1.0.0'
    path = tmp_path / 'SaveMyLiver-1.0.0-aaaaaaaaaaaa-windows-x64.zip'
    with ZipFile(path, 'w') as z:
        z.writestr('bundle-manifest.json', json.dumps({
            'source_revision': commit, 'platform': 'windows-x64',
            'schema_version': 1, 'product': 'SaveMyLiver', 'version': '1.0.0',
        }))
        z.writestr('runtime/python.exe', b'fixture')
        z.writestr('savemyliver-hud.exe', b'fixture')
    script = tmp_path / 'Install-SaveMyLiver.ps1'
    script.write_bytes(b'fixture')
    package = load('build_windows_offline').build(path, script, version, commit, tmp_path / 'stage')
    assert pub.candidate(package.parent, version, commit)[1] == package
    package.write_bytes(b'broken')
    with pytest.raises(ValueError):
        pub.candidate(package.parent, version, commit)


def test_project_browser_fixture(tmp_path):
    api = pytest.importorskip('playwright.sync_api')
    with api.sync_playwright() as engine:
        if not Path(engine.chromium.executable_path).exists():
            pytest.skip('maintainer browser not installed')
        browser = engine.chromium.launch()
        try:
            page = browser.new_page()
            page.set_default_timeout(3000)
            html = """<meta charset="utf-8"><div id="filemore"><span class="btn" onclick="this.parentNode.hidden=true">显示更多文件</span></div>
            <a class="diskdao3">上传文件</a><div id="filePicker"><input type="file"></div>
            <button onclick="document.querySelector('.f_name_title').textContent=document.querySelector('input').files[0].name">开始上传</button>
            <span class="f_name_title" onclick="document.querySelector('#f_sha1').innerText='https://savemyliver.lanzoul.com/demo'"></span>
            <div id="f_sha1"></div>"""
            def respond(route):
                if route.request.url == cloud.HOME:
                    # A stable element ID does not guarantee a matching Playwright frame name.
                    body = '<iframe id="mainframe" name="pending" src="/files"></iframe>'
                else:
                    body = html.replace('</span>\n            <div', 'TEST.ZIP</span>\n            <div')
                route.fulfill(content_type='text/html', body=body)

            page.route('**/*', respond)
            page.set_content(html)
            path = tmp_path / 'test.zip'
            path.write_bytes(b'fixture')
            assert cloud.upload(page.main_frame, path)['requires_manual_readback']
            frame = cloud.manager(page)
            frame.locator('input').evaluate('(x) => x.remove()')
            assert cloud.upload(frame, path)['page'].endswith('/demo')
        finally:
            browser.close()


def test_hosted_cookies_and_protected_share(monkeypatch):
    import os
    monkeypatch.setenv('SML_LANZOU_YLOGIN', 'test')
    monkeypatch.setenv('SML_LANZOU_PHPDISK_INFO', 'encoded%2Ftest')
    cookies = cloud.take_cookies()
    assert all(c['url'] == cloud.ORIGIN and c['secure'] and c['httpOnly'] for c in cookies)
    assert not any('SML_LANZOU_' + c['name'].upper() in os.environ for c in cookies)
    with pytest.raises(ValueError):
        cloud.take_cookies()
    url = 'https://savemyliver.lanzoul.com/test'
    assert cloud.share_url('分享链接：' + url) == url
    with pytest.raises(ValueError, match='access code'):
        cloud.share_url(url + '\n提取码：test')


def test_plan_promotes_only_exact_main_builds():
    gate = load('release_plan')
    plan = dict(version='v1.2.3', commit='a' * 40, sha256='b' * 64, run_id=123)
    row = dict(version=plan['version'], commit=plan['commit'], channel='stable')
    assert gate.validate(plan, [], [row]) == row
    for tag in ('v*', 'v01.2.3', 'v1.2.3-preview.1', 'v1.2.3-beta.1'):
        with pytest.raises(ValueError):
            gate.validate(dict(plan, version=tag), [], [dict(row, version=tag)])
    info = dict(id=123, head_repository={'full_name': gate.REPO}, head_branch='main', head_sha=plan['commit'],
                path='.github/workflows/windows-product.yml', event='workflow_dispatch', status='completed', conclusion='success')
    gate.check_run(info, plan)
    for bad in (dict(event='pull_request'), dict(head_sha='c' * 40), dict(conclusion='failure'), dict(head_branch='fork')):
        with pytest.raises(ValueError):
            gate.check_run({**info, **bad}, plan)


@pytest.mark.parametrize('exists,create', [(False, True), (True, True), (True, False), (False, False)])
def test_github_promotion_is_idempotent(tmp_path, monkeypatch, exists, create):
    import sys
    from zipfile import ZipFile

    gate = load('release_plan')
    monkeypatch.setitem(sys.modules, 'domestic_publish', pub)
    monkeypatch.setattr(gate, 'ROOT', tmp_path)
    commit = 'a' * 40
    bundle = tmp_path / 'SaveMyLiver-1.0.0-aaaaaaaaaaaa-windows-x64.zip'
    with ZipFile(bundle, 'w') as z:
        z.writestr('bundle-manifest.json', json.dumps({
            'source_revision': commit, 'platform': 'windows-x64',
            'schema_version': 1, 'product': 'SaveMyLiver', 'version': '1.0.0',
        }))
        z.writestr('runtime/python.exe', b'test')
        z.writestr('savemyliver-hud.exe', b'test')
    installer = tmp_path / 'Install-SaveMyLiver.ps1'
    installer.write_bytes(b'test')
    stage = tmp_path / 'stage'
    load('build_windows_offline').build(bundle, installer, 'v1.0.0', commit, stage)
    row, _ = pub.candidate(stage, 'v1.0.0', commit)
    plan = dict(version='v1.0.0', commit=commit, sha256=row['offline_package']['sha256'], run_id=123)
    calls = []

    def fake(*args):
        calls.append(args)
        if args[1] == 'api':
            return json.dumps([[dict(tag_name='v1.0.0', draft=False, prerelease=False)]] if exists else [[]])
        if args[2] == 'download':
            name = args[5]
            source = stage / name if (stage / name).exists() else tmp_path / 'originals' / name
            (tmp_path / 'readback').mkdir(exist_ok=True)
            (tmp_path / 'readback' / name).write_bytes(source.read_bytes())

    monkeypatch.setattr(gate, 'run', fake)
    if not create and not exists:
        with pytest.raises(ValueError, match='Missing GitHub'):
            gate.github(plan, row, create=create)
    else:
        gate.github(plan, row, create=create)
        assert sum(c[2] == 'download' for c in calls) == 4
    assert sum(c[2] == 'create' for c in calls) == int(create and not exists)


def test_release_uses_ci_offline_bytes_and_pinned_legacy_compressor():
    workflow = (ROOT / '.github/workflows/domestic-release.yml').read_text(encoding='utf8')
    assert '--managed-python --python 3.14.4 python -I tools/release/build_windows_offline.py' in workflow
    gate = (ROOT / 'tools/release/release_plan.py').read_text(encoding='utf8')
    assert "'savemyliver-windows-x64-offline', '--dir', 'stage'" in gate


def test_owner_delivery_requires_exact_allowlisted_ci_plan():
    gate = load('release_plan')
    tag = 'v0.1.0-preview.2'
    plan = dict(version=tag, commit='a' * 40, sha256='b' * 64, run_id=42)
    row = dict(version=tag, commit=plan['commit'], channel='preview')
    assert gate.validate(plan, [tag], [row]) == row
    with pytest.raises(ValueError):
        gate.validate(plan, [], [row])
    gate.check_owner_plan(plan, tag, row['commit'])
    for version, sha in [('v0.1.0-preview.1', row['commit']), (tag, 'f' * 40), (None, None)]:
        with pytest.raises(ValueError):
            gate.check_owner_plan(plan, version, sha)
    with pytest.raises(ValueError):
        gate.check_owner_plan(row, tag, row['commit'])


def test_owner_delivery_follows_sync_not_probe():
    import yaml

    workflows = ROOT / '.github/workflows'
    data = yaml.load((workflows / 'gitee-mirror.yml').read_text(), Loader=yaml.BaseLoader)
    job = data['jobs']['distribute']
    assert job['needs'] == 'mirror' and job['environment'] == 'sml-gitee-release'
    assert all(check in job['if'] for check in ("inputs.mode == 'sync'", "needs.mirror.result == 'success'",
                                                "vars.SML_GITEE_RELEASE_ENABLED == 'true'", "refs/heads/main"))
    check, upload = job['steps'][-2:]
    assert 'GITEE_TOKEN' not in check['env'] and 'release_plan.py owner' in check['run']
    assert 'gitee_mirror.py select-release' in check['run']
    assert upload['env'] == {'GITEE_TOKEN': '${{ secrets.GITEE_TOKEN }}'}
    assert 'domestic_publish.py gitee' in upload['run']
    assert 'lanzou' not in str(job)
