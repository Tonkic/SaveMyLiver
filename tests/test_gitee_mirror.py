import importlib.util
import os
import shutil
import subprocess
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

import pytest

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
