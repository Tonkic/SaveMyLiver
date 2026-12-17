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
    write_runtime(runtime, metadata())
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



def metadata(**changes):
    return {
        "schema_version": 1, "product": "SaveMyLiver", "version": "0.1.0",
        "platform": "windows-x64", "source_revision": COMMIT, **changes,
    }


def write_runtime(runtime, manifest):
    with ZipFile(runtime, "w") as archive:
        archive.writestr("runtime/python.exe", b"fixture runtime")
        archive.writestr("savemyliver-hud.exe", b"fixture HUD")
        archive.writestr("bundle-manifest.json", manifest if isinstance(manifest, str)
                         else json.dumps(manifest))


@pytest.mark.parametrize("changes", [{"platform": "windows-arm64"}, {"source_revision": "b" * 40}])
def test_rejects_wrong_arch_or_build(files, tmp_path, changes):
    runtime, installer = files
    write_runtime(runtime, metadata(**changes))
    with pytest.raises(ValueError, match="platform or build commit"):
        build(runtime, installer, VERSION, COMMIT, tmp_path / "wrong")


def test_rejects_renamed_runtime_with_different_internal_version(files, tmp_path):
    runtime, installer = files
    renamed = runtime.rename(runtime.with_name(runtime.name.replace("0.1.0", "9.9.9")))
    output = tmp_path / "wrong"
    with pytest.raises(ValueError, match="runtime version"):
        build(renamed, installer, "v9.9.9", COMMIT, output)
    assert not output.exists()


@pytest.mark.parametrize("marker", ["local-only", "unknown", None])
def test_rejects_private_or_unknown_distribution(files, tmp_path, marker):
    runtime, installer = files
    write_runtime(runtime, metadata(distribution=marker))
    with pytest.raises(ValueError, match="local-only"):
        build(runtime, installer, VERSION, COMMIT, tmp_path / "wrong")
    assert not (tmp_path / "wrong").exists()


@pytest.mark.parametrize("path", ["pets/DaFeiYu/model.json", r"PETS\DaFeiYu\tex\sample.png"])
def test_rejects_unmarked_local_trial_zip(files, tmp_path, path):
    runtime, installer = files
    with ZipFile(runtime, "a") as archive:
        archive.writestr(path, "private fixture")
    with pytest.raises(ValueError, match="local-only"):
        build(runtime, installer, VERSION, COMMIT, tmp_path / "wrong")
    assert not (tmp_path / "wrong").exists()


@pytest.mark.parametrize("manifest", [
    [],
    metadata(product="Other"),
    metadata(schema_version=True),
    metadata(schema_version=2),
    {key: value for key, value in metadata().items() if key != "product"},
    json.dumps(metadata())[:-1] + ', "version": "0.1.0"}',
])
def test_rejects_unsupported_or_ambiguous_metadata(files, tmp_path, manifest):
    runtime, installer = files
    write_runtime(runtime, manifest)
    with pytest.raises(ValueError, match="bundle manifest"):
        build(runtime, installer, VERSION, COMMIT, tmp_path / "wrong")
