import hashlib
import json
import runpy
from pathlib import Path
from zipfile import ZipFile

import pytest

tool = runpy.run_path(str(Path(__file__).resolve().parents[1] / "tools/release/build_windows_offline.py"))
build = tool["build"]
COMMIT = "a" * 40
VERSION = "v0.1.0-preview.2"


@pytest.fixture
def files(tmp_path):
    runtime = tmp_path / "SaveMyLiver-0.1.0-aaaaaaaaaaaa-windows-x64.zip"
    with ZipFile(runtime, "w") as archive:
        archive.writestr("runtime/python.exe", b"fixture runtime")
        archive.writestr("savemyliver-hud.exe", b"fixture HUD")
        archive.writestr("bundle-manifest.json", json.dumps({
            "platform": "windows-x64", "source_revision": COMMIT,
        }))
    installer = tmp_path / "Install-SaveMyLiver.ps1"
    installer.write_bytes(b'Write-Output "synthetic installer"\r\n')
    return runtime, installer


def test_preserves_bytes_and_emits_unpublished_candidate(files, tmp_path):
    runtime, installer = files
    output = tmp_path / "first"
    outer = build(runtime, installer, VERSION, COMMIT, output)
    other = build(runtime, installer, VERSION, COMMIT, tmp_path / "second")
    assert outer.read_bytes() == other.read_bytes()
    assert outer.name == "SaveMyLiver-v0.1.0-preview.2-offline-x64.zip"
    catalog = json.loads((output / "windows-x64.candidate.json").read_bytes())
    row, = catalog["releases"]
    assert row["version"] == VERSION and row["channel"] == "preview"
    assert row["sources"] == {"github": None, "gitee": None, "lanzou": None}
    hash_value = hashlib.sha256(outer.read_bytes()).hexdigest()
    assert row["offline_package"] == {
        "filename": outer.name, "size": outer.stat().st_size, "sha256": hash_value,
    }
    assert (output / (outer.name + ".sha256")).read_text().split()[0] == hash_value
    with ZipFile(outer) as archive:
        assert set(archive.namelist()) == {
            runtime.name, installer.name, "INSTALL.zh-CN.txt", "SHA256SUMS.txt",
        }
        for p in files:
            assert archive.read(p.name) == p.read_bytes()
            assert hashlib.sha256(p.read_bytes()).hexdigest().encode() in archive.read("SHA256SUMS.txt")
        assert "-ZipPath" in archive.read("INSTALL.zh-CN.txt").decode("utf-8-sig")


def test_will_not_overwrite_release_or_change_originals(files, tmp_path):
    out = tmp_path / "payload"
    before = [p.read_bytes() for p in files]
    build(*files, VERSION, COMMIT, out)
    with pytest.raises(ValueError, match="replace"):
        build(*files, VERSION, COMMIT, out)
    assert [p.read_bytes() for p in files] == before


def test_checks_pinned_originals(files, tmp_path):
    runtime, installer = files
    out = tmp_path / "payload"
    build(runtime, installer, VERSION, COMMIT, out)
    trusted = out / "windows-x64.candidate.json"
    installer.write_bytes(b"different file")
    with pytest.raises(ValueError, match="trusted release manifest"):
        build(runtime, installer, VERSION, COMMIT, tmp_path / "other", trusted)


def test_rejects_wrong_arch_or_build(files, tmp_path):
    runtime, installer = files
    with ZipFile(runtime, "w") as archive:
        archive.writestr("runtime/python.exe", b"fixture runtime")
        archive.writestr("savemyliver-hud.exe", b"fixture HUD")
        archive.writestr("bundle-manifest.json", json.dumps({
            "platform": "windows-arm64", "source_revision": COMMIT,
        }))
    with pytest.raises(ValueError, match="platform or build commit"):
        build(runtime, installer, VERSION, COMMIT, tmp_path / "wrong")
