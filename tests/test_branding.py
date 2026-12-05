"""Distribution and command-line contract, without a live backend."""

import importlib.metadata
import json
import subprocess
import sys
import sysconfig
import tomllib
from pathlib import Path

import pytest

import savemyliver

ROOT = Path(__file__).resolve().parents[1]


def test_distribution_publishes_one_package_and_command():
    config = tomllib.loads((ROOT / "pyproject.toml").read_text("utf-8"))
    assert config["project"]["name"] == "savemyliver"
    assert config["project"]["scripts"] == {"savemyliver": "savemyliver.commands.main:main"}
    assert config["tool"]["hatch"]["build"]["targets"]["wheel"]["packages"] == ["src/savemyliver"]
    distribution = importlib.metadata.distribution("savemyliver")
    assert distribution.version == savemyliver.__version__
    assert {e.name: e.value for e in distribution.entry_points if e.group == "console_scripts"} == {
        "savemyliver": "savemyliver.commands.main:main"
    }


@pytest.mark.parametrize("entry_kind", ["module", "console"])
def test_cli_brand_and_offline_doctor(tmp_path, entry_kind):
    if entry_kind == "module":
        command = [sys.executable, "-m", "savemyliver"]
    else:
        suffix = ".exe" if sys.platform == "win32" else ""
        script = Path(sysconfig.get_path("scripts")) / ("savemyliver" + suffix)
        assert script.is_file(), "Run uv sync --locked --inexact to install savemyliver"
        command = [str(script)]
    help_result = subprocess.run(command + ["--help"], capture_output=True,
                                 timeout=20, check=False, encoding="utf-8")
    assert help_result.returncode == 0, help_result.stderr
    assert "SaveMyLiver" in help_result.stdout
    doctor = subprocess.run(command + ["--root", str(tmp_path), "doctor"],
                            capture_output=True, timeout=20, check=False, encoding="utf-8")
    assert doctor.returncode == 0, doctor.stderr
    value = json.loads(doctor.stdout)
    assert value["live_input_enabled"] is False
    assert value["next_check"].startswith("savemyliver ")
    assert Path(value["root"]) == tmp_path.resolve()
    assert not list(tmp_path.iterdir())
