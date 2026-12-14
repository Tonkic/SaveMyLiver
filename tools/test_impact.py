"""Select offline checks before pytest collection. Run with --help for examples."""

import argparse
import os
import re
import subprocess
import sys
import tomllib
from dataclasses import dataclass, field
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
COMMON = (
    "tests/test_package_layout.py::test_package_root_contains_only_launchers",
    "tests/test_branding.py::test_distribution_publishes_one_package_and_command",
)
NODE_TEST = "tests/pi_visual_memory.test.mjs"
# Each rule explicitly owns existing modules. A new module must opt in or runs full.
# (source directory, module stems, pytest file stems); no collection to build the plan.
RULES = {
    "catalog": ("catalog", "audit preflight compatibility manifest profile registry scaffold policy layout distribution limits", "profile registry project_policy runtime memory offline_cli script_mcp audit_regressions frame_diff_guard game_l1_index package_audit runtime_layout activity_distribution"),
    "simulation": ("orchestration", "run_history simulation graph_runner event_context live_events task_status", "registry runtime offline_cli graph_runner audit_regressions frame_diff_guard package_audit task_status runtime_layout"),
    "execution": ("execution", "context mock_adapter pointer_flags frame_session", "runtime registry okww_yomori_adapter okww_remote_device"),
    "window-lock": ("execution", "window_lease", "window_lease runtime memory evidence okww_runtime okww_yomori_adapter graph_runner audit_regressions"),
    "evidence": ("knowledge", "evidence history_index memory memory_files records reflections storage", "evidence memory cleanup_preview offline_cli ui_templates rule_validation graph_runner audit_regressions reflection_distillation package_audit"),
    "grid": ("knowledge", "grid_route rule_validation", "grid_route rule_validation offline_cli audit_regressions"),
    "templates": ("knowledge", "ui_templates preview", "ui_templates yomori_observe graph_runner audit_regressions frame_diff_guard package_audit"),
    "game-mcp": ("interfaces", "game_mcp", "profile ui_templates yomori_observe okww_yomori_adapter window_lease graph_runner script_mcp audit_regressions frame_diff_guard reflection_distillation game_l1_index"),
    "script-mcp": ("backends", "script_mcp", "script_mcp profile ui_templates audit_regressions"),
    "yomori": ("backends/yomori", "observe region frames d3d11 stream opencl windows", "yomori_windows yomori_frames yomori_frame_pipe yomori_gpu yomori_opencl frame_benchmarks yomori_benchmark okww_yomori_adapter yomori_observe yomori_task_catalog yomori_elevated_exec ui_templates script_mcp audit_regressions"),
    "sra": ("backends/sra", "client", "sra branding"),
    "okww": ("backends/okww", "combat remote_device yomori", "okww_yomori_task okww_yomori_probe yomori_frames okww_remote_device okww_runtime okww_yomori_adapter audit_regressions"),
    "contributions": ("contributions", "gateway quarantine client client_archive private_receipt maintainer", "contribution_gateway contribution_quarantine contribution_maintainer contribution_product_flow"),
    "product": ("commands", "product", "product_bootstrap task_status runtime_layout activity_distribution"),
    "main-cli": ("commands", "main", "branding profile offline_cli project_policy runtime registry audit_regressions package_audit"),
    "offline-cli": ("commands", "offline", "offline_cli branding"),
}
SOURCES = {
    f"src/savemyliver/{directory}/{stem}.py": name
    for name, (directory, stems, _) in RULES.items() for stem in stems.split()
}


@dataclass
class Plan:
    full: bool = False
    node: bool = False
    targets: set[str] = field(default_factory=lambda: set(COMMON))
    reasons: list[str] = field(default_factory=list)

    def feature(self, name, why):
        self.reasons.append(f"{why} -> {name}")
        self.targets.update(f"tests/test_{t}.py" for t in RULES[name][2].split())

    def expand(self, why):
        self.full = self.node = True
        self.reasons.append(f"{why} -> full offline suite")

    def commands(self):
        targets = [t for t in sorted(self.targets) if t.split("::")[0] not in self.targets or "::" not in t]
        commands = [[sys.executable, "-m", "pytest", "-q", *( ["tests"] if self.full else targets)]]
        if self.node:
            commands.append(["node", "--test", NODE_TEST])
        return commands


def select(paths, root=ROOT):
    plan = Plan()
    for path in sorted(set(paths)):
        if path.startswith("benchmarks/yomori/"):
            plan.feature("yomori", path)
        elif path in SOURCES:
            plan.feature(SOURCES[path], path)
        elif path.startswith("adapters/pi-visual-memory/") or path == NODE_TEST:
            plan.node = True
            plan.reasons.append(f"{path} -> visual memory (Node)")
        elif path.startswith("tests/") and Path(path).name.startswith("test_") and path.endswith(".py") and (root / path).is_file():
            plan.targets.add(path)
            plan.reasons.append(f"{path} -> changed test file")
        elif path.endswith(".md") and (path.startswith("docs/") or path == "README.md"):
            plan.targets.update(("tests/test_project_policy.py", "tests/test_docs_sync.py"))
            plan.reasons.append(f"{path} -> documentation checks")
        else:
            plan.expand(path)
    if not plan.reasons:
        plan.reasons.append("no changes -> common checks only")
    return plan


def changed_paths(root, base=None):
    def git(*args):
        data = subprocess.check_output(["git", *args], cwd=root)
        return {os.fsdecode(p) for p in data.split(b"\0") if p}

    diff = ("diff", "--no-renames", "--name-only", "-z")
    if base is not None:
        # CI supplies the previous push SHA; local edits must not alter this range.
        return git(*diff, base, "HEAD", "--")
    return (git(*diff, "--cached", "HEAD", "--") | git(*diff, "--")
            | git("ls-files", "--others", "--exclude-standard", "-z", "--"))


def release_plan(root, base=None):
    paths = changed_paths(root, base)
    metadata = {"pyproject.toml", "uv.lock", "src/savemyliver/__init__.py"}
    if not metadata <= paths:
        return select(paths, root)

    def snapshot(rev, path):
        if rev is None:
            return (root / path).read_text(encoding="utf-8")
        return subprocess.check_output(["git", "show", f"{rev}:{path}"], cwd=root).decode().replace("\r\n", "\n")

    def version_and_contents(rev):
        project = tomllib.loads(snapshot(rev, "pyproject.toml"))
        version = project["project"].pop("version")
        if not re.fullmatch(r"(?:0|[1-9][0-9]*)(?:\.(?:0|[1-9][0-9]*)){2}", version):
            raise ValueError("not a three-part release")
        lock = tomllib.loads(snapshot(rev, "uv.lock"))
        package, = (p for p in lock["package"] if p["name"] == "savemyliver" and p.get("source") == {"editable": "."})
        if package.pop("version") != version:
            raise ValueError("lock version differs from project version")
        init = snapshot(rev, "src/savemyliver/__init__.py")
        version_line = f'__version__ = "{version}"'
        if init.splitlines().count(version_line) != 1:
            raise ValueError("runtime version differs from project version")
        return tuple(map(int, version.split("."))), (project, lock, init.replace(version_line, "__version__", 1))

    try:
        old, previous = version_and_contents(base or "HEAD")
        new, current = version_and_contents("HEAD" if base is not None else None)
    except (KeyError, TypeError, ValueError, OSError, subprocess.CalledProcessError):
        return select(paths, root)  # missing/inconsistent metadata: keep the full-suite fallback
    if new <= old or current != previous:
        return select(paths, root)
    plan = select(paths - metadata, root)
    change = f"release {'.'.join(map(str, old))} -> {'.'.join(map(str, new))}"
    if old[0] != new[0] or (old[0] == 0 and old[1] != new[1]):
        plan.expand(change)
    else:
        plan.reasons.append(f"{change}: version-only metadata; test by impact")
    return plan


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    group = parser.add_mutually_exclusive_group()
    group.add_argument("--feature", choices=sorted(RULES), action="append")
    group.add_argument("--base", help="compare a committed Git revision to HEAD, e.g. HEAD~1")
    group.add_argument("--full", action="store_true", help="all offline Python and Node tests")
    parser.add_argument("--plan", action="store_true", help="print commands without running checks")
    args = parser.parse_args(argv)
    plan = Plan()
    if args.full:
        plan.expand("explicit request")
    elif args.feature:
        for feature in dict.fromkeys(args.feature):
            plan.feature(feature, "explicit request")
    else:
        try:
            plan = release_plan(ROOT, args.base)
        except (OSError, subprocess.CalledProcessError):
            plan.expand("Git comparison unavailable")
    for reason in plan.reasons:
        print(reason, flush=True)
    commands = plan.commands()
    for cmd in commands:
        print(subprocess.list2cmdline(cmd), flush=True)
    if not args.plan:
        for cmd in commands:
            try:
                status = subprocess.run(cmd, cwd=ROOT, check=False).returncode
            except OSError as exc:
                print(exc, file=sys.stderr)
                return 1
            if status:
                return status
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
