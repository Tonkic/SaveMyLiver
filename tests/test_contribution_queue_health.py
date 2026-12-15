"""Read-only operator diagnostics with real private queue fixtures."""

import json
import subprocess
import sys

import pytest

from savemyliver.contributions.gateway import GatewayServer, Limits, Store
from savemyliver.contributions.mail_ingest import init_root
from savemyliver.contributions.queue_health import inspect_queue

META = {
    "schema_version": 1, "kind": "blocker_feedback", "activity_id": None,
    "file_count": 1, "evidence_count": 0, "has_code": False,
}


def test_empty_and_full_quota_use_actual_record_headroom(tmp_path):
    store = Store(tmp_path / "HTTP", Limits())
    empty = inspect_queue(store.root, "http", quota_bytes=100_000_000)
    assert empty["status"] == "ok" and empty["committed_charge_bytes"] == 0
    assert empty["max_next_upload_bytes_before_reservations"] == 100_000_000 - 1_048_576
    mail = init_root(tmp_path / "mail")
    assert inspect_queue(mail, "mail")["max_next_upload_bytes_before_reservations"] == 100_000_000
    assert not (mail / "records").exists() and not (mail / "archives").exists()

    archive = store.root / "incoming" / "test.part"
    archive.write_bytes(b"fixture")
    ident, _ = store.commit(staging=archive, length=7, digest="a" * 64, metadata=META,
                            token_hash="c" * 64, idempotency_hash="d" * 64)
    full = inspect_queue(store.root, "http", record_limit=1)
    assert full["counts"]["pending"] == 1 and full["oldest_pending_seconds"] >= 0
    assert full["committed_charge_bytes"] == 7 + 1_048_576
    assert full["max_next_upload_bytes_before_reservations"] == 0
    assert ident not in json.dumps(full)


def test_cli_reports_only_aggregates_and_never_repairs_records(tmp_path):
    root = tmp_path / "private queue"
    Store(root, Limits())
    ident, other = "a" * 32, "b" * 32
    record = root / f"records/{ident}.json"
    record.write_text(json.dumps({
        "schema_version": 1, "submission_id": ident, "status": "pending",
        "size_bytes": 5, "created_at_ms": 1, "metadata": {**META, "summary": "private note"},
        "token_hash": "c" * 64, "idempotency_hash": "d" * 64, "digest": "e" * 64,
    }), encoding="utf-8")
    orphan = root / f"archives/{other}.zip"
    orphan.write_bytes(b"not opened or removed")
    before = {path.relative_to(root): path.read_bytes() for path in root.rglob("*") if path.is_file()}
    result = subprocess.run(
        [sys.executable, "-I", "-m", "savemyliver.contributions.queue_health", "--root", str(root), "--channel", "http"],
        check=False, capture_output=True, encoding="utf-8", timeout=20,
    )
    assert result.returncode == 1
    state = json.loads(result.stdout)
    assert state["status"] == "inconsistent"
    assert state["problems"]["missing_archives"] == state["problems"]["orphan_archives"] == 1
    assert state["max_next_upload_bytes_before_reservations"] is None
    assert all(secret not in result.stdout for secret in (ident, other, "private note", str(root)))
    assert before == {path.relative_to(root): path.read_bytes() for path in root.rglob("*") if path.is_file()}

def test_rejects_bad_http_marker_and_incomplete_receipt_record(tmp_path):
    Store(tmp_path, Limits())
    marker = tmp_path / "http-quarantine"
    marker.write_bytes(b"not an HTTP queue")
    with pytest.raises(ValueError, match="invalid_queue_layout"):
        inspect_queue(tmp_path, "http")
    marker.unlink()  # Legacy HTTP roots have no marker.
    ident = "f" * 32
    (tmp_path / f"records/{ident}.json").write_text(json.dumps({
        "schema_version": 1, "submission_id": ident, "status": "pending",
        "size_bytes": 5, "created_at_ms": 1, "metadata": META, "digest": "a" * 64,
    }), encoding="utf-8")
    (tmp_path / f"archives/{ident}.zip").write_bytes(b"12345")
    state = inspect_queue(tmp_path, "http")
    assert state["status"] == "inconsistent" and state["problems"]["invalid_records"] == 1
    assert state["max_next_upload_bytes_before_reservations"] is None


def test_rejects_mixed_or_foreign_legacy_queue(tmp_path):
    mail = init_root(tmp_path / "mail")
    (mail / "http-quarantine").write_bytes(b"SaveMyLiver HTTP quarantine v1\n")
    with pytest.raises(ValueError, match="wrong_queue_channel_or_layout"):
        inspect_queue(mail, "mail")
    http = Store(tmp_path / "legacy-http", Limits()).root
    (http / "records/catalog.json").write_text("{}", encoding="utf-8")
    with pytest.raises(ValueError, match="invalid_queue_layout"):
        inspect_queue(http, "http")


@pytest.mark.parametrize("marked", [True, False])
def test_diagnostics_and_gateway_reject_same_invalid_http_layout_without_changes(tmp_path, marked):
    root = tmp_path / "invalid-http"
    for folder in ("records", "archives", "incoming"):
        (root / folder).mkdir(parents=True)
    if marked:
        (root / "http-quarantine").write_bytes(b"SaveMyLiver HTTP quarantine v1\n")
        (root / "foreign.txt").write_bytes(b"private file")
    else:
        (root / "incoming" / ("a" * 32 + ".part")).write_bytes(b"private partial")

    def snapshot():
        return {
            path.relative_to(root): None if path.is_dir() else path.read_bytes()
            for path in root.rglob("*")
        }

    before = snapshot()
    with pytest.raises(ValueError, match="invalid_queue_layout"):
        inspect_queue(root, "http")
    with pytest.raises(ValueError, match="dedicated quarantine|unrecognized legacy"):
        GatewayServer(("127.0.0.1", 0), root)
    assert snapshot() == before


@pytest.mark.parametrize("marked", [True, False])
@pytest.mark.parametrize("metadata_present", [True, False])
def test_counts_published_http_receipt_without_requiring_review_timestamp(tmp_path, marked, metadata_present):
    root = tmp_path / "http"
    with GatewayServer(("127.0.0.1", 0), root) as gateway:
        staged = root / "incoming" / "fixture.part"
        staged.write_bytes(b"12345")
        ident, _ = gateway.store.commit(
            staging=staged, length=5, digest="a" * 64, metadata=META,
            token_hash="b" * 64, idempotency_hash="c" * 64,
        )
    if not marked:
        (root / "http-quarantine").unlink()
    path = root / "records" / f"{ident}.json"
    row = json.loads(path.read_bytes())
    row["status"] = "published"
    row.pop("reviewed_at_ms", None)
    if not metadata_present:
        row.pop("metadata")
    path.write_text(json.dumps(row), encoding="utf-8")
    before = path.read_bytes()
    result = inspect_queue(root, "http")
    assert result["status"] == "ok" and result["counts"]["published"] == 1 and result["counts"]["pending"] == 0
    assert result["committed_charge_bytes"] == 5 + 1_048_576
    assert ident not in json.dumps(result)
    assert path.read_bytes() == before and (root / "http-quarantine").exists() is marked
    if not metadata_present:
        with GatewayServer(("127.0.0.1", 0), root) as gateway:
            assert gateway.store.read(ident)["status"] == "published"
        row["metadata"] = None
        path.write_text(json.dumps(row), encoding="utf-8")
        bad = inspect_queue(root, "http")
        assert bad["status"] == "inconsistent" and bad["counts"]["published"] == 0


def test_missing_http_incoming_is_readonly_warning_only_for_marked_root(tmp_path):
    with GatewayServer(("127.0.0.1", 0), tmp_path):
        pass
    incoming = tmp_path / "incoming"
    incoming.rmdir()
    result = subprocess.run(
        [sys.executable, "-I", "-m", "savemyliver.contributions.queue_health",
         "--root", str(tmp_path), "--channel", "http"],
        check=False, capture_output=True, encoding="utf-8", timeout=20,
    )
    assert result.returncode == 0, result.stderr
    state = json.loads(result.stdout)
    assert state["status"] == "ok" and state["layout_warning"] == "incoming_missing_recreated_on_startup"
    assert not incoming.exists()
    with GatewayServer(("127.0.0.1", 0), tmp_path):
        assert incoming.is_dir()
    incoming.rmdir()
    (tmp_path / "http-quarantine").unlink()
    with pytest.raises(ValueError, match="invalid_queue_layout"):
        inspect_queue(tmp_path, "http")
    assert not incoming.exists()
