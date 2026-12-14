"""Build a reviewable ZIP from a dedicated staging directory, never from a user's profile."""

import hashlib
import io
import json
import os
import re
import stat
import tempfile
from pathlib import Path
from zipfile import ZipFile, ZipInfo

from PIL import Image, PngImagePlugin

from savemyliver.contributions import quarantine as rules
from savemyliver.knowledge.storage import safe_path
from savemyliver.knowledge.ui_templates import mask_uid

_PRIVATE = re.compile(
    r"(?:^|[-._])(?:credentials?|secrets?|tokens?|cookies?|passwords?|profile|auth|logs?|"
    r"config|receipts?|sessions?|account|private)(?:$|[-._])", re.IGNORECASE,
)


def _name(value: str) -> str:
    if (not rules.MEMBER.fullmatch(value) or value.endswith(".")
            or value.split(".")[0].upper() in rules.RESERVED or _PRIVATE.search(value)):
        raise ValueError("invalid or private member name")
    return value


def _read(path: Path, limit: int) -> bytes:
    info = path.lstat()
    if (not stat.S_ISREG(info.st_mode) or info.st_nlink != 1 or info.st_size > limit):
        raise ValueError("linked, special or oversized input")
    with path.open("rb") as stream:
        data = stream.read(limit + 1)
    if len(data) != info.st_size:
        raise ValueError("input changed during preview")
    return data


def _pack_files(source: Path, directory: Path):
    """Fail closed on unreviewed formats rather than silently publishing a partial draft."""
    for child in directory.iterdir():
        path = safe_path(directory, _name(child.name))
        relative = path.relative_to(source)
        parts = relative.parts
        if len(parts) > 8:
            raise ValueError("pack layout too deep")
        if path.is_dir():
            if parts[1] not in rules.PACK_DIRS:
                raise ValueError("unsupported pack directory")
            yield from _pack_files(source, path)
        elif ((len(parts) == 2 and parts[1] in rules.PACK_FILES) or
              (len(parts) > 2 and path.suffix in rules.PACK_DIRS[parts[1]])):
            yield relative.as_posix(), path
        else:
            raise ValueError("unsupported pack file")


def _selection(source: Path, evidence, kind: str) -> dict[str, Path]:
    selected = {}
    pack = safe_path(source, "pack")
    if kind == "blocker_feedback":
        if pack.exists():
            raise ValueError("blocker feedback cannot include a pack")
    else:
        for name, path in _pack_files(source, pack):
            selected[name] = path
            if len(selected) >= rules.MAX_FILES:
                raise ValueError("too many files")
    for item in evidence:
        name = _name(item)
        if Path(name).suffix not in {".json", ".png"} or f"evidence/{name}" in selected:
            raise ValueError("select each sanitized PNG or JSON evidence file by basename once")
        selected[f"evidence/{name}"] = safe_path(source, "evidence", name)
        if len(selected) >= rules.MAX_FILES:
            raise ValueError("too many files")
    return selected


def _clean_png(raw: bytes, *, template: bool) -> bytes:
    """Discard metadata and remask UID strips on approved snapshots, not cropped anchors."""
    tags = PngImagePlugin.PngInfo()
    with Image.open(io.BytesIO(raw), formats=["PNG"]) as image:
        if image.width * image.height > rules.MAX_PIXELS or image.is_animated:
            raise ValueError("expected bounded single-frame PNG")
        if template:
            original = json.loads(image.info["savemyliver"])
            fields = ("schema", "event", "name", "size", "xywh", "status", "in_pack", "rgb_sha256")
            metadata = {field: original[field] for field in fields}
            metadata["source"] = {}
            if "flicker_ratio" in original:
                metadata["flicker_ratio"] = original["flicker_ratio"]
            tags.add_text("savemyliver", json.dumps(metadata, separators=(",", ":")))
        if "A" in image.getbands() or "transparency" in image.info:
            # Converting RGBA directly to RGB would reveal pixels hidden by transparent redactions.
            rgba = image.convert("RGBA")
            rgb = Image.new("RGB", image.size, (24, 24, 28))
            rgb.paste(rgba, mask=rgba.getchannel("A"))
        else:
            rgb = image.convert("RGB")
    if not template:
        rgb = mask_uid(rgb)
    rgb.info.clear()
    buffer = io.BytesIO()
    rgb.save(buffer, format="PNG", pnginfo=tags)
    return buffer.getvalue()


def _member(name: str, path: Path, confirm_redacted: bool) -> bytes:
    if path.suffix == ".png":
        if confirm_redacted is not True:
            raise ValueError("review and confirm redaction of every PNG before preview")
        try:
            return _clean_png(_read(path, rules.MAX_IMAGE), template=name.startswith("pack/templates/"))
        except (Image.DecompressionBombError, SyntaxError, EOFError) as exc:
            raise ValueError("invalid PNG file") from exc
    limit = (rules.MAX_EVIDENCE_JSON if name.startswith("evidence/") else
             rules.MAX_YAML if path.suffix == ".yaml" else rules.MAX_TEXT)
    return _read(path, limit)


def preview(source: Path, output: Path, *, evidence=(), confirm_redacted: bool = False) -> dict:
    """Create one deterministic, independently validated preview. No connection or code execution."""
    source = safe_path(source)
    output = Path(output).absolute()
    if output.resolve().is_relative_to(source.resolve()) or output.suffix.lower() != ".zip":
        raise ValueError("choose a new ZIP outside the staging directory")
    manifest_bytes = _read(safe_path(source, "submission.json"), rules.MAX_EVIDENCE_JSON)
    manifest = json.loads(manifest_bytes)
    if not isinstance(manifest, dict) or manifest.get("kind") not in rules.KINDS:
        raise ValueError("invalid submission manifest")
    selected = _selection(source, evidence, manifest["kind"])
    selected["submission.json"] = source / "submission.json"
    files = []
    with tempfile.TemporaryDirectory() as private:
        draft = Path(private) / "preview.zip"
        with ZipFile(draft, "x") as archive:
            total = 0
            for name, path in sorted(selected.items()):
                raw = manifest_bytes if name == "submission.json" else _member(name, path, confirm_redacted)
                total += len(raw)
                if total > rules.MAX_ARCHIVE:
                    raise ValueError("submission too large")
                # A fixed timestamp and permissions omit machine-specific file metadata.
                info = ZipInfo(name)
                info.create_system = 3
                info.external_attr = 0o100600 << 16
                archive.writestr(info, raw)
                files.append({"path": name, "size": len(raw), "sha256": hashlib.sha256(raw).hexdigest()})
        checked = rules.validate_archive(draft)
        body = _read(draft, rules.MAX_ARCHIVE)
    flags = os.O_WRONLY | os.O_CREAT | os.O_EXCL | getattr(os, "O_BINARY", 0)
    with os.fdopen(os.open(output, flags, 0o600), "wb") as f:
        f.write(body)
    return {**checked, "manifest": manifest, "files": files, "size": len(body),
            "sha256": hashlib.sha256(body).hexdigest(), "uploaded": False, "consent_required": True}


def reviewed_archive(archive: Path, confirm_sha256: str | None = None) -> tuple[bytes, dict]:
    """Validate the very bytes sent, not a pathname the caller can replace during upload."""
    data = _read(safe_path(archive), rules.MAX_ARCHIVE)
    digest = hashlib.sha256(data).hexdigest()
    if confirm_sha256 is not None and digest != confirm_sha256:
        raise ValueError("archive differs from the explicitly approved SHA-256")
    with tempfile.TemporaryDirectory() as private:
        snapshot = Path(private) / "approved.zip"
        snapshot.write_bytes(data)
        checked = rules.validate_archive(snapshot)
    return data, {**checked, "sha256": digest}
