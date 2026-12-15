from __future__ import annotations

import hashlib
import io
import json
from pathlib import Path
from zipfile import ZipFile

import pytest
from PIL import Image, PngImagePlugin

from savemyliver.contributions import maintainer, quarantine

SUBMISSION_ID = "1" * 32

MANIFEST = """id: hsr.review-demo
game: hsr
name: Review Demo
gameplay: interaction
version: 0.0.1
status: candidate
compatibility:
  resolution: [1920, 1080]
  game_version: "1"
execution:
  preferred_backend: savemyliver
  supported_backends: [savemyliver]
entrypoints:
  savemyliver:
    type: graph
    path: graph.yaml
verification:
  required_scene: complete
"""

GRAPH = """entry: done
nodes:
  done:
    match:
      template: marker
      search_xywh: [0, 0, 4, 4]
    action:
      kind: none
    terminal: true
"""


def _archive(path: Path, *, kind="new_activity") -> None:
    image = Image.new("RGB", (4, 4), "red")
    img = io.BytesIO()
    image.save(img, format="PNG")
    template = io.BytesIO()
    metadata = PngImagePlugin.PngInfo()
    metadata.add_text("savemyliver", json.dumps({
        "schema": 1, "event": "hsr.review-demo", "name": "marker",
        "size": [4, 4], "xywh": [0, 0, 4, 4], "source": {}, "status": "candidate",
        "in_pack": True, "rgb_sha256": hashlib.sha256(image.tobytes()).hexdigest(),
    }))
    image.save(template, format="PNG", pnginfo=metadata)
    with ZipFile(path, "w") as z:
        z.writestr("submission.json", json.dumps({
            "schema_version": 1, "kind": kind,
            "activity_id": None if kind == "blocker_feedback" else "hsr.review-demo",
            "summary": "Private reviewer context", "evidence_redacted": True,
            "compatibility": {"game_version": "1", "resolution": [1920, 1080]},
        }))
        z.writestr("evidence/context.json", '{"summary":"Private evidence"}')
        if kind == "blocker_feedback":
            return
        z.writestr("pack/event.yaml", MANIFEST)
        z.writestr("pack/graph.yaml", GRAPH)
        z.writestr("pack/SKILL.md", "# Review demo\n")
        z.writestr("pack/templates/marker.png", template.getvalue())
        z.writestr("pack/fixtures/redacted.png", img.getvalue())
        z.writestr("pack/skills/review.py", 'raise RuntimeError("must not execute contributed code")\n')


@pytest.fixture
def submission(tmp_path):
    root = tmp_path / "quarantine"
    archives = root / "archives"
    records = root / "records"
    archives.mkdir(parents=True)
    records.mkdir()
    archive = archives / (SUBMISSION_ID + ".zip")
    _archive(archive)
    record = records / (SUBMISSION_ID + ".json")

    def index():
        digest = hashlib.sha256(archive.read_bytes()).hexdigest()
        record.write_text(json.dumps({
            "schema_version": 1, "submission_id": SUBMISSION_ID, "status": "pending",
            "token_hash": "never reveal bearer hash", "idempotency_hash": "never reveal idem hash",
            "retry_aliases": ["never reveal alias"],
            "digest": digest, "created_at_ms": 1, "size_bytes": archive.stat().st_size,
            "metadata": quarantine.validate_archive(archive),
        }))
        return digest

    return maintainer.ReviewStore(root), archive, record, index


def test_redacted_reads_and_guarded_transition(submission):
    store, _, record, index = submission
    digest = index()
    row = store.get(SUBMISSION_ID)
    assert row["status"] == "pending" and row["metadata"]["has_code"]
    assert "never reveal" not in json.dumps(row)
    assert store.list("pending") == [row]
    with pytest.raises(ValueError, match="digest differs"):
        store.review(SUBMISSION_ID, "0" * 64, "approved", "reviewed")
    with pytest.raises(ValueError, match="public reason"):
        store.review(SUBMISSION_ID, digest, "approved", "evidence")
    row = store.review(SUBMISSION_ID, digest, "needs_changes", "evidence")
    assert row["review_reason_code"] == "evidence" and row["status"] == "needs_changes"
    stored = json.loads(record.read_text())
    assert stored["token_hash"] == "never reveal bearer hash"
    assert stored["retry_aliases"] == ["never reveal alias"]
    assert stored["review_reason"] == row["review_reason"]
    assert store.list("pending") == []
    with pytest.raises(ValueError, match="already has"):
        store.review(SUBMISSION_ID, digest, "approved", "reviewed")


def test_export_is_opt_in_create_only_and_excludes_private_envelope(submission, tmp_path):
    store, _, _, index = submission
    digest = index()
    target = tmp_path / "draft"
    with pytest.raises(ValueError, match="approved"):
        store.export_draft(SUBMISSION_ID, target)
    assert not target.exists()
    store.review(SUBMISSION_ID, digest, "approved", "reviewed")
    result = store.export_draft(SUBMISSION_ID, target)
    package = target / "event_packs" / "hsr" / "review-demo"
    assert (package / "skills" / "review.py").is_file()
    assert not (package / "fixtures").exists()
    assert not (target / "submission.json").exists()
    assert not (target / "evidence").exists()
    assert "Private" not in (target / "DRAFT-PR.md").read_text()
    receipt = json.loads((target / "EXPORT.json").read_text())
    assert receipt == result
    assert result["archive_sha256"] == digest
    assert result["omitted_fixtures"] == 1
    for name, info in receipt["files"].items():
        assert hashlib.sha256((target / name).read_bytes()).hexdigest() == info["sha256"]
    with pytest.raises(FileExistsError):
        store.export_draft(SUBMISSION_ID, target)
    target = tmp_path / "fixture-review"
    result = store.export_draft(SUBMISSION_ID, target, include_fixtures=True)
    assert result["omitted_fixtures"] == 0
    assert any(name.endswith("/fixtures/redacted.png") for name in result["files"])


def test_export_refuses_mutation_and_feedback(submission, tmp_path):
    store, archive, _, index = submission
    digest = index()
    original = archive.read_bytes()
    archive.write_bytes(original + b"modified")
    with pytest.raises(ValueError, match="integrity"):
        store.review(SUBMISSION_ID, digest, "approved", "reviewed")
    archive.write_bytes(original)
    store.review(SUBMISSION_ID, digest, "approved", "reviewed")
    archive.write_bytes(original[:-1] + bytes([original[-1] ^ 1]))
    with pytest.raises(ValueError, match="integrity"):
        store.export_draft(SUBMISSION_ID, tmp_path / "bad-draft")
    assert not (tmp_path / "bad-draft").exists()

    _archive(archive, kind="blocker_feedback")
    digest = index()
    store.review(SUBMISSION_ID, digest, "approved", "reviewed")
    with pytest.raises(ValueError, match="feedback-only"):
        store.export_draft(SUBMISSION_ID, tmp_path / "feedback-draft")


def test_revalidating_does_not_override_a_concurrent_decision(submission, monkeypatch):
    store, _, _, index = submission
    digest = index()
    verify = store._verified_archive

    def after_read(row):
        store.review(SUBMISSION_ID, digest, "rejected", "duplicate")
        return verify(row)

    monkeypatch.setattr(store, "_verified_archive", after_read)
    with pytest.raises(ValueError, match="already has"):
        store.review(SUBMISSION_ID, digest, "approved", "reviewed")
    assert store.get(SUBMISSION_ID)["status"] == "rejected"


def test_export_will_not_place_public_assets_inside_private_quarantine(submission):
    store, _, _, index = submission
    digest = index()
    store.review(SUBMISSION_ID, digest, "approved", "reviewed")
    with pytest.raises(ValueError, match="outside"):
        store.export_draft(SUBMISSION_ID, store.root / "draft")


def test_cli_list_no_token_material(submission, capsys):
    store, _, _, index = submission
    index()
    assert maintainer.main(["--root", str(store.root), "list"]) == 0
    stdout = capsys.readouterr().out
    assert "never reveal" not in stdout
    assert json.loads(stdout)[0]["submission_id"] == SUBMISSION_ID


def test_private_inspection_verifies_archive_without_exposing_envelope(submission):
    store, archive, _, index = submission
    _archive(archive, kind="blocker_feedback")
    digest = index()
    assert "summary" not in store.get(SUBMISSION_ID)
    info = store.inspect(SUBMISSION_ID)
    assert info == {
        "submission_id": SUBMISSION_ID, "digest": digest, "private": True,
        "summary": "Private reviewer context",
        "compatibility": {"game_version": "1", "resolution": [1920, 1080]},
    }
    archive.write_bytes(archive.read_bytes() + b"modified")
    with pytest.raises(ValueError, match="integrity"):
        store.inspect(SUBMISSION_ID)


def test_queue_pagination_older_than_legacy_limit(submission, capsys):
    store, _, path, index = submission
    index()
    original = json.loads(path.read_text())
    ids = [f"{n:032x}" for n in range(101)]
    path.unlink()
    for n, ident in enumerate(ids):
        row = {**original, "submission_id": ident, "created_at_ms": 1 + n // 2}
        path.with_name(f"{ident}.json").write_text(json.dumps(row), encoding="utf-8")
    assert ids[0] not in {row["submission_id"] for row in store.list(limit=100)}

    prefix = ["--root", str(store.root), "list", "--status", "pending", "--order", "oldest"]
    assert maintainer.main([*prefix, "--limit", "100", "--page"]) == 0
    first = json.loads(capsys.readouterr().out)
    assert [row["submission_id"] for row in first["entries"]] == ids[:-1]
    assert "never reveal" not in json.dumps(first)
    new_id = f"{101:032x}"
    new_row = {**original, "submission_id": new_id, "created_at_ms": 52}
    path.with_name(f"{new_id}.json").write_text(json.dumps(new_row), encoding="utf-8")
    assert maintainer.main([*prefix, "--after", first["next_cursor"]]) == 0
    second = json.loads(capsys.readouterr().out)
    assert [row["submission_id"] for row in second["entries"]] == [ids[-1], new_id]
    assert second["next_cursor"] is None
    with pytest.raises(ValueError, match="Invalid cursor"):
        store.page(status="approved", order="oldest", after=first["next_cursor"])


def test_newest_cursor_crosses_equal_timestamps_after_review(submission):
    store, _, path, index = submission
    digest = index()
    original = json.loads(path.read_text())
    older_id = "0" * 32
    path.with_name(f"{older_id}.json").write_text(
        json.dumps({**original, "submission_id": older_id}), encoding="utf-8",
    )
    first = store.page("pending", 1)
    assert first["entries"][0]["submission_id"] == SUBMISSION_ID
    store.review(SUBMISSION_ID, digest, "approved", "reviewed")
    second = store.page("pending", 1, after=first["next_cursor"])
    assert second["entries"][0]["submission_id"] == older_id
    assert second["next_cursor"] is None


def test_page_limits_do_not_break_legacy_cli(submission, capsys, monkeypatch):
    store, _, path, index = submission
    index()
    original = json.loads(path.read_text())
    path.unlink()

    def add_record(n):
        ident = f"{n:032x}"
        path.with_name(f"{ident}.json").write_text(
            json.dumps({**original, "submission_id": ident, "created_at_ms": n}), encoding="utf-8",
        )
        return ident

    for n in range(20_000):
        add_record(n)
    path.with_name("not-a-submission.json").write_text("not JSON", encoding="utf-8")
    path.with_name(".concurrent-write.tmp").write_text("temporary", encoding="utf-8")
    first = store.page("pending", 1)
    assert first["entries"][0]["created_at_ms"] == 19_999
    second = store.page("pending", 1, after=first["next_cursor"])
    assert second["entries"][0]["created_at_ms"] == 19_998
    latest = add_record(20_000)
    with pytest.raises(ValueError, match="page record limit"):
        store.page("pending", 1)
    with pytest.raises(ValueError, match="page record limit"):
        store.page("approved", 1)
    assert maintainer.main(["--root", str(store.root), "list", "--limit", "1"]) == 0
    entries = json.loads(capsys.readouterr().out)
    assert entries[0]["submission_id"] == latest and "never reveal" not in json.dumps(entries)

    # Use a smaller directory budget to exercise the separate limit without creating 40,001 files.
    monkeypatch.setattr(maintainer, "_PAGE_RECORD_LIMIT", 25_000)
    monkeypatch.setattr(maintainer, "_PAGE_SCAN_LIMIT", 20_002)
    with pytest.raises(ValueError, match="page directory scan limit"):
        store.page("pending", 1)
