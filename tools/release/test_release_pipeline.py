"""Offline unit tests for Gitee mirror and domestic Rust release pipeline."""
import hashlib
import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock
from zipfile import ZipFile

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools"))
sys.path.insert(0, str(ROOT / "tools/release"))

import domestic_publish  # noqa: E402
import gitee_mirror  # noqa: E402
import release_plan  # noqa: E402


def sha256_bytes(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def build_offline_stage(
    folder: Path,
    *,
    tag: str,
    commit: str,
    rust_layout: bool = True,
) -> dict:
    base_ver = tag[1:].split("-")[0]
    if rust_layout:
        installer_name = "SaveMyLiver-Setup.exe"
        bundle_name = f"SaveMyLiver-{base_ver}-{commit[:12]}-windows-x64-portable.zip"
    else:
        installer_name = "Install-SaveMyLiver.ps1"
        bundle_name = f"SaveMyLiver-{base_ver}-{commit[:12]}-windows-x64.zip"

    installer_bytes = b"MZ-fake-setup-binary" if rust_layout else b"# installer"
    bundle_bytes = b"PK\x03\x04fake-portable-zip"
    installer_sha = sha256_bytes(installer_bytes)
    bundle_sha = sha256_bytes(bundle_bytes)

    offline_name = f"SaveMyLiver-{tag}-offline-x64.zip"
    offline_path = folder / offline_name
    with ZipFile(offline_path, "w") as z:
        z.writestr(installer_name, installer_bytes)
        z.writestr(bundle_name, bundle_bytes)
        z.writestr("INSTALL.zh-CN.txt", "offline install guide\n")
        z.writestr(
            "SHA256SUMS.txt",
            f"{installer_sha}  {installer_name}\n{bundle_sha}  {bundle_name}\n",
        )

    offline_bytes = offline_path.read_bytes()
    offline_sha = sha256_bytes(offline_bytes)
    (folder / (offline_name + ".sha256")).write_text(
        f"{offline_sha}  {offline_name}\n", encoding="utf-8"
    )
    row = {
        "version": tag,
        "channel": "preview" if "-preview." in tag else "stable",
        "commit": commit,
        "installer": {
            "filename": installer_name,
            "size": len(installer_bytes),
            "sha256": installer_sha,
        },
        "bundle": {
            "filename": bundle_name,
            "size": len(bundle_bytes),
            "sha256": bundle_sha,
        },
        "offline_package": {
            "filename": offline_name,
            "size": len(offline_bytes),
            "sha256": offline_sha,
        },
    }
    (folder / "windows-x64.candidate.json").write_text(
        json.dumps({"schema_version": 1, "releases": [row]}, indent=2) + "\n",
        encoding="utf-8",
    )
    return row


class ReleasePipelineTests(unittest.TestCase):
    def test_draft_tag_must_be_absent_or_resolve_to_the_build(self):
        commit, other = "a" * 40, "b" * 40
        for tag in ("v1.2.3", "v1.2.3-preview.1"):
            ref = f"refs/tags/{tag}"
            direct = f"{commit}\t{ref}"
            different = f"{other}\t{ref}"
            for output in ("", direct, f"{different}\n{commit}\t{ref}^{{}}"):
                with self.subTest(tag=tag, output=output), mock.patch.object(
                    release_plan, "run", return_value=output
                ) as query:
                    release_plan.check_draft_tag(tag, commit)
                    query.assert_called_once_with(
                        "git", "ls-remote", "--tags", "https://github.com/Tonkic/SaveMyLiver.git",
                        ref, ref + "^{}",
                    )
            for output in (different, f"{direct}\n{other}\t{ref}^{{}}", "bad reply",
                           direct + "0", f"{direct}\n{different}", f"{commit}\t{ref}^{{}}"):
                with self.subTest(output=output), mock.patch.object(
                    release_plan, "run", return_value=output
                ), self.assertRaises(ValueError):
                    release_plan.check_draft_tag(tag, commit)

    def test_draft_query_failure_is_not_an_absent_tag(self):
        with mock.patch.object(release_plan, "run", side_effect=subprocess.CalledProcessError(1, "git")) as query:
            with mock.patch.dict(release_plan.os.environ, RELEASE_TAG="v1.2.3", RELEASE_COMMIT="a" * 40):
                with self.assertRaises(subprocess.CalledProcessError):
                    release_plan.main("check-draft")
            for tag, sha in [("v1.2.3*", "a" * 40), ("v1.2.3", "main")]:
                with self.assertRaises(ValueError):
                    release_plan.check_draft_tag(tag, sha)
            self.assertEqual(query.call_count, 1)

    def test_draft_guard_runs_before_creation_at_the_build_revision(self):
        workflow = (ROOT / ".github/workflows/windows-product.yml").read_text(encoding="utf-8")
        job = workflow.split("\n  draft-release:", 1)[1]
        self.assertIn("ref: ${{ github.sha }}", job)
        self.assertIn("RELEASE_COMMIT: ${{ github.sha }}", job)
        self.assertIn('python3 -I tools/release/release_plan.py check-draft\n          gh release create', job)
        self.assertIn('--draft --target "$RELEASE_COMMIT"', job)

    def test_embedded_project_version_reads_cargo_and_falls_back_to_pyproject(self):
        commit = "a" * 40

        def fake_git_cargo(_env, args, _err, **_kw):
            if args == ["show", f"{commit}:Cargo.toml"]:
                return '[package]\nname = "savemyliver"\nversion = "0.2.0"\n'
            raise gitee_mirror.MirrorError("missing")

        with mock.patch.object(gitee_mirror, "git", side_effect=fake_git_cargo):
            self.assertEqual(gitee_mirror.embedded_project_version({}, commit), "0.2.0")

        def fake_git_pyproject(_env, args, _err, **_kw):
            if args == ["show", f"{commit}:pyproject.toml"]:
                return '[project]\nname = "savemyliver"\nversion = "0.1.0"\n'
            raise gitee_mirror.MirrorError("missing")

        with mock.patch.object(gitee_mirror, "git", side_effect=fake_git_pyproject):
            self.assertEqual(gitee_mirror.embedded_project_version({}, commit), "0.1.0")

    def test_embedded_project_version_reads_actual_repo_head(self):
        head = subprocess.check_output(
            ["git", "rev-parse", "HEAD"], cwd=ROOT, text=True
        ).strip()
        version = gitee_mirror.embedded_project_version(
            {"PATH": subprocess.os.environ["PATH"]}, head
        )
        self.assertRegex(version, r"^\d+\.\d+\.\d+$")

    def test_domestic_candidate_validates_rust_and_legacy_layouts(self):
        commit = "1234567890abcdef" * 2 + "12345678"
        for rust_layout, tag in ((True, "v0.2.0"), (False, "v0.1.0-preview.3")):
            with tempfile.TemporaryDirectory() as tmp:
                stage = Path(tmp)
                expected = build_offline_stage(
                    stage, tag=tag, commit=commit, rust_layout=rust_layout
                )
                row, path = domestic_publish.candidate(stage, tag, commit)
                self.assertEqual(row["offline_package"]["sha256"], expected["offline_package"]["sha256"])
                self.assertTrue(path.is_file())

    def test_domestic_candidate_rejects_checksum_tampering(self):
        commit = "b" * 40
        with tempfile.TemporaryDirectory() as tmp:
            stage = Path(tmp)
            build_offline_stage(stage, tag="v0.1.0", commit=commit, rust_layout=True)
            offline = stage / "SaveMyLiver-v0.1.0-offline-x64.zip"
            with ZipFile(offline, "w") as z:
                z.writestr("SaveMyLiver-Setup.exe", b"tampered")
                z.writestr(f"SaveMyLiver-0.1.0-{commit[:12]}-windows-x64-portable.zip", b"x")
                z.writestr("INSTALL.zh-CN.txt", "ok")
                z.writestr("SHA256SUMS.txt", "bad  SaveMyLiver-Setup.exe\n")
            with self.assertRaises(ValueError):
                domestic_publish.candidate(stage, "v0.1.0", commit)

    def test_release_metadata_gate_accepts_owner_and_bot_and_checks_channel(self):
        good = {
            "tag_name": "v0.2.0",
            "draft": False,
            "prerelease": False,
            "published_at": "2026-12-21T00:00:00Z",
            "author": {"id": 68762263},
        }
        release_plan.check_owner_release_metadata(good, "v0.2.0")

        bot_author = {**good, "author": {"id": 41898282, "login": "github-actions[bot]"}}
        release_plan.check_owner_release_metadata(bot_author, "v0.2.0")

        draft = {**good, "draft": True}
        with self.assertRaises(ValueError):
            release_plan.check_owner_release_metadata(draft, "v0.2.0")

        unpublished = {**good, "published_at": ""}
        with self.assertRaises(ValueError):
            release_plan.check_owner_release_metadata(unpublished, "v0.2.0")

        preview_mismatch = {**good, "tag_name": "v0.2.0-preview.1", "prerelease": False}
        with self.assertRaises(ValueError):
            release_plan.check_owner_release_metadata(preview_mismatch, "v0.2.0-preview.1")

    def test_prepare_owner_github_release_writes_approved_plan(self):
        commit = "c" * 40
        tag = "v0.1.0"
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            stage = root / "stage"
            built = root / "remote"
            built.mkdir()
            row = build_offline_stage(built, tag=tag, commit=commit, rust_layout=True)

            def fake_run(*args):
                if args[:2] == ("git", "rev-parse"):
                    return commit
                if args[:2] == ("git", "merge-base"):
                    return ""
                if args[:2] == ("gh", "api"):
                    return json.dumps(
                        {
                            "tag_name": tag,
                            "draft": False,
                            "prerelease": False,
                            "published_at": "2026-12-21T00:00:00Z",
                            "author": {"id": 41898282},
                            "assets": [
                                {"name": f"SaveMyLiver-{tag}-offline-x64.zip"},
                                {"name": f"SaveMyLiver-{tag}-offline-x64.zip.sha256"},
                                {"name": "windows-x64.candidate.json"},
                            ],
                        }
                    )
                if args[:3] == ("gh", "release", "download"):
                    pattern = args[args.index("--pattern") + 1]
                    dest = Path(args[args.index("--dir") + 1])
                    dest.mkdir(parents=True, exist_ok=True)
                    (dest / pattern).write_bytes((built / pattern).read_bytes())
                    return ""
                raise AssertionError(f"unexpected args: {args}")

            with mock.patch.object(release_plan, "run", side_effect=fake_run):
                release_plan.prepare_owner_github_release(tag, commit, stage)

            approved = json.loads((stage / "approved-plan.json").read_text(encoding="utf-8"))
            self.assertEqual(approved["version"], tag)
            self.assertEqual(approved["commit"], commit)
            self.assertEqual(approved["sha256"], row["offline_package"]["sha256"])
            self.assertEqual(approved["source"], "owner_github_release")

    def test_prepare_owner_github_release_direct_two_file_mode(self):
        commit = "e" * 40
        tag = "v0.1.0"
        setup_bytes = b"MZ-direct-setup"
        portable_bytes = b"PK\x03\x04direct-portable"
        setup_sha = sha256_bytes(setup_bytes)
        portable_sha = sha256_bytes(portable_bytes)
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            stage = root / "stage"
            remote = root / "remote"
            remote.mkdir()
            (remote / "SaveMyLiver-Setup.exe").write_bytes(setup_bytes)
            (remote / "SaveMyLiver-windows-x64-portable.zip").write_bytes(portable_bytes)

            def fake_run(*args):
                if args[:2] == ("git", "rev-parse"):
                    return commit
                if args[:2] == ("git", "merge-base"):
                    return ""
                if args[:2] == ("gh", "api"):
                    return json.dumps(
                        {
                            "tag_name": tag,
                            "draft": False,
                            "prerelease": False,
                            "published_at": "2026-12-21T00:00:00Z",
                            "author": {"id": 41898282},
                            "body": f"{setup_sha}  SaveMyLiver-Setup.exe\n{portable_sha}  SaveMyLiver-windows-x64-portable.zip\n",
                            "assets": [
                                {"name": "SaveMyLiver-Setup.exe", "digest": f"sha256:{setup_sha}"},
                                {
                                    "name": "SaveMyLiver-windows-x64-portable.zip",
                                    "digest": f"sha256:{portable_sha}",
                                },
                            ],
                        }
                    )
                if args[:3] == ("gh", "release", "download"):
                    pattern = args[args.index("--pattern") + 1]
                    dest = Path(args[args.index("--dir") + 1])
                    dest.mkdir(parents=True, exist_ok=True)
                    (dest / pattern).write_bytes((remote / pattern).read_bytes())
                    return ""
                raise AssertionError(f"unexpected args: {args}")

            with mock.patch.object(release_plan, "run", side_effect=fake_run):
                release_plan.prepare_owner_github_release(tag, commit, stage)

            approved = json.loads((stage / "approved-plan.json").read_text(encoding="utf-8"))
            self.assertEqual(approved["source"], "owner_github_release_direct")
            self.assertEqual(len(approved["assets"]), 2)
            self.assertEqual(approved["assets"][0]["sha256"], setup_sha)
            self.assertEqual(approved["assets"][1]["sha256"], portable_sha)

    def test_domestic_publish_dry_run_cli_validates_stage(self):
        commit = "d" * 40
        tag = "v0.1.0"
        with tempfile.TemporaryDirectory() as tmp:
            stage = Path(tmp)
            expected = build_offline_stage(stage, tag=tag, commit=commit, rust_layout=True)
            out = subprocess.check_output(
                [
                    sys.executable,
                    str(ROOT / "tools/release/domestic_publish.py"),
                    "dry-run",
                    "--folder",
                    str(stage),
                    "--version",
                    tag,
                    "--commit",
                    commit,
                ],
                cwd=ROOT,
                text=True,
            )
            parsed = json.loads(out)
            self.assertEqual(parsed["sha256"], expected["offline_package"]["sha256"])

    def test_readme_domestic_links_pass(self):
        domestic_publish.check_readme(ROOT)


if __name__ == "__main__":
    unittest.main()
