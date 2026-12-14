"""Read-only operator diagnostics with real private queue fixtures."""

import json
import subprocess
import sys

from savemyliver.contributions.gateway import Limits, Store
from savemyliver.contributions.mail_ingest import init_root
from savemyliver.contributions.queue_health import inspect_queue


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
    ident, _ = store.commit(staging=archive, length=7, digest="a" * 64, metadata={},
                            token_hash="private bearer hash", idempotency_hash="private idempotency hash")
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
        "size_bytes": 5, "created_at_ms": 1, "metadata": {"summary": "private note"},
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
