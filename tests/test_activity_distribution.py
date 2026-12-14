import hashlib
import io
import json
import ssl
import stat
from copy import deepcopy
from pathlib import Path
from urllib.error import HTTPError, URLError
from zipfile import ZIP_DEFLATED, ZipFile, ZipInfo

import pytest
import yaml

from savemyliver.catalog import distribution as packs


@pytest.fixture
def make_store(tmp_path):
    source = Path(__file__).resolve().parents[1] / "event_packs" / "hsr" / "example-event"
    home = tmp_path / "本地 配置"
    root = home / "event_packs" / "hsr" / "example-event"
    archives = {}
    entries = []
    for version in ("0.1.0", "0.2.0"):
        archive = tmp_path / f"activity-{version}.zip"
        manifest = yaml.safe_load((source / "event.yaml").read_text(encoding="utf-8"))
        manifest["version"] = version
        with ZipFile(archive, "w", ZIP_DEFLATED) as zipped:
            for f in source.rglob("*"):
                if f.is_file() and f.name != "event.yaml" and f.suffix != ".pyc":
                    zipped.write(f, f.relative_to(source).as_posix())
            zipped.writestr("event.yaml", yaml.safe_dump(manifest, allow_unicode=True))
            zipped.writestr("unexecuted.py", "raise Exception('must not execute anything on install')")
        archives[version] = archive
        entries.append({
            "event_id": "hsr.example-event", "name": manifest["name"], "status": manifest["status"],
            "compatibility": manifest["compatibility"], "min_runtime": "0.1.0",
            "version": version, "url": f"https://github.com/Tonkic/SaveMyLiver/releases/download/v{version}/pack.zip",
            "sha256": hashlib.sha256(archive.read_bytes()).hexdigest(), "size": archive.stat().st_size,
        })
    catalog = tmp_path / "trusted.json"

    def factory(*, replace=None, runtime="0.1.0"):
        data = {"schema_version": 1, "releases": deepcopy(entries)}
        if replace is not None:
            replace(data)
        catalog.write_text(json.dumps(data), encoding="utf-8")
        pin = hashlib.sha256(catalog.read_bytes()).hexdigest()
        return packs.PackStore(home, catalog, pin, runtime=runtime), root, archives
    return factory


def test_offline_cache_upgrade_rollback_remove(make_store, monkeypatch):
    store, root, archives = make_store()
    monkeypatch.setattr(packs, "build_opener", lambda *_: pytest.fail("offline contacted network"))
    ident = "hsr.example-event"
    with pytest.raises(ValueError, match="offline"):
        store.install(ident, version="0.1.0", offline=True)
    assert store.install(ident, version="0.1.0", source=archives["0.1.0"], offline=True)["changed"]
    assert (root / "unexecuted.py").exists()
    assert not store.install(ident, version="0.1.0", offline=True)["changed"]
    assert store.install(ident, source=archives["0.2.0"], offline=True)["version"] == "0.2.0"
    assert store.rollback(ident)["version"] == "0.1.0"
    rows = store.list("示例", game="hsr")
    assert len(rows) == 2 and all(row["archive_cached"] and not row["replay_allowed"] for row in rows)
    assert [row["installed_version"] for row in rows] == ["0.1.0"] * 2
    assert store.remove(ident)["removed"]
    assert not root.exists()
    assert store.rollback(ident)["version"] == "0.1.0"


def test_preserve_drafts_and_edited_managed_data(make_store):
    store, root, archives = make_store()
    ident = "hsr.example-event"
    root.mkdir(parents=True)
    personal = root / "draft.txt"
    personal.write_text("keep")
    with pytest.raises(ValueError, match="unmanaged"):
        store.install(ident, version="0.1.0", source=archives["0.1.0"])
    assert personal.read_text() == "keep"
    personal.unlink()
    root.rmdir()
    store.install(ident, version="0.1.0", source=archives["0.1.0"])
    personal.write_text("after install")
    with pytest.raises(ValueError, match="edited"):
        store.remove(ident)
    assert personal.read_text() == "after install"


def test_catalog_trust_release_compatibility_and_digest(make_store):
    with pytest.raises(ValueError, match="official HTTPS|trusted repository"):
        make_store(replace=lambda data: data["releases"][0].update(url="https://example.org/evil.zip"))
    store, _, archives = make_store()
    with pytest.raises(ValueError, match="catalog digest mismatch"):
        packs.load_catalog(store.home.parent / "trusted.json", "a" * 64)
    with pytest.raises(ValueError, match="size|SHA-256|shorter"):
        store.install("hsr.example-event", version="0.1.0", source=archives["0.2.0"])
    store, _, archives = make_store(runtime="0.0.1")
    with pytest.raises(ValueError, match="incompatible"):
        store.install("hsr.example-event", source=archives["0.2.0"])
    assert all(not entry["compatible"] for entry in store.list())


@pytest.mark.parametrize("one,two", [
    ("../outside.py", None), ("siblings\x00.py", None), ("folder/sub:stream.py", None),
    ("AUX.txt", None), ("dir/Main.py", "DIR/other.py"), ("a/b/", "a/b/"),
])
def test_reject_windows_and_zip_traversal(tmp_path, one, two):
    if "\x00" in one:
        # ZipFile's writer normalizes this; verify its reader-side path parser directly.
        with pytest.raises(ValueError, match="unsafe"):
            packs._member_parts(one)
        return
    file = tmp_path / "activity.zip"
    with ZipFile(file, "w") as zipped:
        zipped.writestr(one, "")
        if two is not None:
            zipped.writestr(two, "")
    destination = tmp_path / "write"
    destination.mkdir()
    with pytest.raises(ValueError):
        packs._extract(file, destination)
    assert not (tmp_path / "outside.py").exists()


def test_reject_link_and_untrusted_redirect(tmp_path):
    archive = tmp_path / "activity.zip"
    with ZipFile(archive, "w") as data:
        info = ZipInfo("linked.py")
        info.create_system = 3
        info.external_attr = (stat.S_IFLNK | 0o777) << 16
        data.writestr(info, "../elsewhere")
    with pytest.raises(ValueError, match="regular files"):
        packs._extract(archive, tmp_path / "write")
    with pytest.raises(ValueError, match="trusted"):
        packs._release_url("https://notgithub.com/evil.zip", redirected=True)


def test_restore_after_receipt_write_failure(make_store, monkeypatch):
    store, root, archives = make_store()
    ident = "hsr.example-event"
    store.install(ident, version="0.1.0", source=archives["0.1.0"])
    original = packs.atomic_write

    def crash(path, raw):
        if path.name == "state.json":
            raise OSError("test failed receipt")
        original(path, raw)

    monkeypatch.setattr(packs, "atomic_write", crash)
    with pytest.raises(OSError, match="test failed receipt"):
        store.install(ident, source=archives["0.2.0"])
    assert packs.load_package(root)[0].version == "0.1.0"
    monkeypatch.setattr(packs, "atomic_write", original)
    assert store.install(ident, offline=True)["version"] == "0.2.0"


def test_cli_lists_pinned_catalog_without_running_package(make_store, capsys):
    store, _, _ = make_store()
    catalog = store.home.parent / "trusted.json"
    pin = hashlib.sha256(catalog.read_bytes()).hexdigest()
    assert packs.main(["--home", str(store.home), "--catalog", str(catalog),
                       "--catalog-sha256", pin, "list", "--game", "hsr"]) == 0
    assert len(json.loads(capsys.readouterr().out)["releases"]) == 2


def test_build_deterministic_activity_zip_for_offline_install(tmp_path):
    import os
    import subprocess
    import sys

    repository = Path(__file__).resolve().parents[1]
    source = repository / "event_packs" / "hsr" / "example-event"

    def build(output, *extra):
        subprocess.run([
            sys.executable, str(repository / "tools" / "build_activity_catalog.py"),
            "--tag", "pack-smoke", "--min-runtime", "0.1.0", "--output", str(output),
            *extra, str(source),
        ], check=True, env={**os.environ, "PYTHONPATH": str(repository / "src")}, capture_output=True)
        return (output / "catalog.sha256").read_text().strip()

    first, second = tmp_path / "first", tmp_path / "second"
    pin = build(first)
    assert pin == build(second)
    store = packs.PackStore(tmp_path / "用户 数据", first / "catalog.json", pin, runtime="0.1.0")
    archive = first / "hsr.example-event-0.1.0.zip"
    assert archive.read_bytes() == (second / archive.name).read_bytes()
    assert store.install("hsr.example-event", offline=True, source=archive)["changed"]
    assert "mirrors" not in json.loads((first / "catalog.json").read_bytes())["releases"][0]
    multi = tmp_path / "multi"
    other_pin = build(multi, "--gitee", "--lanzou", "--gitee-attachment-id", "12345")
    assert other_pin != pin
    assert archive.read_bytes() == (multi / archive.name).read_bytes()
    mirrored = packs.load_catalog(multi / "catalog.json", other_pin).releases[0]
    assert mirrored.mirrors == ["gitee", "lanzou"]
    assert mirrored.sources("gitee-only") == {
        "gitee": f"{packs.GITEE}/attach_files/12345/download/{archive.name}"
    }


def test_installed_runtime_requires_reviewed_exact_local_content(tmp_path, monkeypatch):
    from shutil import copytree

    from savemyliver.catalog.distribution import approve_local_pack, ensure_execution_trusted
    from savemyliver.catalog.manifest import load_package

    source = Path(__file__).resolve().parents[1] / "event_packs" / "hsr" / "example-event"
    home = tmp_path / "home"
    resources = tmp_path / "resources"
    resources.mkdir()
    target = home / "event_packs" / "hsr" / "example-event"
    copytree(source, target)
    monkeypatch.setenv("SAVEMYLIVER_RESOURCE_ROOT", str(resources))
    event_id = "hsr.example-event"
    digest = load_package(target)[1]
    with pytest.raises(ValueError, match="Unreviewed"):
        ensure_execution_trusted(home, event_id, target, digest)
    assert approve_local_pack(home, event_id, digest)["replay_allowed"] is False
    ensure_execution_trusted(home, event_id, target, digest)
    (target / "SKILL.md").write_text("new contents", encoding="utf-8")
    with pytest.raises(ValueError, match="Unreviewed"):
        ensure_execution_trusted(home, event_id, target, load_package(target)[1])


class CleanupInterrupted(BaseException):
    """Model interruption after filesystem mutation without executing exception cleanup."""


def test_recover_partly_deleted_committed_backup_in_fresh_process_view(make_store, monkeypatch):
    store, root, archives = make_store()
    ident = "hsr.example-event"
    store.install(ident, version="0.1.0", source=archives["0.1.0"])
    neighboring_draft = root.parent / "unmanaged" / "notes.txt"
    neighboring_draft.parent.mkdir()
    neighboring_draft.write_text("keep")
    entry = store.meta / "entries" / ident
    unrelated = entry / ("garbage-" + "0" * 32)
    unrelated.mkdir()
    (unrelated / "notes.txt").write_text("keep too")
    original = packs.shutil.rmtree

    def interrupted(path, *args, **kwargs):
        if Path(path).name.startswith("garbage-"):
            Path(path, "event.yaml").unlink()
            raise CleanupInterrupted()
        return original(path, *args, **kwargs)

    with monkeypatch.context() as crash:
        crash.setattr(packs.shutil, "rmtree", interrupted)
        with pytest.raises(CleanupInterrupted):
            store.install(ident, source=archives["0.2.0"])
    assert packs.load_package(root)[0].version == "0.2.0"
    assert (entry / "transaction.json").exists()

    fresh, _, _ = make_store()
    assert {row["installed_version"] for row in fresh.list()} == {"0.2.0"}
    assert not (entry / "transaction.json").exists()
    assert [child for child in entry.glob("garbage-*")] == [unrelated]
    assert neighboring_draft.read_text() == "keep"
    assert (unrelated / "notes.txt").read_text() == "keep too"
    assert not fresh.install(ident, offline=True)["changed"]
    assert fresh.rollback(ident)["version"] == "0.1.0"
    assert fresh.install(ident, offline=True)["version"] == "0.2.0"


def test_legacy_partial_backup_is_retired_without_destroying_surviving_files(make_store):
    store, root, archives = make_store()
    ident = "hsr.example-event"
    store.install(ident, version="0.1.0", source=archives["0.1.0"])
    entry = store.meta / "entries" / ident
    old = json.loads((entry / "state.json").read_text())["current"]
    old_skill = (root / "SKILL.md").read_bytes()
    store.install(ident, source=archives["0.2.0"])
    new = json.loads((entry / "state.json").read_text())["current"]
    partial = entry / "backup"
    partial.mkdir()
    (partial / "SKILL.md").write_bytes(old_skill)
    (entry / "transaction.json").write_text(json.dumps({"old": old, "new": new}))

    fresh, _, _ = make_store()
    assert {row["installed_version"] for row in fresh.list()} == {"0.2.0"}
    retired, = entry.glob("retired-*")
    assert (retired / "SKILL.md").read_bytes() == old_skill
    assert not (entry / "transaction.json").exists()
    assert fresh.rollback(ident)["version"] == "0.1.0"


def test_recovery_will_not_remove_unmanaged_replacement(make_store, monkeypatch):
    store, root, archives = make_store()
    ident = "hsr.example-event"
    store.install(ident, version="0.1.0", source=archives["0.1.0"])
    original = packs.shutil.rmtree

    def interrupted(path, *args, **kwargs):
        if Path(path).name.startswith("garbage-"):
            Path(path, "event.yaml").unlink()
            raise CleanupInterrupted()
        return original(path, *args, **kwargs)

    with monkeypatch.context() as crash:
        crash.setattr(packs.shutil, "rmtree", interrupted)
        with pytest.raises(CleanupInterrupted):
            store.remove(ident)
    root.mkdir()
    replacement = root / "draft.txt"
    replacement.write_text("my replacement")
    fresh, _, _ = make_store()
    with pytest.raises(ValueError, match="unmanaged"):
        fresh.install(ident, offline=True)
    assert replacement.read_text() == "my replacement"
    assert (store.meta / "entries" / ident / "transaction.json").is_file()
    root.rename(root.with_name("preserved"))
    assert fresh.rollback(ident)["version"] == "0.1.0"


def mirrored(data):
    data["releases"][-1]["mirrors"] = ["gitee", "lanzou"]


class Payload(io.BytesIO):
    def __init__(self, raw, url):
        super().__init__(raw)
        self.url = url

    def geturl(self):
        return self.url


def fake_network(monkeypatch, respond):
    attempts = []

    class Opener:
        def __init__(self, redirect):
            self.redirect = redirect

        def open(self, request, *, timeout):
            assert timeout == 20
            assert not request.has_header("Authorization")
            attempts.append(request.full_url)
            return respond(request, self.redirect)

    monkeypatch.setattr(packs, "build_opener", Opener)
    return attempts


GITEE_URL = "https://gitee.com/savemyliver/SaveMyLiver/releases/download/v0.2.0/pack.zip"
GH_URL = "https://github.com/Tonkic/SaveMyLiver/releases/download/v0.2.0/pack.zip"
ATTACHMENT = "https://gitee.com/savemyliver/SaveMyLiver/attach_files/98765/download/pack.zip"
FORUDA = "https://foruda.gitee.com/attach_file/12345678/pack.zip?token=private-link&ts=123&attname=pack.zip"


def test_gitee_only_cli_uses_authorized_attachment_chain(make_store, monkeypatch, capsys):
    store, _, archives = make_store(replace=mirrored)
    info = store.list()[-1]
    assert info["download_sources"] == ["github", "gitee"]
    assert info["manual_download"] == "lanzou"
    assert info["sha256"] == hashlib.sha256(archives["0.2.0"].read_bytes()).hexdigest()

    def response(req, handler):
        assert req.full_url == GITEE_URL
        for url in (ATTACHMENT, FORUDA):
            req = handler.redirect_request(req, None, 302, "Found", {}, url)
        return Payload(archives["0.2.0"].read_bytes(), req.full_url)

    attempts = fake_network(monkeypatch, response)
    catalog = store.home.parent / "trusted.json"
    pin = hashlib.sha256(catalog.read_bytes()).hexdigest()
    assert packs.main(["--home", str(store.home), "--catalog", str(catalog), "--catalog-sha256", pin,
                       "install", "hsr.example-event", "--source", "gitee-only"]) == 0
    captured = capsys.readouterr()
    assert "private-link" not in captured.out + captured.err
    assert json.loads(captured.out)["source"] == "gitee"
    assert attempts == [GITEE_URL]


@pytest.mark.parametrize(("preference", "order", "source"), [
    ("auto", [GH_URL, GITEE_URL], "gitee"),
    ("gitee-first", [GITEE_URL, GH_URL], "github"),
])
def test_source_fallback_uses_fresh_verified_bytes(make_store, monkeypatch, preference, order, source):
    store, _, archives = make_store(replace=mirrored)
    raw = archives["0.2.0"].read_bytes()

    class Interrupted(Payload):
        def read(self, count=-1):
            if self.tell():
                raise TimeoutError("interrupted")
            return super().read(8)

    def response(req, handler):
        if req.full_url == order[0]:
            if preference == "auto":
                raise HTTPError(req.full_url, 404, "missing", {}, None)
            return Interrupted(raw, req.full_url)
        url = req.full_url if source == "gitee" else "https://release-assets.githubusercontent.com/x?token=x"
        return Payload(raw, url)

    attempts = fake_network(monkeypatch, response)
    result = store.install("hsr.example-event", preference=preference)
    assert attempts == order
    assert result["source"] == source and len(result["unavailable"]) == 1
    assert store._cache(store.catalog.releases[-1]).read_bytes() == raw
    assert result["replay_allowed"] is False


@pytest.mark.parametrize("target", [
    GH_URL, f"{GITEE_URL}?secret=private-link", "https://objects.githubusercontent.com/pack.zip",
    GITEE_URL.replace("savemyliver/", "other/"), ATTACHMENT.replace("pack.zip", "other.zip"),
    FORUDA.replace("https:", "http:"), FORUDA.replace("foruda.gitee.com", "foruda.gitee.com.example.org"),
    FORUDA.replace("foruda.gitee.com", "user@foruda.gitee.com"), FORUDA.replace("pack.zip", "other.zip"),
    FORUDA.replace("/12345678/", "/../"), FORUDA.replace("&attname=pack.zip", "&attname=other.zip"),
    FORUDA.replace("token=", "redirect="), FORUDA + "#fragment",
])
def test_gitee_redirect_policy_fails_closed(make_store, monkeypatch, target):
    store, root, archives = make_store(replace=mirrored)

    def response(req, handler):
        with pytest.raises(ValueError):
            handler.redirect_request(req, None, 302, "Found", {}, target)
        # Even a custom opener that ignores the redirect hook must fail a final-URL check.
        return Payload(archives["0.2.0"].read_bytes(), target)

    attempts = fake_network(monkeypatch, response)
    with pytest.raises(ValueError, match="untrusted") as error:
        store.install("hsr.example-event", preference="gitee-first")
    assert "private-link" not in str(error.value)
    assert attempts == [GITEE_URL] and not root.exists()


@pytest.mark.parametrize("problem", ["short", "long", "digest", "tls", "403", "redirect"])
def test_integrity_and_policy_errors_never_switch_mirrors(make_store, monkeypatch, problem):
    store, root, archives = make_store(replace=mirrored)
    store.install("hsr.example-event", version="0.1.0", source=archives["0.1.0"])

    def response(req, handler):
        if problem == "tls":
            raise URLError(ssl.SSLCertVerificationError("private-link"))
        if problem == "403":
            raise HTTPError(req.full_url, 403, "private-link", {}, None)
        raw = archives["0.2.0"].read_bytes()
        if problem == "redirect":
            return Payload(raw, FORUDA)
        bad = {"short": raw[:-1], "long": raw + b"!", "digest": b"!" + raw[1:]}[problem]
        return Payload(bad, req.full_url)

    attempts = fake_network(monkeypatch, response)
    with pytest.raises(ValueError) as error:
        store.install("hsr.example-event")
    assert "private-link" not in str(error.value)
    assert attempts == [GH_URL]
    assert not store._cache(store.catalog.releases[-1]).exists()
    assert packs.load_package(root)[0].version == "0.1.0"


@pytest.mark.parametrize("provider", ["github", "gitee"])
def test_exclusive_source_cannot_use_other_provider(make_store, monkeypatch, provider):
    store, _, _ = make_store(replace=mirrored)

    def response(req, handler):
        raise HTTPError(req.full_url, 503, "private-link", {}, None)

    attempts = fake_network(monkeypatch, response)
    with pytest.raises(ValueError, match="unavailable"):
        store.install("hsr.example-event", preference=f"{provider}-only")
    assert attempts == [GITEE_URL if provider == "gitee" else GH_URL]


def test_legacy_catalog_missing_mirror_and_explicit_manual_import(make_store, monkeypatch):
    monkeypatch.setattr(packs, "build_opener", lambda *_: pytest.fail("unexpected network request"))
    store, _, archives = make_store()
    assert store.list()[-1]["download_sources"] == ["github"]
    with pytest.raises(ValueError, match="no approved Gitee"):
        store.install("hsr.example-event", preference="gitee-only")
    store, _, archives = make_store(replace=mirrored)
    with pytest.raises(ValueError, match="offline"):
        store.install("hsr.example-event", offline=True, preference="gitee-first")
    result = store.install("hsr.example-event", offline=True, source=archives["0.2.0"])
    assert result["source"] == "archive"
    with pytest.raises(ValueError, match="size|SHA-256|shorter"):
        store.install("hsr.example-event", offline=True, source=archives["0.1.0"])
    store.remove("hsr.example-event")
    assert store.install("hsr.example-event", preference="gitee-only")["source"] == "cache"


@pytest.mark.parametrize("fields", [
    {"url": GITEE_URL}, {"url": GH_URL.replace("/v0.2.0/", "/../")},
    {"mirrors": ["gitee", "gitee"]}, {"mirrors": [FORUDA]}, {"mirrors": ["https://example.org"]},
    {"gitee_attachment_id": 10}, {"mirrors": ["gitee"], "gitee_attachment_id": -1},
])
def test_catalog_rejects_untrusted_or_ambiguous_sources(make_store, fields):
    with pytest.raises(ValueError) as error:
        make_store(replace=lambda data: data["releases"][-1].update(fields))
    assert "private-link" not in str(error.value)


def test_fixed_gitee_attachment_cannot_be_substituted(make_store, monkeypatch):
    def pinned(data):
        mirrored(data)
        data["releases"][-1]["gitee_attachment_id"] = 98765

    store, _, archives = make_store(replace=pinned)

    def response(req, handler):
        assert req.full_url == ATTACHMENT
        for target in (ATTACHMENT.replace("98765", "777"), GITEE_URL, GH_URL):
            with pytest.raises(ValueError):
                handler.redirect_request(req, None, 302, "Found", {}, target)
        redirected = handler.redirect_request(req, None, 302, "Found", {}, FORUDA)
        return Payload(archives["0.2.0"].read_bytes(), redirected.full_url)

    attempts = fake_network(monkeypatch, response)
    assert store.install("hsr.example-event", preference="gitee-only")["source"] == "gitee"
    assert attempts == [ATTACHMENT]
