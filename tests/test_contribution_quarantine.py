import hashlib
import json
import stat
from io import BytesIO
from pathlib import Path
from zipfile import ZIP_DEFLATED, ZipFile, ZipInfo

import pytest
from PIL import Image, PngImagePlugin

from savemyliver.contributions.quarantine import ArchiveRejected, validate_archive

BASE = {
    "schema_version": 1, "kind": "blocker_feedback", "activity_id": None,
    "summary": "演示中，按钮没有变化。",
}


def _write(tmp_path, files, *, submission=None, compression=0):
    dest = tmp_path / "incoming.part"
    with ZipFile(dest, "w", compression=compression) as archive:
        if submission is not None:
            archive.writestr("submission.json", json.dumps(submission))
        for name, data in files.items():
            archive.writestr(name, data)
    return dest


def _png(metadata=None):
    stream = BytesIO()
    pnginfo = None
    if metadata:
        pnginfo = PngImagePlugin.PngInfo()
        for k, v in metadata.items():
            pnginfo.add_text(k, v)
    Image.new("RGB", (8, 8), (21, 30, 45)).save(stream, format="PNG", pnginfo=pnginfo)
    return stream.getvalue()


def _pack():
    source = Path(__file__).resolve().parents[1] / "event_packs/hsr/example-event"
    return {f"pack/{file.relative_to(source).as_posix()}": file.read_bytes()
            for file in source.rglob("*") if file.is_file() and file.suffix != ".pyc"}


def test_admission_reports_only_non_prose_fields(tmp_path):
    path = _write(tmp_path, {
        "evidence/01.png": _png(),
        "evidence/02.json": '{"observations":["button absent"],"step":"start"}',
    }, submission={**BASE, "evidence_redacted": True})
    report = validate_archive(path)
    assert report == {
        "schema_version": 1, "kind": "blocker_feedback", "activity_id": None,
        "file_count": 3, "evidence_count": 2, "has_code": False,
    }


def test_pack_is_validated_without_importing_any_uploaded_python(tmp_path):
    pack = _pack()
    pack["pack/scripts/policy.py"] = "raise RuntimeError('execution would fail')\n"
    archive = _write(tmp_path, pack, submission={
        **BASE, "kind": "new_activity", "activity_id": "hsr.example-event",
    })
    result = validate_archive(archive)
    assert result["has_code"] and result["activity_id"] == "hsr.example-event"
    assert tuple(tmp_path.iterdir()) == (archive,)


def _template():
    return {
        "schema": 1, "event": "hsr.example-event", "name": "fixture", "size": [1920, 1080],
        "xywh": [20, 20, 8, 8], "source": {}, "status": "candidate", "in_pack": True,
        "rgb_sha256": hashlib.sha256(bytes([21, 30, 45]) * 64).hexdigest(),
    }


def test_template_only_allows_required_sanitized_metadata(tmp_path):
    pack = _pack()
    ident = {**BASE, "kind": "activity_fix", "activity_id": "hsr.example-event"}
    name = "pack/templates/fixture.png"
    pack[name] = _png({"savemyliver": json.dumps(_template())})
    assert validate_archive(_write(tmp_path, pack, submission=ident))["has_code"]
    for edited in (
        {**_template(), "source": {"visitor": "example"}},
        {**_template(), "rgb_sha256": "a" * 64},
        {**_template(), "event": "zzz.other"},
    ):
        pack[name] = _png({"savemyliver": json.dumps(edited)})
        with pytest.raises(ArchiveRejected):
            validate_archive(_write(tmp_path, pack, submission=ident))
    pack[name] = _png({"savemyliver": json.dumps(_template()), "Comment": "no"})
    with pytest.raises(ArchiveRejected, match="png_metadata"):
        validate_archive(_write(tmp_path, pack, submission=ident))


@pytest.mark.parametrize("name", [
    "../private.txt", "evidence/../private.json", "C:/secret.png", "evidence/a.PNG",
    "evidence/AUX.png", "evidence/private.json:stream", "pack/dll/helper.dll", "other.png",
])
def test_reject_unsafe_or_unapproved_paths(tmp_path, name):
    path = _write(tmp_path, {name: "bad"}, submission=BASE)
    with pytest.raises(ArchiveRejected) as exc:
        validate_archive(path)
    assert name not in str(exc.value)


@pytest.mark.parametrize("files,expect", [
    ({"evidence/image.png": _png()}, "evidence_redaction_not_confirmed"),
    ({"evidence/image.png": _png({"Comment": "private"})}, "png_metadata_or_extension"),
    ({"evidence/step.json": '{"title":"ok","frame_id":"temporary"}'}, "possible_private_content"),
    ({"evidence/step.json": '{"title":"ok","app":"not allowed"}'}, "invalid_evidence"),
    ({"evidence/step.json": '{"title":"C:/Users/marker/private"}'}, "possible_private_content"),
])
def test_evidence_privacy(tmp_path, files, expect):
    with pytest.raises(ArchiveRejected, match=expect):
        validate_archive(_write(tmp_path, files, submission=BASE))


def test_reject_credentials_ids_and_yaml_aliases_without_content_in_error(tmp_path):
    for text in ("UID: 123456789", "Bearer xyzVeryPrivateString", "/home/marker/private", "password: hunter2", "token=abc123456"):
        with pytest.raises(ArchiveRejected, match="possible_private_content") as exc:
            validate_archive(_write(tmp_path, {}, submission={**BASE, "summary": text}))
        assert text not in str(exc.value)
    pack = _pack()
    pack["pack/event.yaml"] = "id: &alias test\nother: *alias"
    with pytest.raises(ArchiveRejected, match="invalid_document"):
        validate_archive(_write(tmp_path, pack, submission={
            **BASE, "kind": "new_activity", "activity_id": "hsr.example-event",
        }))


def test_reject_links_collisions_bombs_zip_comments_and_tails(tmp_path):
    link = ZipInfo("evidence/link.png")
    link.create_system = 3
    link.external_attr = (stat.S_IFLNK | 0o777) << 16
    with pytest.raises(ArchiveRejected, match="unsupported_member_type"):
        validate_archive(_write(tmp_path, {link: "file"}, submission=BASE))
    with pytest.raises(ArchiveRejected, match="duplicate_member"):
        validate_archive(_write(tmp_path, {
            "evidence/a.json": '{"title":"test"}', "evidence/A.json": '{"title":"test"}',
        }, submission=BASE))
    bomb = {"evidence/a.json": '{"title":"' + "a"*30000 + '"}'}
    with pytest.raises(ArchiveRejected, match="archive_size_limit"):
        validate_archive(_write(tmp_path, bomb, submission=BASE, compression=ZIP_DEFLATED))
    path = _write(tmp_path, {}, submission=BASE)
    path.write_bytes(path.read_bytes() + b"private trailing content")
    with pytest.raises(ArchiveRejected, match="invalid_zip_layout"):
        validate_archive(path)
    with ZipFile(path, "w") as archive:
        archive.writestr("submission.json", json.dumps(BASE))
        archive.comment = b"hidden comment"
    with pytest.raises(ArchiveRejected, match="invalid_zip_layout"):
        validate_archive(path)


def test_reject_data_hidden_after_png_pixel_stream(tmp_path):
    import struct
    from zlib import crc32

    original = _png()
    first = original.index(b"IDAT") - 4
    amount, = struct.unpack_from(">I", original, first)
    start, end = first + 8, first + 8 + amount
    payload = original[start:end] + b"extra"
    chunk = b"IDAT" + payload
    modified = (original[:first] + struct.pack(">I", len(payload)) + chunk
                + struct.pack(">I", crc32(chunk)) + original[end+4:])
    path = _write(tmp_path, {"evidence/01.png": modified},
                  submission={**BASE, "evidence_redacted": True})
    with pytest.raises(ArchiveRejected, match="invalid_png"):
        validate_archive(path)
