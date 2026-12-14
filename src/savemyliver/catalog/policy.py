"""Executable project-structure policy for activity and game documentation."""

from __future__ import annotations

import re
from pathlib import Path
from urllib.parse import unquote, urlsplit

from savemyliver.catalog.layout import event_pack_dirs, resource_root
from savemyliver.catalog.manifest import is_redirect, load_package

MARKDOWN_LINK = re.compile(r"\[[^\]\n]*\]\(([^)\n]+)\)")
HEADING = re.compile(r"^#{1,6}\s+(.+?)\s*#*\s*$")
REQUIRED_PACKAGE_FILES = ("event.yaml", "SKILL.md", "references/rules.md")
DOCUMENT_ROOTS = ("docs", "game_packs", "event_packs")
FORBIDDEN_DOC_DIRS = {"history", "events", "activities"}
MAX_GAME_INDEX_NONEMPTY_LINES = 30


class PolicyViolation(ValueError):
    """The repository violates an executable ownership or package rule."""


def _inside(path: Path, root: Path) -> bool:
    return path.resolve().is_relative_to(root.resolve())


def _markdown_headings(text: str) -> set[str]:
    stripped = re.sub(r"(?ms)^\s*(`{3,}|~{3,}).*?^\s*\1\s*$", "", text)
    seen: dict[str, int] = {}
    anchors: set[str] = set()
    for match in re.finditer(r"(?m)^#{1,6}\s+(.+?)\s*#*\s*$", stripped):
        slug = re.sub(r"[^\w\s-]", "", match.group(1).strip().lower()).replace(" ", "-")
        count = seen.get(slug, 0)
        seen[slug] = count + 1
        anchors.add(slug if count == 0 else f"{slug}-{count}")
    return anchors


def _check_links(path: Path, root: Path) -> int:
    text = re.sub(r"(?ms)^\s*(`{3,}|~{3,}).*?^\s*\1\s*$", "", path.read_text(encoding="utf-8"))
    checked = 0
    for raw_target in MARKDOWN_LINK.findall(text):
        target = raw_target.strip().strip("<>")
        link = urlsplit(target)
        if link.scheme or link.netloc or (not link.path and not link.fragment):
            continue
        destination = (path.parent / unquote(link.path)).resolve() if link.path else path.resolve()
        if not _inside(destination, root) or not destination.exists():
            raise PolicyViolation(f"broken or out-of-root link in {path.relative_to(root)}: {target}")
        if (
            link.fragment
            and destination.is_file()
            and destination.suffix == ".md"
            and unquote(link.fragment) not in _markdown_headings(destination.read_text(encoding="utf-8"))
        ):
            raise PolicyViolation(f"missing heading anchor in {path.relative_to(root)}: {target}")
        checked += 1
    return checked


def _check_package(root: Path, manifest_path: Path) -> tuple[str, str, set[str]]:
    event_root = root / "event_packs"
    package = manifest_path.parent
    relative = manifest_path.relative_to(event_root)
    if len(relative.parts) != 3 or relative.name != "event.yaml":
        raise PolicyViolation(
            f"activity package must be event_packs/<game>/<event>/event.yaml: "
            f"{manifest_path.relative_to(root)}"
        )
    game, slug, _ = relative.parts
    if is_redirect(package) or is_redirect(manifest_path):
        raise PolicyViolation(f"linked activity package is not allowed: {package.relative_to(root)}")
    manifest, digest = load_package(package)
    expected_id = f"{game}.{slug}"
    if manifest.id != expected_id:
        raise PolicyViolation(f"manifest id {manifest.id} does not match package path {expected_id}")
    if manifest.game != game:
        raise PolicyViolation(f"manifest game {manifest.game} does not match package path {game}")
    for required in REQUIRED_PACKAGE_FILES:
        candidate = package / required
        if not candidate.is_file() or is_redirect(candidate):
            raise PolicyViolation(f"missing required activity file: {candidate.relative_to(root)}")
    for child in package.rglob("*"):
        if is_redirect(child):
            raise PolicyViolation(f"links are not allowed in activity packages: {child.relative_to(root)}")
    markdown = {str(path.relative_to(root)) for path in package.rglob("*.md")}
    return manifest.name, digest, markdown


def check_project(root: Path) -> dict:
    """Validate repository ownership boundaries and return a JSON-safe summary."""
    root = root.resolve()
    if resource_root(root):
        # Release resources omit the repository's source-only docs and adapters.
        packages = event_pack_dirs(root)
        if not packages:
            raise PolicyViolation("no activity package manifests found")
        digests = {}
        for package in packages:
            base = package.parents[2]
            _, digest, _ = _check_package(base, package / "event.yaml")
            digests[str(package.relative_to(base))] = digest
        return {"status": "ok", "scope": "installed_packages", "event_packs": len(packages),
                "package_digests": digests}
    docs = root / "docs"
    event_packs = root / "event_packs"
    if not event_packs.is_dir():
        raise PolicyViolation("event_packs directory is required")
    if docs.is_dir():
        for forbidden in sorted(FORBIDDEN_DOC_DIRS):
            candidate = docs / forbidden
            if candidate.exists():
                raise PolicyViolation(
                    f"docs/{forbidden} is forbidden; activity material belongs to event_packs"
                )

    manifest_paths = sorted(event_packs.rglob("event.yaml"))
    if not manifest_paths:
        raise PolicyViolation("no activity package manifests found")
    package_names: set[str] = set()
    package_digests: dict[str, str] = {}
    package_markdown: set[str] = set()
    for manifest_path in manifest_paths:
        name, digest, markdown = _check_package(root, manifest_path)
        package_names.add(name)
        package_digests[str(manifest_path.relative_to(root).parent)] = digest
        package_markdown.update(markdown)

    for game_dir in event_packs.iterdir():
        if is_redirect(game_dir):
            raise PolicyViolation(f"linked directory is not allowed under event_packs: {game_dir.relative_to(root)}")
        if not game_dir.is_dir():
            continue
        for package in game_dir.iterdir():
            if is_redirect(package):
                raise PolicyViolation(f"linked activity package is not allowed: {package.relative_to(root)}")
            if package.is_dir() and not (package / "event.yaml").is_file():
                raise PolicyViolation(
                    f"directory under event_packs is not an activity package: {package.relative_to(root)}"
                )

    markdown_count = 0
    link_count = 0
    for root_name in DOCUMENT_ROOTS:
        base = root / root_name
        if not base.is_dir():
            continue
        if root_name == "game_packs" and is_redirect(base):
            raise PolicyViolation(f"linked directory is not allowed: {base.relative_to(root)}")
        for path in sorted(base.rglob("*.md")):
            markdown_count += 1
            if root_name == "game_packs" and path.name == "index.md":
                if is_redirect(path) or is_redirect(path.parent):
                    raise PolicyViolation(f"linked L1 game index is not allowed: {path.relative_to(root)}")
                nonempty = [line for line in path.read_text(encoding="utf-8").splitlines() if line.strip()]
                if len(nonempty) > MAX_GAME_INDEX_NONEMPTY_LINES:
                    raise PolicyViolation(
                        f"L1 game index exceeds {MAX_GAME_INDEX_NONEMPTY_LINES} non-empty lines: "
                        f"{path.relative_to(root)} ({len(nonempty)} lines)"
                    )
            link_count += _check_links(path, root)
            if root_name == "docs":
                stripped_doc = re.sub(
                    r"(?ms)^\s*(`{3,}|~{3,}).*?^\s*\1\s*$",
                    "",
                    path.read_text(encoding="utf-8"),
                )
                for line in stripped_doc.splitlines():
                    heading = HEADING.match(line)
                    if heading and heading.group(1).strip() in package_names:
                        raise PolicyViolation(
                            f"activity heading belongs in event_packs, not docs: {path.relative_to(root)}"
                        )

    return {
        "status": "ok",
        "event_packs": len(manifest_paths),
        "package_digests": package_digests,
        "markdown_files": markdown_count,
        "local_links": link_count,
        "activity_markdown_files": len(package_markdown),
    }
