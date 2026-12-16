"""Offline staging regression; simulates executable inputs without running them."""
from __future__ import annotations

import hashlib
import json
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path
from zipfile import ZipFile


def main() -> None:
    root = Path(__file__).resolve().parents[2]
    tool = root / "tools/release/windows_bundle.py"
    names = ("pet.json", "idle.gif", "running.gif", "waiting.gif", "thinking.gif", "done.gif", "error.gif")
    with tempfile.TemporaryDirectory(prefix="sml archive 中文 ") as work:
        work_path = Path(work)
        stage = work_path / "stage"
        out = work_path / "out"
        (stage / "runtime").mkdir(parents=True)
        (stage / "runtime" / "python.exe").write_bytes(b"fixture: not executable")
        (stage / "savemyliver-hud.exe").write_bytes(b"fixture: not executable")
        command = [sys.executable, "-I", "-X", "utf8", "-B", str(tool)]
        build = [*command, "build", "--source", str(root), "--payload", str(stage),
                 "--output", str(out), "--python-version", "3.14.11"]
        stale = stage / "resources" / "local" / "stray-user-config.json"
        stale.parent.mkdir(parents=True)
        stale.write_text("private staging fixture", encoding="utf-8")
        result = subprocess.run(build, capture_output=True, cwd=work)
        assert result.returncode != 0 and b"fresh payload" in result.stderr
        assert not out.exists() and stale.is_file()
        shutil.rmtree(stage / "resources")

        overlap = build.copy()
        overlap[overlap.index("--output") + 1] = str(stage / "output")
        result = subprocess.run(overlap, capture_output=True, cwd=work)
        assert result.returncode != 0 and b"must not overlap" in result.stderr
        assert not (stage / "output").exists()
        pet = stage / "pets" / "sml-mascot"
        pet.mkdir(parents=True)
        for name in names:
            (pet / name).write_bytes(b"built-in pet bytes")
        stale_pet = pet / "personal.json"
        stale_pet.write_bytes(b"private pet config fixture")
        result = subprocess.run(build, capture_output=True, cwd=work)
        assert result.returncode != 0 and b"generated built-in pet files" in result.stderr
        assert not out.exists()
        stale_pet.unlink()
        clean_stage = work_path / "pristine"
        shutil.copytree(stage, clean_stage)
        intermediate = work_path / "parent alias"
        intermediate.mkdir()
        aliased_stage = intermediate / ".." / stage.name
        subprocess.run(
            [*command, "build", "--source", str(root), "--payload", str(aliased_stage),
             "--output", str(out), "--python-version", "3.14.11"],
            check=True, cwd=work,
        )
        archive = next(out.glob("*.zip"))
        expected = hashlib.sha256(archive.read_bytes()).hexdigest()
        assert archive.with_suffix(".zip.sha256").read_text().split()[0] == expected
        again = build.copy()
        again[again.index("--payload") + 1] = str(clean_stage)
        result = subprocess.run(again, capture_output=True, cwd=work)
        assert result.returncode != 0 and b"refusing to replace" in result.stderr
        assert hashlib.sha256(archive.read_bytes()).hexdigest() == expected
        assert not (clean_stage / "resources").exists()
        extracted = work_path / "提取"
        with ZipFile(archive) as zipped:
            zipped.extractall(extracted)
        subprocess.run([*command, "verify", "--payload", str(extracted)], check=True, cwd=work)
        files = json.loads((extracted / "bundle-manifest.json").read_text())["files"]
        assert "resources/skills/savemyliver-daily/SKILL.md" in files
        assert "okww-tools/tools/okww_yomori_task.py" in files
        assert any(name.startswith("resources/game_packs/") for name in files)
        assert "resources/event_packs/hsr/example-event/event.yaml" in files
        assert "pets/sml-mascot/pet.json" in files
        # The embedded runtime loads this .pth via site. Check the policy's
        # execution in a clean child without suppressing bytecode on the CLI.
        policy = "runtime/Lib/site-packages/000-savemyliver-runtime.pth"
        assert policy in files
        package_dir = work_path / "site packages"
        package_dir.mkdir()
        shutil.copy(extracted / policy, package_dir)
        (package_dir / "_sml_startup_fixture.py").write_text("value = 9", encoding="utf-8")
        subprocess.run(
            [sys.executable, "-I", "-S", "-c", """
import site, sys
assert not sys.dont_write_bytecode
site.addsitedir(sys.argv[1])
assert sys.dont_write_bytecode
assert sys.stdout.encoding == sys.stderr.encoding == 'utf-8'
import _sml_startup_fixture
assert _sml_startup_fixture.value == 9
""", str(package_dir)],
            check=True, cwd=work,
        )
        assert not list(package_dir.rglob("*.pyc"))
        assert not any("ruffy-kitchen" in name or "/fixtures/" in name for name in files)
        zzz_notes = (extracted / "resources/game_packs/zzz/knowledge.md").read_text(encoding="utf-8")
        assert "D:\\zzz-one-dragon" not in zzz_notes and "Gamer" not in zzz_notes
        (extracted / "runtime" / "python.exe").write_bytes(b"changed")
        result = subprocess.run(
            [*command, "verify", "--payload", str(extracted)], capture_output=True, cwd=work
        )
        assert result.returncode != 0 and b"SHA-256 mismatch" in result.stderr
    print("Staging and relocation integrity check passed.")


if __name__ == "__main__":
    main()
