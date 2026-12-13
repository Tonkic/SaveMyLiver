"""Static package checks shared by delivery audit and graph execution. Never import skills here."""

import ast
from functools import lru_cache
from pathlib import Path, PurePosixPath

from savemyliver.catalog.manifest import EventManifest, is_redirect, package_file


def reject_redirect_chain(base: Path, target: Path, label: str) -> None:
    """Reject symlink/reparse points on target and any intermediate directory under base."""
    cur = target
    while True:
        if (cur.exists() or cur.is_symlink()) and is_redirect(cur):
            raise ValueError(f"linked activity package path is not allowed: {label}")
        if cur == base or cur.parent == cur:
            break
        cur = cur.parent


def graph_entry_path(pkg: Path, manifest: EventManifest) -> str | None:
    for entry in manifest.entrypoints.values():
        if entry.type == "graph":
            return entry.path
    if (pkg / "graph.yaml").is_file():
        return "graph.yaml"
    return None


def resolve_skill_script_path(pkg: Path, spec: str) -> tuple[str, str, Path]:
    if ":" not in spec:
        raise ValueError("skill action requires 'skills/<module>.py:<function>'")
    mod_rel, func_name = spec.split(":", 1)
    mod_rel = mod_rel.strip()
    func_name = func_name.strip()
    posix = PurePosixPath(mod_rel)
    if (
        "\\" in mod_rel
        or posix.is_absolute()
        or ".." in posix.parts
        or len(posix.parts) < 2
        or posix.parts[0] != "skills"
        or posix.suffix != ".py"
        or not func_name
    ):
        raise ValueError("skill module must reside under 'skills/<module>.py'")
    path = package_file(pkg, mod_rel)
    reject_redirect_chain(pkg, pkg / mod_rel, mod_rel)
    return mod_rel, func_name, path


def check_skill_symbol(pkg: Path, spec: str) -> None:
    mod_rel, func_name, script_path = resolve_skill_script_path(pkg, spec)
    if func_name not in _symbols(mod_rel, script_path.read_text("utf-8")):
        raise ValueError(f"skill symbol '{func_name}' not defined at top level in {mod_rel}")


@lru_cache(maxsize=32)
def _symbols(mod_rel: str, source: str) -> frozenset[str]:
    tree = ast.parse(source, filename=mod_rel)
    # Compile without executing to reject illegal bytecode syntax (e.g. top-level 'return'/'break').
    compile(tree, mod_rel, "exec")
    defined: set[str] = set()
    for stmt in tree.body:
        if isinstance(stmt, (ast.FunctionDef, ast.AsyncFunctionDef, ast.ClassDef)):
            defined.add(stmt.name)
        elif isinstance(stmt, ast.Assign):
            for tgt in stmt.targets:
                if isinstance(tgt, ast.Name):
                    defined.add(tgt.id)
        elif isinstance(stmt, ast.AnnAssign) and stmt.value is not None and isinstance(stmt.target, ast.Name):
            defined.add(stmt.target.id)
        elif isinstance(stmt, ast.Import):
            for alias in stmt.names:
                defined.add(alias.asname or alias.name.split(".", 1)[0])
        elif isinstance(stmt, ast.ImportFrom):
            for alias in stmt.names:
                if alias.name != "*":
                    defined.add(alias.asname or alias.name)
        elif isinstance(stmt, ast.Delete):
            for tgt in stmt.targets:
                if isinstance(tgt, ast.Name):
                    defined.discard(tgt.id)
    return frozenset(defined)
