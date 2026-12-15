"""Cheap metadata commands must not initialize installed runtime dependencies."""

import os
import subprocess
import sys

import pytest

from savemyliver import __version__

CHECK = """
import runpy
import sys
from importlib.abc import MetaPathFinder

class NoRuntimeImports(MetaPathFinder):
    def find_spec(self, fullname, path=None, target=None):
        if fullname.partition('.')[0] in {'PIL', 'cv2', 'mcp', 'numpy', 'pydantic', 'yaml'}:
            raise AssertionError(f'metadata CLI imported runtime dependency: {fullname}')

sys.meta_path.insert(0, NoRuntimeImports())
sys.argv = ['savemyliver', *sys.argv[1:]]
runpy.run_module('savemyliver', run_name='__main__')
"""


@pytest.mark.parametrize("args, expected", [
    (["--version"], f"SaveMyLiver {__version__}"),
    (["--help"], "--version"),
    (["mcp", "--help"], "--yomori-url"),
    (["evidence", "--help"], "cleanup-preview"),
])
def test_cli_metadata_does_not_import_heavy_dependencies(tmp_path, args, expected):
    result = subprocess.run(
        [sys.executable, "-I", "-X", "utf8", "-c", CHECK, *args],
        cwd=tmp_path,
        capture_output=True,
        encoding="utf-8",
        timeout=10,
        env={**os.environ, "SAVEMYLIVER_HOME": "not-a-valid-absolute-path"},
    )
    assert result.returncode == 0, result.stderr
    assert expected in result.stdout
    assert not list(tmp_path.iterdir())
