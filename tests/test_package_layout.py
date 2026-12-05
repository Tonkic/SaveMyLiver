"""Check the package boundary and canonical entry points without connecting to games."""

from importlib import import_module
from importlib.util import find_spec
from pathlib import Path

import savemyliver


def test_package_root_contains_only_launchers():
    root = Path(savemyliver.__file__).parent
    assert {path.name for path in root.glob("*.py")} == {"__init__.py", "__main__.py"}
    assert find_spec("savemyliver.experimental") is None
    assert find_spec("savemyliver.hsr_relics") is None


def test_canonical_interfaces_and_runner_import_cleanly():
    assert import_module("savemyliver.interfaces.game_mcp").__name__ == "savemyliver.interfaces.game_mcp"
    assert import_module("savemyliver.orchestration.graph_runner").__name__ == "savemyliver.orchestration.graph_runner"
