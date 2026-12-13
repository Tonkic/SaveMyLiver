"""Offline regression tests for developer test selection; Git operations use a temp repo."""

import importlib.util
import subprocess
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parents[1]
SPEC = importlib.util.spec_from_file_location("impact_selector", ROOT / "tools/test_impact.py")
assert SPEC and SPEC.loader
impact = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(impact)


def test_leaf_feature_runs_only_itself_and_common():
    plan = impact.select(["src/savemyliver/commands/offline.py"])
    assert plan.targets == {*impact.COMMON, "tests/test_offline_cli.py", "tests/test_branding.py"}
    assert not plan.full and not plan.node
    assert len(plan.commands()) == 1


def test_shared_change_runs_consumers_and_combines_features():
    paths = ["src/savemyliver/execution/window_lease.py", "src/savemyliver/knowledge/grid_route.py"]
    plan = impact.select(paths * 2)
    assert not plan.full
    assert {"tests/test_window_lease.py", "tests/test_runtime.py", "tests/test_okww_yomori_adapter.py",
            "tests/test_grid_route.py"} <= plan.targets
    assert len(plan.reasons) == 2


@pytest.mark.parametrize("path", ["uv.lock", "pyproject.toml", "tests/conftest.py",
                                  "src/savemyliver/unknown_new_module.py",
                                  "tests/test_removed.py", "tools/test_impact.py"])
def test_unknown_global_or_removed_test_runs_full(path):
    plan = impact.select([path])
    assert plan.full and plan.commands()[0][-1] == "tests"
    assert plan.commands()[1] == ["node", "--test", impact.NODE_TEST]


def test_empty_diff_changed_test_and_visual_plugin():
    assert impact.select([]).targets == set(impact.COMMON)
    plan = impact.select(["tests/test_branding.py", "adapters/pi-visual-memory/request.mjs"])
    assert plan.node and not plan.full
    assert "tests/test_branding.py" in plan.commands()[0]
    assert impact.COMMON[1] not in plan.commands()[0]  # the whole file already covers it


def test_all_declared_sources_and_test_targets_exist():
    for path in impact.SOURCES:
        assert (ROOT / path).is_file(), path
    for name in impact.RULES:
        plan = impact.Plan()
        plan.feature(name, "test")
        for target in plan.targets:
            assert (ROOT / target.split("::")[0]).is_file(), target


def test_real_git_worktree_and_committed_range(tmp_path):
    def git(*args):
        subprocess.run(["git", "-c", "user.name=Test", "-c", "user.email=test@example.org",
                        "-c", "commit.gpgsign=false", *args], cwd=tmp_path, check=True,
                       capture_output=True)

    git("init")
    for name in ("old.py", "changed.py"):
        (tmp_path / name).write_text("original\n")
    git("add", ".")
    git("commit", "-m", "base")
    git("mv", "old.py", "new name.py")
    (tmp_path / "changed.py").write_text("modified\n")
    (tmp_path / "untracked.py").touch()
    assert impact.changed_paths(tmp_path) == {"old.py", "new name.py", "changed.py", "untracked.py"}
    git("commit", "-m", "rename")
    assert impact.changed_paths(tmp_path, "HEAD~1") == {"old.py", "new name.py"}


def test_preview_never_runs_pytest_and_exit_code_propagates(monkeypatch):
    def unexpected(*args, **kwargs):
        pytest.fail("preview ran a subprocess")

    monkeypatch.setattr(impact.subprocess, "run", unexpected)
    assert impact.main(["--feature", "grid", "--plan"]) == 0
    monkeypatch.setattr(impact.subprocess, "run", lambda *a, **k: subprocess.CompletedProcess(a, 7))
    assert impact.main(["--feature", "grid"]) == 7


@pytest.mark.parametrize(('old', 'new', 'dependency', 'full'), [
    ('0.1.0', '0.1.1', False, False),
    ('0.1.1', '0.2.0', False, True),
    ('0.2.0', '1.0.0', False, True),
    ('1.2.0', '1.3.0', False, False),
    ('1.3.2', '2.0.0', False, True),
    ('0.1.0', '0.1.1', True, True),
])
def test_release_scope(tmp_path, old, new, dependency, full):
    def save(version, dep):
        (tmp_path / 'pyproject.toml').write_text(f'[project]\nversion = "{version}"\n')
        (tmp_path / 'uv.lock').write_text(
            f'[[package]]\nname="savemyliver"\nversion="{version}"\nsource={{editable="."}}\n'
            f'[[package]]\nname="dep"\nversion="{dep}"\n'
        )
        (tmp_path / 'src/savemyliver/__init__.py').write_text(f'__version__ = "{version}"\n')

    def git(*args):
        subprocess.run(['git', '-c', 'user.name=Test', '-c', 'user.email=test@example.org',
                        '-c', 'commit.gpgsign=false', *args], cwd=tmp_path, check=True,
                       capture_output=True)

    (tmp_path / 'src/savemyliver').mkdir(parents=True)
    git('init')
    save(old, '1')
    git('add', '.')
    git('commit', '-m', 'before')
    save(new, '2' if dependency else '1')
    assert impact.release_plan(tmp_path).full is full
    git('commit', '-am', 'after')
    assert impact.release_plan(tmp_path, 'HEAD~1').full is full


@pytest.mark.parametrize("path", ["benchmarks/yomori/vision.py", "benchmarks/yomori/transport.py",
                                  "benchmarks/yomori/interop.py",
                                  "benchmarks/yomori/windows.py",
                                  "src/savemyliver/backends/yomori/opencl.py",
                                  "src/savemyliver/backends/yomori/stream.py",
                                  "src/savemyliver/backends/yomori/frames.py"])
def test_frame_benchmarks_cover_both_readers(path):
    plan = impact.select([path])
    assert not plan.full
    assert "tests/test_yomori_frame_pipe.py" in plan.targets
    assert "tests/test_yomori_opencl.py" in plan.targets
    assert "tests/test_yomori_windows.py" in plan.targets
    assert {"tests/test_frame_benchmarks.py", "tests/test_yomori_gpu.py", "tests/test_yomori_frames.py"} <= plan.targets


def test_okww_covers_yomori_and_runtime():
    plan = impact.select(["src/savemyliver/backends/okww/yomori.py"])
    assert not plan.full
    assert {"tests/test_okww_yomori_adapter.py", "tests/test_okww_yomori_task.py",
            "tests/test_okww_yomori_probe.py", "tests/test_okww_runtime.py"} <= plan.targets
    assert impact.select(["tools/okww_runtime.py"]).full
