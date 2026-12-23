import importlib.util
import json
import os
import shutil
import subprocess
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.parse import urlsplit

import pytest
import yaml

spec = importlib.util.spec_from_file_location(
    "gitee_mirror", Path(__file__).resolve().parents[1] / "tools" / "gitee_mirror.py"
)
mirror = importlib.util.module_from_spec(spec)
spec.loader.exec_module(mirror)

pytestmark = pytest.mark.skipif(shutil.which("git") is None, reason="Git is required")


def git(*args):
    return subprocess.check_output(
        ["git", *args], text=True, stderr=subprocess.PIPE
    ).strip()


@pytest.fixture
def repositories(tmp_path, monkeypatch):
    source = tmp_path / "source"
    remote = str(tmp_path / "mirror.git")
    git("init", "-b", "main", str(source))
    git("init", "--bare", "-b", "main", remote)
    monkeypatch.chdir(source)
    git("config", "user.name", "Mirror test")
    git("config", "user.email", "mirror@example.invalid")
    git("commit", "--allow-empty", "-m", "common")
    first = git("rev-parse", "HEAD")
    git("push", remote, "HEAD:refs/heads/main")
    git("commit", "--allow-empty", "-m", "next")
    return remote, first


def test_dry_run_and_real_sync_only_approved_refs(repositories):
    remote, first = repositories
    head = git("rev-parse", "HEAD")
    git("tag", "-a", "v1.0.0", "-m", "release")
    git("tag", "v1.0.1")
    git("branch", "internal")
    dry = mirror.synchronize(os.environ, remote, ["v1.0.0"], dry_run=True)
    assert dry == {mirror.MAIN: first}
    synced = mirror.synchronize(os.environ, remote, ["v1.0.0"], dry_run=False)
    assert synced == {mirror.MAIN: head, "refs/tags/v1.0.0": git("rev-parse", "v1.0.0")}
    assert set(git("ls-remote", "--refs", remote).split()[1::2]) == set(synced)
    assert mirror.synchronize(os.environ, remote, ["v1.0.0"], dry_run=False) == synced


def test_gitee_large_push_to_fixed_length_smart_http(repositories, monkeypatch):
    """A real git-receive-pack behind a transport that requires Content-Length."""
    remote, first = repositories
    git("config", "--file", str(Path(remote) / "config"), "http.receivepack", "true")
    Path("asset.bin").write_bytes(os.urandom(3_700_000))
    git("add", "asset.bin")
    git("commit", "-m", "preview with restored assets")
    head = git("rev-parse", "HEAD")
    git("tag", "v1.0.0")
    posts = []

    class Endpoint(BaseHTTPRequestHandler):
        protocol_version = "HTTP/1.1"

        def log_message(self, *_):
            pass

        def run_backend(self, body):
            uri = urlsplit(self.path)
            env = {
                **os.environ,
                "GIT_PROJECT_ROOT": str(Path(remote).parent),
                "GIT_HTTP_EXPORT_ALL": "1",
                "PATH_INFO": uri.path,
                "QUERY_STRING": uri.query,
                "REQUEST_METHOD": self.command,
                "CONTENT_TYPE": self.headers.get("Content-Type", ""),
                "CONTENT_LENGTH": str(len(body)),
            }
            raw = subprocess.run(
                ["git", "http-backend"], input=body, env=env, capture_output=True, check=True,
            ).stdout
            headers, payload = raw.split(b"\r\n\r\n", 1)
            fields = [line.decode("ascii").split(": ", 1) for line in headers.splitlines()]
            status = next((int(value.split()[0]) for key, value in fields if key == "Status"), 200)
            self.send_response(status)
            for key, val in fields:
                if key.casefold() not in ("status", "content-length"):
                    self.send_header(key, val)
            self.send_header("Content-Length", str(len(payload)))
            self.end_headers()
            self.wfile.write(payload)

        def do_GET(self):
            self.run_backend(b"")

        def do_POST(self):
            chunked = self.headers.get("Transfer-Encoding") == "chunked"
            length = int(self.headers.get("Content-Length", "0"))
            posts.append((chunked, length))
            if chunked:
                self.send_error(411, "Content-Length required")
                return
            self.run_backend(self.rfile.read(length))

    env = {
        **os.environ, "GIT_CONFIG_NOSYSTEM": "1", "GIT_CONFIG_GLOBAL": os.devnull,
        "GIT_CONFIG_COUNT": "1", "GIT_CONFIG_KEY_0": "http.version", "GIT_CONFIG_VALUE_0": "HTTP/1.1",
        "GIT_TERMINAL_PROMPT": "0", "NO_PROXY": "127.0.0.1",
    }
    with ThreadingHTTPServer(("127.0.0.1", 0), Endpoint) as server:
        url = f"http://127.0.0.1:{server.server_port}/mirror.git"
        worker = threading.Thread(target=server.serve_forever, daemon=True)
        worker.start()
        try:
            # Stock policy still refuses big chunked writes. A real 411 must not move any ref.
            with pytest.raises(mirror.MirrorError, match="rejected the atomic push"):
                mirror.synchronize(env, url, ["v1.0.0"], dry_run=False)
            assert (True, 0) in posts
            assert git("ls-remote", remote, mirror.MAIN).split()[0] == first
            assert git("ls-remote", "--tags", remote) == ""

            # Exercise the configured production path with the exact same target and refs.
            posts.clear()
            monkeypatch.setattr(mirror, "MIRROR", url)
            assert mirror.synchronize(env, url, ["v1.0.0"], dry_run=False) == {
                mirror.MAIN: head, "refs/tags/v1.0.0": head,
            }
            assert len([size for chunked, size in posts if not chunked and size > 3_700_000]) == 1
            assert not any(chunked for chunked, _ in posts)
        finally:
            server.shutdown()
            worker.join()


def test_git_rejection_reports_exit_code_without_transport_output(monkeypatch):
    def fail(argv, **kwargs):
        assert kwargs["capture_output"] is True
        return subprocess.CompletedProcess(argv, 128, "stdout-private", "stderr-private")

    monkeypatch.setattr(mirror.subprocess, "run", fail)
    with pytest.raises(mirror.MirrorError, match="rejected.*Git exit 128") as caught:
        mirror.git({}, ["push"], "Git rejected the atomic push", operation="Gitee atomic push")
    assert not isinstance(caught.value, mirror.GitTimeout)
    assert "private" not in str(caught.value)


@pytest.mark.parametrize("committed_before_timeout", [True, False])
def test_timed_out_atomic_push_reads_exact_refs_without_resending(
    repositories, monkeypatch, capsys, committed_before_timeout,
):
    remote, first = repositories
    head = git("rev-parse", "HEAD")
    git("tag", "v1.0.0")
    original = subprocess.run
    attempts = []

    def run(argv, **kwargs):
        if "push" not in argv:
            return original(argv, **kwargs)
        assert "--atomic" in argv and "--force" not in argv
        assert kwargs["timeout"] == mirror.PUSH_SECONDS
        attempts.append(argv)
        if committed_before_timeout:
            assert original(argv, **kwargs).returncode == 0
        raise subprocess.TimeoutExpired(
            argv, kwargs["timeout"], output="NEVER-LOG-FIXTURE", stderr="NEVER-LOG-FIXTURE",
        )

    monkeypatch.setattr(mirror.subprocess, "run", run)
    if committed_before_timeout:
        assert mirror.synchronize(os.environ, remote, ["v1.0.0"], dry_run=False) == {
            mirror.MAIN: head, "refs/tags/v1.0.0": head,
        }
        assert "exact approved refs were verified" in capsys.readouterr().out
    else:
        with pytest.raises(mirror.GitTimeout, match="timed out.*refs did not match.*no retry") as caught:
            mirror.synchronize(os.environ, remote, ["v1.0.0"], dry_run=False)
        assert "NEVER-LOG-FIXTURE" not in str(caught.value)
        assert git("ls-remote", remote, mirror.MAIN).split()[0] == first
        assert git("ls-remote", "--tags", remote) == ""
    assert len(attempts) == 1


def test_divergent_main_is_preserved(repositories):
    remote, first = repositories
    git("switch", "--detach", first)
    git("commit", "--allow-empty", "-m", "mirror-only")
    git("push", remote, "HEAD:refs/heads/main")
    observed = git("rev-parse", "HEAD")
    git("switch", "main")
    with pytest.raises(mirror.MirrorError, match="ahead, divergent or unknown"):
        mirror.synchronize(os.environ, remote, [], dry_run=False)
    assert git("ls-remote", remote, mirror.MAIN).split()[0] == observed


def test_tag_mismatch_blocks_main(repositories):
    remote, first = repositories
    git("tag", "v1.0.0", first)
    git("push", remote, "refs/tags/v1.0.0")
    git("tag", "-f", "v1.0.0", "HEAD")
    with pytest.raises(mirror.MirrorError, match="tag mismatch"):
        mirror.synchronize(os.environ, remote, ["v1.0.0"], dry_run=False)
    assert git("ls-remote", remote, mirror.MAIN).split()[0] == first


def test_tag_off_main_is_rejected(repositories):
    remote, first = repositories
    git("switch", "--detach", first)
    git("commit", "--allow-empty", "-m", "unreviewed")
    git("tag", "v1.0.0")
    git("switch", "main")
    with pytest.raises(mirror.MirrorError, match="not on main"):
        mirror.synchronize(os.environ, remote, ["v1.0.0"], dry_run=False)
    assert git("ls-remote", remote, mirror.MAIN).split()[0] == first


@pytest.mark.skipif(os.name == "nt", reason="POSIX receive hook")
def test_rejected_tag_leaves_main_in_place(repositories):
    remote, first = repositories
    hook = Path(remote) / "hooks" / "update"
    hook.write_text('#!/bin/sh\ncase "$1" in refs/tags/*) exit 1;; esac\n', encoding="utf-8")
    hook.chmod(0o755)
    git("tag", "v1.0.0")
    with pytest.raises(mirror.MirrorError, match="rejected the atomic push"):
        mirror.synchronize(os.environ, remote, ["v1.0.0"], dry_run=False)
    assert git("ls-remote", remote, mirror.MAIN).split()[0] == first
    assert git("ls-remote", "--tags", remote) == ""


@pytest.mark.parametrize("entry", ["v*", "../v1.0.0", "v1.0.0\nv1.0.0"])
def test_allowlist_requires_exact_unique_tags(tmp_path, entry):
    path = tmp_path / "tags"
    path.write_text(entry, encoding="utf-8")
    with pytest.raises(mirror.MirrorError, match="Invalid or duplicate"):
        mirror.approved_tags(path)


@pytest.mark.parametrize("authenticated_status", [200, 403, 302])
def test_receive_pack_challenges_then_checks_token(monkeypatch, authenticated_status):
    requested = []

    class Endpoint(BaseHTTPRequestHandler):
        def log_message(self, *_):
            pass

        def do_GET(self):
            requested.append((self.path, self.headers.get("Authorization")))
            if not self.headers.get("Authorization"):
                self.send_response(401)
                self.send_header("WWW-Authenticate", 'Basic realm="test"')
            else:
                self.send_response(authenticated_status)
                self.send_header("Content-Type", "application/x-git-receive-pack-advertisement")
                if authenticated_status == 302:
                    self.send_header("Location", "/must-not-follow")
            self.end_headers()
            if authenticated_status == 200 and self.headers.get("Authorization"):
                self.wfile.write(b"001f# service=git-receive-pack\n0000")

    with ThreadingHTTPServer(("127.0.0.1", 0), Endpoint) as server:
        worker = threading.Thread(target=server.serve_forever, daemon=True)
        worker.start()
        monkeypatch.setattr(mirror, "MIRROR", f"http://127.0.0.1:{server.server_port}/test.git")
        try:
            if authenticated_status == 200:
                mirror.probe_https("u", "t")
            else:
                with pytest.raises(mirror.MirrorError, match=f"HTTP {authenticated_status}"):
                    mirror.probe_https("u", "t")
        finally:
            server.shutdown()
            worker.join()
    assert requested == [
        ("/test.git/info/refs?service=git-receive-pack", None),
        ("/test.git/info/refs?service=git-receive-pack", "Basic dTp0"),
    ]

def release(tag, **overrides):
    return {
        "tag_name": tag,
        "draft": False,
        "published_at": "2026-12-16T00:00:00Z",
        "author": {"id": 41898282, "login": "github-actions[bot]"},
        **overrides,
    }


def tag_release(tag, version="1.2.3"):
    Path("pyproject.toml").write_text(f'[project]\nversion = "{version}"\n', encoding="utf-8")
    git("add", "pyproject.toml")
    git("commit", "-m", "release metadata")
    git("tag", "-a", tag, "-m", "owner release")
    return git("rev-parse", "HEAD")


@pytest.mark.parametrize("tag", ["v1.2.3", "v1.2.3-preview.2"])
def test_publish_only_release_commit_not_newer_main(repositories, tag):
    remote, _ = repositories
    commit = tag_release(tag)
    git("commit", "--allow-empty", "-m", "later development")
    git("tag", "v1.2.4-dev.1")
    assert mirror.published_release_commit(os.environ, tag, release(tag)) == commit
    expected = {mirror.MAIN: commit, f"refs/tags/{tag}": git("rev-parse", tag)}
    assert mirror.synchronize(
        os.environ, remote, [tag], dry_run=False, release_commit=commit
    ) == expected
    assert set(git("ls-remote", "--refs", remote).split()[1::2]) == set(expected)


@pytest.mark.parametrize("payload", [
    {"draft": True}, {"published_at": None}, {"tag_name": "v1.2.4"},
])
def test_draft_unpublished_or_wrong_tag_rejected(repositories, payload):
    tag = "v1.2.3"
    tag_release(tag)
    data = release(tag)
    data.update(payload)
    with pytest.raises(mirror.MirrorError, match="published"):
        mirror.published_release_commit(os.environ, tag, data)


@pytest.mark.parametrize("author_id", [68762263, 41898282])
def test_owner_and_bot_authored_published_releases_accepted(repositories, author_id):
    tag = "v1.2.3"
    commit = tag_release(tag)
    assert (
        mirror.published_release_commit(
            os.environ, tag, release(tag, author={"id": author_id})
        )
        == commit
    )


@pytest.mark.parametrize("tag", ["v1.2.3.dev1", "v1.2.3-dev.2", "v01.2.3", "v1.2.3-preview.0"])
def test_non_release_versions_rejected(tag):
    with pytest.raises(mirror.MirrorError, match="never a development tag"):
        mirror.release_version(tag)


def test_published_tag_must_match_embedded_version(repositories):
    tag = "v1.2.3"
    tag_release(tag, version="1.2.2")
    with pytest.raises(mirror.MirrorError, match="does not match the project version"):
        mirror.published_release_commit(os.environ, tag, release(tag))


def test_off_main_published_tag_cannot_sync(repositories):
    git("switch", "-c", "unreviewed")
    tag = "v1.2.3"
    tag_release(tag)
    git("switch", "main")
    with pytest.raises(mirror.MirrorError, match="not on reviewed main"):
        mirror.published_release_commit(os.environ, tag, release(tag))


def test_release_cannot_rewind_mirror_main(repositories):
    remote, _ = repositories
    tag = "v1.2.3"
    commit = tag_release(tag)
    git("commit", "--allow-empty", "-m", "mirror already newer")
    git("push", remote, "HEAD:refs/heads/main")
    newer = git("rev-parse", "HEAD")
    with pytest.raises(mirror.MirrorError, match="ahead, divergent or unknown"):
        mirror.synchronize(os.environ, remote, [tag], dry_run=False, release_commit=commit)
    assert git("ls-remote", remote, mirror.MAIN).split()[0] == newer
    assert git("ls-remote", "--tags", remote) == ""


def test_sync_rejects_retargeted_tag(repositories):
    remote, first = repositories
    tag = "v1.2.3"
    commit = tag_release(tag)
    git("tag", "-f", tag, first)
    with pytest.raises(mirror.MirrorError, match="no longer matches"):
        mirror.synchronize(os.environ, remote, [tag], dry_run=False, release_commit=commit)
    assert git("ls-remote", remote, mirror.MAIN).split()[0] == first

def test_dispatch_commit_must_match_release(monkeypatch, repositories, tmp_path):
    tag = "v1.2.3"
    commit = tag_release(tag)
    output = tmp_path / "outputs"
    monkeypatch.setenv("MIRROR_RELEASE_TAG", tag)
    monkeypatch.setenv("MIRROR_EVENT_COMMIT", "0" * 40)
    monkeypatch.setenv("GITHUB_OUTPUT", str(output))
    original = subprocess.run

    def run(args, **kwargs):
        if args[0] == "gh":
            assert args == ["gh", "api", f"repos/Tonkic/SaveMyLiver/releases/tags/{tag}"]
            return subprocess.CompletedProcess(args, 0, json.dumps(release(tag)).encode())
        return original(args, **kwargs)

    monkeypatch.setattr(mirror.subprocess, "run", run)
    with pytest.raises(mirror.MirrorError, match="differs from the commit that triggered"):
        mirror.select_release()
    assert not output.exists()
    monkeypatch.setenv("MIRROR_EVENT_COMMIT", commit)
    mirror.select_release()
    assert output.read_text() == f"commit={commit}\n"


def test_workflows_have_no_normal_push_trigger_or_credentials_on_release_relay():
    workflow = Path(__file__).resolve().parents[1] / ".github" / "workflows"
    relay_text = (workflow / "gitee-mirror-on-release.yml").read_text(encoding="utf8")
    receiver_text = (workflow / "gitee-mirror.yml").read_text(encoding="utf8")
    relay = yaml.load(relay_text, Loader=yaml.BaseLoader)
    receiver = yaml.load(receiver_text, Loader=yaml.BaseLoader)
    assert relay["on"] == {"release": {"types": ["published"]}}
    assert set(receiver["on"]) == {"workflow_dispatch"}
    assert "environment" not in relay["jobs"]["queue"]
    assert "secrets." not in relay_text
    assert "github.event.release.draft == false" in relay["jobs"]["queue"]["if"]
    assert "author.id" not in relay["jobs"]["queue"]["if"]
    assert "sender.id" not in relay["jobs"]["queue"]["if"]
    assert "GITEE_MIRROR_ENABLED" not in relay["jobs"]["queue"]["if"]
    assert "SML_GITEE_RELEASE_ENABLED" not in receiver["jobs"]["distribute"]["if"]
    assert "github.ref == 'refs/heads/main'" in receiver["jobs"]["mirror"]["if"]
    assert receiver["jobs"]["mirror"]["environment"] == "sml-mirror"
