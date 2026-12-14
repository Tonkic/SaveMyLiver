"""Build deterministic reviewed activity ZIPs and a catalog, without uploading anything."""

from __future__ import annotations

import argparse
import hashlib
import shutil
import stat
import tempfile
from pathlib import Path
from zipfile import ZIP_DEFLATED, ZipFile, ZipInfo

from savemyliver.catalog.distribution import (
    GITHUB,
    MAX_CONTENT,
    MAX_FILES,
    MAX_MEMBER,
    Catalog,
    Release,
    _member_parts,
)
from savemyliver.catalog.manifest import load_package
from savemyliver.knowledge.evidence import atomic_write, json_bytes


def build_entry(source: Path, output: Path, tag: str, minimum: str, maximum: str | None,
                *, mirrors=(), gitee_attachment_id=None):
    manifest, _ = load_package(source)
    filename = f"{manifest.id}-{manifest.version}.zip"
    url = f"{GITHUB}{tag}/{filename}"
    target = output / filename
    if target.exists():
        raise ValueError(f"refusing to replace versioned activity archive {filename}")
    members = [
        p for p in source.rglob("*") if p.is_file()
        and "__pycache__" not in p.relative_to(source).parts
        and ".locks" not in p.relative_to(source).parts and p.suffix != ".pyc"
    ]
    if len(members) > MAX_FILES:
        raise ValueError("activity package has too many files")
    with tempfile.TemporaryDirectory(dir=output, prefix=".pack-") as temporary:
        staged = Path(temporary) / "activity.zip"
        names = {}
        total = 0
        with ZipFile(staged, "w", compression=ZIP_DEFLATED) as archive:
            for file in sorted(members, key=lambda path: path.relative_to(source).as_posix()):
                name = file.relative_to(source).as_posix()
                parts = _member_parts(name)
                for end in range(1, len(parts) + 1):
                    prefix = "/".join(parts[:end])
                    if names.setdefault(prefix.casefold(), prefix) != prefix:
                        raise ValueError("case-colliding activity paths")
                size = file.stat().st_size
                total += size
                if size > MAX_MEMBER or total > MAX_CONTENT:
                    raise ValueError("activity resources exceed extraction limits")
                info = ZipInfo(name)
                info.create_system = 3
                info.external_attr = (stat.S_IFREG | 0o644) << 16
                info.compress_type = ZIP_DEFLATED
                with file.open("rb") as original, archive.open(info, "w") as packaged:
                    shutil.copyfileobj(original, packaged)
        with staged.open("rb") as stream:
            digest = hashlib.file_digest(stream, "sha256").hexdigest()
        entry = Release(event_id=manifest.id, name=manifest.name, version=manifest.version,
                        status=manifest.status, compatibility=manifest.compatibility,
                        min_runtime=minimum, max_runtime=maximum,
                        url=url, sha256=digest, size=staged.stat().st_size,
                        mirrors=list(mirrors), gitee_attachment_id=gitee_attachment_id)
        with target.open("xb") as stream, staged.open("rb") as zipped:
            shutil.copyfileobj(zipped, stream)
    return entry


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--tag", required=True, help="official GitHub release tag used by asset URLs")
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--min-runtime", required=True)
    parser.add_argument("--max-runtime")
    parser.add_argument("--gitee", action="store_true", help="declare an official same-tag Gitee ZIP mirror")
    parser.add_argument("--gitee-attachment-id", type=int,
                        help="pin the official Gitee attachment instead of the tag route (single pack)")
    parser.add_argument("--lanzou", action="store_true", help="declare a manual browser download, never a URL")
    parser.add_argument("--previous", type=Path, help="earlier catalog checked by the maintainer")
    parser.add_argument("packages", type=Path, nargs="+", help="explicitly reviewed event pack roots")
    args = parser.parse_args(argv)
    if args.gitee_attachment_id is not None and (
            not args.gitee or len(args.packages) != 1 or not 1 <= args.gitee_attachment_id < 10**19):
        parser.error("--gitee-attachment-id requires --gitee, one package and a positive ID")
    mirrors = [name for name in ("gitee", "lanzou") if getattr(args, name)]
    args.output.mkdir(parents=True, exist_ok=True)
    if (args.output / "catalog.json").exists():
        parser.error("refusing to replace an existing output catalog")
    previous = Catalog.model_validate_json(args.previous.read_bytes()).releases if args.previous else []
    created = [build_entry(path, args.output, args.tag, args.min_runtime, args.max_runtime,
                           mirrors=mirrors, gitee_attachment_id=args.gitee_attachment_id)
               for path in args.packages]
    catalog = Catalog(schema_version=1, releases=previous + created)
    # Preserve the original v1 representation for GitHub-only consumers.
    document = catalog.model_dump()
    for release in document["releases"]:
        if not release["mirrors"]:
            del release["mirrors"]
        if release["gitee_attachment_id"] is None:
            del release["gitee_attachment_id"]
    raw = json_bytes(document)
    atomic_write(args.output / "catalog.json", raw)
    digest = hashlib.sha256(raw).hexdigest()
    atomic_write(args.output / "catalog.sha256", (digest + "\n").encode())
    print(f"catalog.json SHA-256: {digest}; publish trust pin through a trusted channel.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
