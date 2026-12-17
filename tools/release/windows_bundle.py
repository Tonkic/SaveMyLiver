"""Stage a Windows product preview and emit an integrity manifest + SHA-256.

The staging Python and Git are build-time dependencies only. This does not use a
network connection or publish and does not collect local or developer state.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import re
import shutil
import stat
import subprocess
import tomllib
from pathlib import Path
from zipfile import ZIP_DEFLATED, ZipFile, ZipInfo

MANIFEST = "bundle-manifest.json"
# Pin relative names and bytes, not an arbitrary developer's local/pets directory.
PET_SHA256 = {
    "HuGanJiang": "673d8b1d7a1af0251641eac1ec78f564d1f654fe56597ab65ce2e389e5a498ef",
    "DaFeiYu": "0d51b50139cbe1ceca14e931dc7dc417ed16a476686c5e1f986664fcc3988e50",
}
EPOCH = (1980, 1, 1, 0, 0, 0)
TEXT = {".json", ".jsonl", ".md", ".py", ".toml", ".txt", ".yaml", ".yml"}
IMAGE = {".png", ".jpg", ".jpeg", ".webp", ".bmp", ".gif"}
LOCAL_REFERENCE = re.compile(
    r"(?:[A-Z]:[\\/]|/Users/|/home/|Gamer[0-9]*\b|tools/[^ ]+-gamer\.cmd)", re.I,
)


def digest(path: Path) -> str:
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def tracked(root: Path) -> list[Path]:
    """Respect Git's ignore and tracked-file boundary, not just directory prefixes."""
    result = subprocess.check_output(
        ["git", "ls-files", "-z", "--", "event_packs", "game_packs", ".agents/skills"], cwd=root
    )
    return [Path(name.decode("utf-8")) for name in result.split(b"\0") if name]


def copy_resources(root: Path, destination: Path, reviewed: set[str]) -> int:
    sources = tracked(root)
    # Omit a complete image-based package until its images have been cleared for
    # redistribution. A partial package with missing templates is unsafe to offer.
    needs_review = {
        "/".join(path.parts[1:3]) for path in sources
        if len(path.parts) >= 4 and path.parts[0] == "event_packs"
        and path.suffix.lower() in IMAGE and "fixtures" not in path.parts[3:]
    }
    unknown = reviewed - needs_review
    if unknown:
        raise ValueError(f"image package is absent: {', '.join(sorted(unknown))}")
    count = 0
    for relative in sorted(sources):
        if relative.parts[0] == "event_packs":
            if len(relative.parts) < 4 or "fixtures" in relative.parts[3:]:
                continue
            if "/".join(relative.parts[1:3]) in needs_review - reviewed:
                continue
        kind = relative.suffix.lower()
        if kind not in TEXT and not (relative.parts[0] == "event_packs" and kind in IMAGE):
            continue
        source = root / relative
        if source.is_symlink() or not source.is_file() or not source.resolve().is_relative_to(root):
            raise ValueError(f"not a regular in-tree release input: {relative.as_posix()}")
        # .agents/skills -> resources/skills without disclosing the source path.
        target = destination.joinpath(
            *relative.parts[1:] if relative.parts[0] == ".agents" else relative.parts
        )
        target.parent.mkdir(parents=True, exist_ok=True)
        if relative.parts[0] == "game_packs" and kind == ".md":
            # Public source notes can still describe historical developer setups.
            # Do not present account names or machine-local paths to a fresh AI host.
            clean = (line for line in source.read_text(encoding="utf-8").splitlines()
                     if not LOCAL_REFERENCE.search(line))
            note = "> 发行版参考资料，不是安装预设；以本机核对的通道、入口与实际画面为准。"
            target.write_text(note + "\n\n" + "\n".join(clean) + "\n", encoding="utf-8")
        else:
            shutil.copyfile(source, target)
        count += 1
    for category in ("event_packs", "game_packs", "skills"):
        if not (destination / category).exists():
            raise ValueError(f"missing required resources: {category}")
    return count


def _linked(path: Path) -> bool:
    info = path.lstat()
    return stat.S_ISLNK(info.st_mode) or bool(
        getattr(info, "st_file_attributes", 0) & stat.FILE_ATTRIBUTE_REPARSE_POINT
    )


def check_fresh_payload(payload: Path, output: Path) -> None:
    allowed = {"runtime", "savemyliver-hud.exe"}
    if _linked(payload) or any(entry.name not in allowed for entry in payload.iterdir()):
        raise ValueError("expected a fresh payload with only runtime and HUD")
    resolved_payload, resolved_output = payload.resolve(), output.resolve()
    if resolved_payload.is_relative_to(resolved_output) or resolved_output.is_relative_to(resolved_payload):
        raise ValueError("payload and output directories must not overlap")
    for entry in payload.rglob("*"):
        if _linked(entry) or not (entry.is_file() or entry.is_dir()):
            raise ValueError(f"invalid staged input: {entry.relative_to(payload).as_posix()}")


def copy_companion(root: Path, payload: Path, character: str) -> None:
    source = root / character
    if _linked(source) or not source.resolve().is_relative_to(root.resolve()):
        raise ValueError("unsafe companion directory")
    fingerprint = hashlib.sha256()
    files = {}
    for path in sorted(source.rglob("*"), key=Path.as_posix):
        if _linked(path) or not path.resolve().is_relative_to(source.resolve()):
            raise ValueError("unsafe companion asset")
        if path.is_file():
            name = path.relative_to(source).as_posix()
            files[name] = path.read_bytes()
            fingerprint.update(name.encode() + b"\0" + hashlib.sha256(files[name]).digest())
    if fingerprint.hexdigest() != PET_SHA256[character]:
        raise ValueError(f"unexpected {character} model or textures")
    for name, data in files.items():
        target = payload / "pets" / character / name
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_bytes(data)


def payload_files(root: Path) -> dict[str, dict[str, str | int]]:
    files = {}
    for path in sorted(root.rglob("*")):
        name = path.relative_to(root).as_posix()
        if _linked(path) or not path.resolve().is_relative_to(root):
            raise ValueError(f"symlink or escaping entry in bundle: {name}")
        if path.is_file() and name != MANIFEST:
            files[name] = {"sha256": digest(path), "size": path.stat().st_size}
    return files


def build(root: Path, payload: Path, output: Path, python: str, reviewed: set[str],
          local_pets: Path | None = None) -> Path:
    check_fresh_payload(payload, output)
    payload = payload.resolve(strict=True)
    required = ("runtime/python.exe", "savemyliver-hud.exe")
    if not all((payload / path).is_file() for path in required):
        raise ValueError("missing Windows runtime or HUD")
    data = tomllib.loads((root / "pyproject.toml").read_text(encoding="utf-8"))
    output.mkdir(parents=True, exist_ok=True)
    version = data["project"]["version"]
    source_revision = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=root, text=True).strip()
    archive = output / f"SaveMyLiver-{version}-{source_revision[:12]}-windows-x64.zip"
    sidecar = archive.with_suffix(".zip.sha256")
    if any(item.exists() or item.is_symlink() for item in (archive, sidecar)):
        raise ValueError("refusing to replace existing release artifacts")
    if local_pets is None:
        copy_companion(root / "assets/pets", payload, "HuGanJiang")
    else:
        for character in PET_SHA256:
            copy_companion(local_pets, payload, character)
    packages = payload / "runtime" / "Lib" / "site-packages"
    # The embeddable runtime enables site yet ignores Python environment
    # overrides. Set the policy at startup even for a raw python.exe invocation.
    packages.mkdir(parents=True, exist_ok=True)
    policy = root / "tools/release/000-savemyliver-runtime.pth"
    shutil.copyfile(policy, packages / policy.name)
    for cache in sorted(packages.rglob("__pycache__"), reverse=True):
        if cache.is_dir():
            shutil.rmtree(cache)
    # Wheel installation can record the temporary build wheel's absolute URL.
    for local_metadata in packages.glob("savemyliver-*.dist-info/direct_url.json"):
        local_metadata.unlink()
    # Entry scripts created by wheel installers may embed the temporary build
    # path. The relocatable launcher is the only supported command entry.
    for generated in (packages / "bin", packages / "Scripts", payload / "runtime" / "Scripts"):
        if generated.is_dir():
            shutil.rmtree(generated)
    resource_count = copy_resources(root, payload / "resources", reviewed)
    # Only our adapter; the workshop engine and its Python remain user-installed.
    for name in ("okww_yomori_task.py", "okww_runtime.py", "okww_safety.py",
                 "okww/daily.py", "okww/garden_resume.py", "okww/tacet_guard.py"):
        source = root / "tools" / name
        if source.is_symlink() or not source.resolve().is_relative_to(root.resolve() / "tools"):
            raise ValueError("unsafe OKWW adapter path")
        destination = payload / "okww-tools/tools" / name
        destination.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(source, destination)
    desktop = root / "tools/windows/configure.py"
    if _linked(desktop) or not desktop.resolve().is_relative_to(root.resolve()):
        raise ValueError("unsafe desktop worker")
    shutil.copyfile(desktop, payload / "configure.py")
    shutil.copyfile(root / "LICENSE", payload / "LICENSE")
    shutil.copyfile(root / "tools/release/savemyliver.cmd", payload / "savemyliver.cmd")
    saved = {
        "schema_version": 1,
        "product": "SaveMyLiver",
        "version": version,
        "platform": "windows-x64",
        "python_version": python,
        "source_revision": source_revision,
        "distribution": "local-only" if local_pets is not None else "public",
        "preview": True,
        "resource_count": resource_count,
        "files": payload_files(payload),
    }
    (payload / MANIFEST).write_text(
        json.dumps(saved, ensure_ascii=False, indent=2, sort_keys=True) + "\n", encoding="utf-8"
    )
    # Only remove outputs created by this attempt; never clobber a concurrent build.
    created = []
    try:
        with archive.open("xb") as target:
            created.append(archive)
            with ZipFile(target, "w", ZIP_DEFLATED, compresslevel=6) as archive_out:
                for name in sorted((*saved["files"], MANIFEST)):
                    member = ZipInfo(name, EPOCH)
                    member.compress_type = ZIP_DEFLATED
                    member.external_attr = 0o100644 << 16
                    with (payload / name).open("rb") as source, archive_out.open(member, "w") as stream:
                        shutil.copyfileobj(source, stream)
        with sidecar.open("x", encoding="ascii", newline="\n") as checksums:
            created.append(sidecar)
            checksums.write(f"{digest(archive)}  {archive.name}\n")
    except BaseException:
        for item in reversed(created):
            item.unlink(missing_ok=True)
        raise
    return archive


def verify(payload: Path) -> None:
    manifest = json.loads((payload / MANIFEST).read_text(encoding="utf-8"))
    if manifest.get("schema_version") != 1 or manifest.get("platform") != "windows-x64":
        raise ValueError("unknown bundle manifest")
    if manifest.get("files") != payload_files(payload):
        raise ValueError("bundle file list, size or SHA-256 mismatch")


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    subparsers = parser.add_subparsers(dest="command", required=True)
    stage = subparsers.add_parser("build")
    stage.add_argument("--source", type=Path, required=True)
    stage.add_argument("--payload", type=Path, required=True)
    stage.add_argument("--output", type=Path, required=True)
    stage.add_argument("--python-version", required=True)
    stage.add_argument("--reviewed-image-pack", action="append", default=[])
    stage.add_argument("--local-pets", type=Path, help="Private two-character build only; do not publish")
    read = subparsers.add_parser("verify")
    read.add_argument("--payload", type=Path, required=True)
    args = parser.parse_args()
    if args.command == "verify":
        verify(args.payload.resolve(strict=True))
    else:
        print(build(args.source.resolve(strict=True), args.payload.absolute(),
                    args.output.resolve(), args.python_version, set(args.reviewed_image_pack), args.local_pets))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
