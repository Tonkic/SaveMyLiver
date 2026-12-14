"""Bounded validation of untrusted contributions. Never extract or execute their content."""

from __future__ import annotations

import hashlib
import json
import math
import os
import re
import stat
import struct
from io import BytesIO
from pathlib import Path
from zipfile import ZIP_DEFLATED, ZIP_STORED, BadZipFile, ZipFile
from zlib import crc32, decompressobj
from zlib import error as ZlibError

import yaml
from PIL import Image
from yaml.events import AliasEvent

from savemyliver.catalog.limits import DEFAULT_TRANSFER_BYTES
from savemyliver.catalog.manifest import EventManifest, GraphSpec, is_redirect

MAX_ARCHIVE = DEFAULT_TRANSFER_BYTES
MAX_FILES = 256
MAX_IMAGE = 30 * 1024**2
MAX_PIXELS = 16_000_000
MAX_TEXT = 1024**2
MAX_YAML = 128 * 1024
MAX_EVIDENCE_JSON = 32 * 1024
MAX_RATIO = 200
KINDS = {"new_activity", "activity_fix", "blocker_feedback"}
ACTIVITY_ID = re.compile(r"(?:zzz|ww|ef|hsr)\.[a-z0-9][a-z0-9-]{0,79}\Z")
MEMBER = re.compile(r"[a-zA-Z0-9][a-zA-Z0-9._-]{0,99}\Z")
RESERVED = {"CON", "PRN", "AUX", "NUL", *[f"COM{i}" for i in range(10)],
            *[f"LPT{i}" for i in range(10)]}
PACK_FILES = {"event.yaml", "SKILL.md", "graph.yaml"}
PACK_DIRS = {
    "templates": {".png"}, "fixtures": {".png"}, "boards": {".json"},
    "references": {".md", ".txt", ".json", ".jsonl"},
    "skills": {".py"}, "scripts": {".py"},
}
EVIDENCE_KEYS = {"title", "summary", "step", "result", "observations"}
PRIVATE_KEYS = {
    "uid", "account", "account_id", "account_name", "email", "phone", "password",
    "passwd", "secret", "api_key", "token", "idempotency_key", "access_token", "refresh_token", "authorization", "cookie",
    "frame_id", "run_id", "channel_id", "target_id", "window_id", "evidence_ref", "source_path",
    "file_path", "local_path", "absolute_path", "device_id", "screenshot_path",
}
SECRET = re.compile(
    r"(?i)file://|(?<![a-z0-9])[a-z]:[\\/]|(?<![a-z0-9])\\\\[a-z0-9][a-z0-9._-]+[\\/]"
    r"|(?<![:a-z0-9])/(?:Users|home|private/var|tmp|mnt|workspace)(?:/|\\)"
    r"|\b(?:bearer\s+[a-z0-9._-]{8,}|sk-(?:proj-)?[a-z0-9_-]{12,}"
    r"|gh[pousr]_[a-z0-9_]{12,}|github_pat_[a-z0-9_]{12,}|AKIA[A-Z0-9]{16})\b"
    r"|-----BEGIN [^-\r\n]{0,24}PRIVATE KEY-----"
    r"|\b(?:uid|account[_ -]?id)\s*[:：=]\s*[\"']?\d{6,}"
    r"|\b(?:password|passwd|api[_ -]?key|client[_ -]?secret|(?:access[_ -]?)?token)\s*[:：=]\s*[^\s\"']{6,}"
    r"|(?:password|passwd|api[_ -]?key|client[_ -]?secret)\s*[:：=]\s*[\"'][^\"'\r\n]{4,}"
    r"|\b[A-Z0-9._%+-]+@[A-Z0-9.-]+\.[A-Z]{2,}\b"
)


class ArchiveRejected(ValueError):
    """An expected admission failure with a deliberately generic public error code."""

    def __init__(self, code: str) -> None:
        self.code = code
        super().__init__(code)


def _reject(code):
    raise ArchiveRejected(code)


def _privacy(text):
    if any((ord(ch) < 32 and ch not in "\t\r\n") or
           0x7F <= ord(ch) <= 0x9F or 0xD800 <= ord(ch) <= 0xDFFF or
           ch in "\u202a\u202b\u202d\u202e\u2066\u2067\u2068\u2069" for ch in text):
        _reject("invalid_text")
    if SECRET.search(text):
        _reject("possible_private_content")


def _walk(value):
    pending = [(value, 0)]
    count = 0
    while pending:
        item, depth = pending.pop()
        count += 1
        if count > 100_000 or depth > 32:
            _reject("document_too_complex")
        if isinstance(item, str):
            _privacy(item)
        elif isinstance(item, dict):
            for key, child in item.items():
                if not isinstance(key, str):
                    _reject("invalid_document")
                if key.strip().lower().replace("-", "_").replace(" ", "_") in PRIVATE_KEYS:
                    _reject("possible_private_content")
                _privacy(key)
                pending.append((child, depth + 1))
        elif isinstance(item, list):
            pending.extend((child, depth + 1) for child in item)


def _json(raw):
    def pairs(items):
        result = {}
        for key, value in items:
            if key in result:
                _reject("invalid_document")
            result[key] = value
        return result

    def finite_float(text):
        value = float(text)
        if not math.isfinite(value):
            _reject("invalid_document")
        return value

    result = json.loads(raw, object_pairs_hook=pairs, parse_float=finite_float,
                        parse_constant=lambda _: _reject("invalid_document"))
    _walk(result)
    return result


class _BoundedYaml(yaml.SafeLoader):
    def __init__(self, stream):
        super().__init__(stream)
        self.depth = self.entries = 0

    def compose_node(self, parent, index):
        self.depth += 1
        self.entries += 1
        event = self.peek_event()
        if (self.depth > 32 or self.entries > 24_000 or isinstance(event, AliasEvent) or
                getattr(event, "anchor", None) is not None or getattr(event, "tag", None) is not None):
            _reject("invalid_document")
        try:
            return super().compose_node(parent, index)
        finally:
            self.depth -= 1

    def construct_mapping(self, node, deep=False):
        values = {}
        for key_node, value_node in node.value:
            key = self.construct_object(key_node, deep=deep)
            if not isinstance(key, str) or key in values:
                _reject("invalid_document")
            values[key] = self.construct_object(value_node, deep=deep)
        return values


def _yaml(raw):
    value = yaml.load(raw, Loader=_BoundedYaml)
    _walk(value)
    return value


def _name(name, directory=False):
    parts = name.removesuffix("/").split("/")
    if len(parts) > 8 or len(name) > 200:
        _reject("invalid_member_path")
    for part in parts:
        if (not MEMBER.fullmatch(part) or part.endswith(".") or part.split(".")[0].upper() in RESERVED):
            _reject("invalid_member_path")
        _privacy(part)
    root, tail = parts[0], parts[1:]
    if not directory:
        if parts == ["submission.json"]:
            return parts
        if root == "evidence" and len(tail) == 1 and Path(tail[0]).suffix in {".png", ".json"}:
            return parts
        if root == "pack" and len(tail) == 1 and tail[0] in PACK_FILES:
            return parts
        if root == "pack" and len(tail) >= 2 and Path(tail[-1]).suffix in PACK_DIRS.get(tail[0], set()):
            return parts
    elif (root == "pack" and (not tail or tail[0] in PACK_DIRS)) or parts == ["evidence"]:
        return parts
    _reject("unsupported_member")


def _template_metadata(meta, template_name, image):
    required = {"schema", "event", "name", "size", "xywh", "source", "status", "in_pack", "rgb_sha256"}
    if not isinstance(meta, dict) or not required <= meta.keys() or meta.keys() - required - {"flicker_ratio"}:
        _reject("invalid_template_metadata")
    if (type(meta["schema"]) is not int or meta["schema"] != 1 or meta["source"] != {} or
            meta["in_pack"] is not True or meta["status"] != "candidate" or meta["name"] != template_name or
            not isinstance(meta["event"], str) or not ACTIVITY_ID.fullmatch(meta["event"])):
        _reject("invalid_template_metadata")
    size, crop = meta["size"], meta["xywh"]
    if (not isinstance(size, list) or len(size) != 2 or any(type(n) is not int or not 1 <= n <= 8192 for n in size)
            or not isinstance(crop, list) or len(crop) != 4 or any(type(n) is not int or n < 0 for n in crop)):
        _reject("invalid_template_metadata")
    x, y, w, h = crop
    if (not 4 <= w <= 512 or not 4 <= h <= 512 or (w, h) != image.size or
            x + w > size[0] or y + h > size[1]):
        _reject("invalid_template_metadata")
    if hashlib.sha256(image.convert("RGB").tobytes()).hexdigest() != meta["rgb_sha256"]:
        _reject("invalid_template_metadata")
    if "flicker_ratio" in meta:
        flicker = meta["flicker_ratio"]
        if type(flicker) not in {float, int} or not 0 <= flicker <= 1:
            _reject("invalid_template_metadata")
    return meta["event"]


def _png(raw, template_name=None):
    if not raw.startswith(b"\x89PNG\r\n\x1a\n"):
        _reject("invalid_png")
    offset, chunks, data_seen, end_seen = 8, 0, False, False
    metadata = None
    decoder = decompressobj()
    expected_pixels = inflated = 0
    while offset + 12 <= len(raw):
        length, name = struct.unpack_from(">I4s", raw, offset)
        end = offset + 8 + length
        chunks += 1
        if chunks > 4096 or end + 4 > len(raw):
            _reject("invalid_png")
        if name == b"tEXt" and template_name and metadata is None and length <= 2048:
            tag, sep, payload = raw[offset+8:end].partition(b"\x00")
            if tag != b"savemyliver" or not sep:
                _reject("png_metadata_or_extension")
            metadata = _json(payload.decode("ascii"))
            if not isinstance(metadata, dict):
                _reject("invalid_template_metadata")
        elif name not in {b"IHDR", b"PLTE", b"tRNS", b"IDAT", b"IEND"}:
            _reject("png_metadata_or_extension")
        if chunks == 1:
            if name != b"IHDR" or length != 13:
                _reject("invalid_png")
            w, h, depth, color, compression, filter_method, interlace = struct.unpack_from(
                ">IIBBBBB", raw, offset + 8,
            )
            if not 1 <= w <= 8192 or not 1 <= h <= 8192 or w * h > MAX_PIXELS:
                _reject("png_size_limit")
            # Clients normalize images to ordinary non-interlaced 8-bit PNG, so
            # exact inflated length is known without retaining any pixel buffer.
            channels = {0: 1, 2: 3, 3: 1, 4: 2, 6: 4}.get(color)
            if channels is None or depth != 8 or compression or filter_method or interlace:
                _reject("unsupported_png_format")
            expected_pixels = (1 + w * channels) * h
        elif name == b"IHDR":
            _reject("invalid_png")
        expected, = struct.unpack_from(">I", raw, end)
        if crc32(memoryview(raw)[offset+4:end]) != expected:
            _reject("invalid_png")
        if name == b"IDAT":
            incoming = memoryview(raw)[offset+8:end]
            while incoming:
                payload = decoder.decompress(incoming, min(256 * 1024, expected_pixels - inflated + 1))
                inflated += len(payload)
                if decoder.unused_data or inflated > expected_pixels:
                    _reject("invalid_png")
                incoming = decoder.unconsumed_tail
        offset = end + 4
        data_seen |= name == b"IDAT"
        if name == b"IEND":
            end_seen = length == 0
            break
    if (not data_seen or not end_seen or offset != len(raw) or
            not decoder.eof or inflated != expected_pixels):
        _reject("invalid_png")
    # Signature/chunk validation alone does not validate compressed pixel data.
    try:
        with Image.open(BytesIO(raw)) as image:
            if image.format != "PNG":
                _reject("invalid_png")
            image.load()
            if template_name:
                return _template_metadata(metadata, template_name, image)
    except (OSError, SyntaxError):
        _reject("invalid_png")


def _submission(value):
    if (not isinstance(value, dict) or
            not {"schema_version", "kind", "activity_id", "summary"} <= value.keys() or
            value.keys() - {"schema_version", "kind", "activity_id", "summary",
                            "compatibility", "evidence_redacted"}):
        _reject("invalid_submission")
    if type(value["schema_version"]) is not int or value["schema_version"] != 1:
        _reject("invalid_submission")
    kind, ident, summary = value["kind"], value["activity_id"], value["summary"]
    if not isinstance(kind, str) or kind not in KINDS:
        _reject("invalid_submission")
    if ident is not None:
        if not isinstance(ident, str) or not ACTIVITY_ID.fullmatch(ident):
            _reject("invalid_submission")
    elif kind != "blocker_feedback":
        _reject("invalid_submission")
    if not isinstance(summary, str) or not summary.strip() or len(summary) > 2000:
        _reject("invalid_submission")
    if "evidence_redacted" in value and value["evidence_redacted"] is not True:
        _reject("invalid_submission")
    if "compatibility" in value:
        compat = value["compatibility"]
        if not isinstance(compat, dict) or compat.keys() - {"game_version", "resolution", "notes"}:
            _reject("invalid_submission")
        for key, max_len in {"game_version": 64, "notes": 500}.items():
            if key in compat and (not isinstance(compat[key], str) or len(compat[key]) > max_len):
                _reject("invalid_submission")
        res = compat.get("resolution")
        if "resolution" in compat and (not isinstance(res, list) or len(res) != 2
                or any(type(dim) is not int or not 1 <= dim <= 8192 for dim in res)):
            _reject("invalid_submission")
    return kind, ident


def _evidence(value):
    if not isinstance(value, dict) or not value or value.keys() - EVIDENCE_KEYS:
        _reject("invalid_evidence")
    for key, item in value.items():
        if isinstance(item, str) and len(item) <= 3000:
            continue
        if key == "observations" and isinstance(item, list) and len(item) <= 20 and all(
            isinstance(entry, str) and len(entry) <= 1000 for entry in item
        ):
            continue
        _reject("invalid_evidence")


def _zip_layout(stream, archive, infos, size):
    # Reject optional ZIP comments, extra headers, embedded prefixes and trailing payloads.
    # This intentionally accepts only plain seekable 32-bit ZIPs emitted by the client.
    stream.seek(size - 22)
    record = stream.read(22)
    sig, disk, center_disk, here, total, count, start, comment = struct.unpack("<4s4H2LH", record)
    if (sig != b"PK\x05\x06" or disk or center_disk or here != total or total != len(infos)
            or comment or start != archive.start_dir or start + count != size - 22):
        _reject("invalid_zip_layout")
    offset = 0
    for info in sorted(infos, key=lambda member: member.header_offset):
        if info.header_offset != offset or info.extra or info.comment:
            _reject("invalid_zip_layout")
        stream.seek(offset)
        fields = struct.unpack("<4s5H3L2H", stream.read(30))
        sig, _, flags, method, _, _, crc, compressed, plain, name_len, extra_len = fields
        if (sig != b"PK\x03\x04" or flags != info.flag_bits or flags & ~0x800
                or method != info.compress_type or crc != info.CRC
                or compressed != info.compress_size or plain != info.file_size or extra_len):
            _reject("invalid_zip_layout")
        offset += 30 + name_len + compressed
    if offset != start:
        _reject("invalid_zip_layout")


def _validate(stream, size):
    with ZipFile(stream) as archive:
        infos = archive.infolist()
        if not 1 <= len(infos) <= MAX_FILES:
            _reject("member_count_limit")
        _zip_layout(stream, archive, infos, size)
        names, prefixes, entries, yaml_data = {}, {}, {}, {}
        template_owners = []
        total = evidence_count = 0
        submission = None
        for info in infos:
            path = info.filename
            directory = info.is_dir()
            mode = stat.S_IFMT(info.external_attr >> 16)
            if mode not in (0, stat.S_IFDIR if directory else stat.S_IFREG) or info.external_attr & 0x400:
                _reject("unsupported_member_type")
            if info.orig_filename != path or info.compress_type not in {ZIP_STORED, ZIP_DEFLATED}:
                _reject("unsupported_member_type")
            parts = _name(path, directory)
            folded = "/".join(parts).casefold()
            if folded in names:
                _reject("duplicate_member")
            names[folded] = directory
            for end in range(1, len(parts) + 1):
                part = "/".join(parts[:end])
                if prefixes.setdefault(part.casefold(), part) != part:
                    _reject("duplicate_member")
            if directory:
                if info.file_size:
                    _reject("unsupported_member_type")
                continue
            total += info.file_size
            if total > MAX_ARCHIVE or info.file_size > MAX_RATIO * max(1, info.compress_size):
                _reject("archive_size_limit")
            image = path.endswith(".png")
            yaml_file = path.endswith(".yaml")
            evidence = parts[0] == "evidence"
            cap = (MAX_IMAGE if image else MAX_YAML if yaml_file else
                   MAX_EVIDENCE_JSON if evidence or path == "submission.json" else MAX_TEXT)
            if info.file_size > cap:
                _reject("member_size_limit")
            with archive.open(info) as member:
                raw = member.read(cap + 1)
            if len(raw) != info.file_size:
                _reject("invalid_member_length")
            if evidence or path.startswith("pack/fixtures/"):
                evidence_count += 1
            if image:
                template = Path(parts[-1]).stem if path.startswith("pack/templates/") else None
                result = _png(raw, template)
                if result is not None:
                    template_owners.append(result)
            else:
                content = raw.decode("utf-8")
                _privacy(content)
                if yaml_file:
                    yaml_data[path] = _yaml(content)
                elif path.endswith(".json"):
                    value = _json(content)
                    if path == "submission.json":
                        submission = value
                    elif evidence:
                        _evidence(value)
                elif path.endswith(".jsonl"):
                    for line in content.splitlines():
                        if line.strip():
                            _json(line)
            entries[path] = None
        for path in names:
            if any(names.get(path.rsplit("/", i)[0]) is False for i in range(1, path.count("/") + 1)):
                _reject("duplicate_member")
        kind, ident = _submission(submission)
        if any(owner != ident for owner in template_owners):
            _reject("activity_identity_mismatch")
        if evidence_count and submission.get("evidence_redacted") is not True:
            _reject("evidence_redaction_not_confirmed")
        has_pack = any(path.startswith("pack/") for path in entries)
        if kind == "blocker_feedback":
            if has_pack:
                _reject("invalid_pack_layout")
        else:
            if "pack/event.yaml" not in yaml_data or "pack/SKILL.md" not in entries:
                _reject("invalid_pack_layout")
            manifest = EventManifest.model_validate(yaml_data["pack/event.yaml"])
            if manifest.id != ident:
                _reject("activity_identity_mismatch")
            allowed = {"graph": ".yaml", "pipeline": ".json", "python": ".py"}
            for entry in manifest.entrypoints.values():
                path = "pack/" + entry.path
                if (path not in entries or entry.type not in allowed or
                        not path.endswith(allowed[entry.type]) or path == "pack/event.yaml"):
                    _reject("invalid_pack_layout")
                if entry.type == "graph":
                    graph = GraphSpec.model_validate(yaml_data[path])
                    for node in graph.nodes.values():
                        template = node.match.template
                        if ("pack/templates/" + template + ".png" not in entries and
                                "pack/templates/" + template not in entries):
                            _reject("invalid_pack_layout")
                        if node.action.kind == "skill":
                            module = node.action.call.split(":", 1)[0].strip()
                            if "pack/" + module not in entries:
                                _reject("invalid_pack_layout")
        return {"schema_version": 1, "kind": kind, "activity_id": ident,
                "file_count": len(entries), "evidence_count": evidence_count,
                "has_code": any(path.endswith(".py") for path in entries)}


def validate_archive(path: Path) -> dict:
    """Return only safe counts/IDs; failures intentionally exclude uploaded filenames and prose."""
    path = Path(path)
    try:
        if is_redirect(path):
            _reject("invalid_archive")
        with path.open("rb") as stream:
            metadata = os.fstat(stream.fileno())
            if not stat.S_ISREG(metadata.st_mode) or not 22 <= metadata.st_size <= MAX_ARCHIVE:
                _reject("archive_size_limit")
            return _validate(stream, metadata.st_size)
    except ArchiveRejected:
        raise
    except (OSError, EOFError, RuntimeError, SyntaxError, TypeError, ValueError, KeyError, struct.error,
            RecursionError, BadZipFile, yaml.YAMLError, ZlibError):
        raise ArchiveRejected("invalid_archive_or_document") from None
