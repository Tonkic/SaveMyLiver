import hashlib
import http.client
import json
import threading
from contextlib import contextmanager
from pathlib import Path

import pytest

from savemyliver.contributions.gateway import GatewayServer, Limits, record_lock
from savemyliver.knowledge.evidence import atomic_write

TOKEN = "A" * 43
OTHER = "B" * 43
IDEM = "same-idempotency-request"
URL = "/v1/submissions"


def validate(path: Path):
    if not path.read_bytes().startswith(b"PK"):
        raise ValueError("bad archive")
    return {"event_id": "demo.test"}


@contextmanager
def gateway(root: Path, **kwargs):
    with GatewayServer(("127.0.0.1", 0), root, validator=validate, **kwargs) as server:
        thread = threading.Thread(target=server.serve_forever, kwargs={"poll_interval": 0.02})
        thread.start()
        try:
            yield server
        finally:
            server.shutdown()
            thread.join()


def request(server, method="POST", path=URL, *, body=b"PKdemo", token=TOKEN, idem=IDEM, extra=None):
    h = {"Authorization": f"Bearer {token}"}
    if method == "POST":
        h.update({"Content-Type": "application/zip", "Idempotency-Key": idem})
    h.update(extra or {})
    con = http.client.HTTPConnection("127.0.0.1", server.server_port, timeout=2)
    try:
        con.request(method, path, body=body if method == "POST" else None, headers=h)
        resp = con.getresponse()
        return resp.status, json.loads(resp.read())
    finally:
        con.close()


def test_gateway_privacy_retries_and_admin_status_survive_restart(tmp_path):
    with gateway(tmp_path) as server:
        code, initial = request(server)
        assert code == 201 and initial["duplicate"] is False
        run_id = initial["submission_id"]
        assert request(server)[1] == {**initial, "duplicate": True}
        code, second = request(server, idem="second-idempotency-key")
        assert code == 200 and second == {**initial, "duplicate": True}
        assert request(server, token=OTHER, idem="other-idempotency-key") == (409, {"error": "submission_conflict"})
        assert request(server, "GET", f"{URL}/{run_id}", token=OTHER) == (404, {"error": "not_found"})
        assert request(server, "GET", f"{URL}/{'f' * 32}") == (404, {"error": "not_found"})
        assert request(server, "GET", f"{URL}/{run_id}")[1] == {"submission_id": run_id, "status": "pending"}
        path = tmp_path / "records" / f"{run_id}.json"
        with record_lock(tmp_path):
            raw = path.read_bytes()
            record = json.loads(raw)
            assert TOKEN.encode() not in raw and IDEM.encode() not in raw
            assert record["token_hash"] == hashlib.sha256(TOKEN.encode()).hexdigest()
            record.update(status="needs_changes", review_reason_code="evidence",
                          review_reason="not a public reviewer message", reviewed_at_ms=42)
            atomic_write(path, json.dumps(record).encode())
        assert sorted(p.name for p in (tmp_path / "archives").iterdir()) == [f"{run_id}.zip"]
        assert not list((tmp_path / "incoming").iterdir())
        expected = {
            "submission_id": run_id, "status": "needs_changes",
            "review_reason": "Please provide the requested redacted evidence for verification.",
            "review_reason_code": "evidence", "reviewed_at_ms": 42,
        }
        assert request(server) == (200, {**expected, "duplicate": True})
        assert request(server, idem="third-idempotency-key") == (200, {**expected, "duplicate": True})
    with gateway(tmp_path) as server:
        assert request(server, idem="second-idempotency-key") == (200, {**expected, "duplicate": True})
        assert request(server, "GET", f"{URL}/{run_id}") == (200, expected)



def test_size_encoding_validator_and_content_length_refusal(tmp_path):
    with gateway(tmp_path, limits=Limits(max_bytes=8)) as server:
        assert request(server, body=b"PKabcdefg")[0] == 413
        assert request(server, extra={"Content-Type": "text/plain"})[0] == 415
        assert request(server, extra={"Transfer-Encoding": "chunked"})[0] == 400
        assert request(server, body=b"notzip")[0] == 422
        assert request(server, token="too short")[0] == 401
        assert request(server, idem="short")[0] == 400
        assert not list((tmp_path / "archives").iterdir())
        assert not list((tmp_path / "incoming").iterdir())


def test_ip_rate_and_disk_quota(tmp_path):
    with gateway(tmp_path, limits=Limits(max_bytes=8, disk_bytes=1_100_000, rate_count=3)) as server:
        assert request(server)[0] == 201
        assert request(server, body=b"PKother", idem="second-idempotency-key")[0] == 507
        assert request(server, "GET", URL)[0] == 404
        # Spoofing a forwarded IP must not buy the client more requests.
        assert request(server, "GET", URL, extra={"X-Forwarded-For": "192.0.2.4"})[0] == 429


def test_large_idempotent_retry_returns_receipt(tmp_path):
    body = b"PK" + b"x" * (4 * 1024 * 1024)
    with gateway(tmp_path, limits=Limits(disk_bytes=108_000_000)) as server:
        first = request(server, body=body)
        assert first[0] == 201
        assert request(server, body=body) == (200, {**first[1], "duplicate": True})

def test_mail_or_shared_directory_is_rejected_without_mutation(tmp_path):
    from savemyliver.contributions.mail_ingest import init_root

    mail = init_root(tmp_path / "mail")
    before = {path.relative_to(mail): path.read_bytes() for path in mail.rglob("*") if path.is_file()}
    with pytest.raises(ValueError, match="dedicated quarantine"):
        GatewayServer(("127.0.0.1", 0), mail)
    assert before == {path.relative_to(mail): path.read_bytes() for path in mail.rglob("*") if path.is_file()}
    assert not (mail / "incoming").exists()

    shared = tmp_path / "shared"
    shared.mkdir()
    (shared / "unrelated.txt").write_text("ordinary private workspace", encoding="utf-8")
    with pytest.raises(ValueError, match="dedicated quarantine"):
        GatewayServer(("127.0.0.1", 0), shared)
    assert [path.name for path in shared.iterdir()] == ["unrelated.txt"]


def test_upgrades_legacy_root_and_rejects_invalid_marker(tmp_path):
    for name in ("archives", "records", "incoming"):
        (tmp_path / name).mkdir()
    with gateway(tmp_path) as server:
        code, row = request(server)
        assert code == 201
    marker = tmp_path / "http-quarantine"
    assert marker.is_file()
    marker.unlink()  # Simulate a populated queue created before the marker existed.
    with gateway(tmp_path) as server:
        assert request(server, "GET", f"{URL}/{row['submission_id']}")[0] == 200
    assert marker.is_file()
    marker.write_text("invalid marker", encoding="utf-8")
    with pytest.raises(ValueError, match="invalid HTTP quarantine marker"):
        GatewayServer(("127.0.0.1", 0), tmp_path)
    assert len(list((tmp_path / "archives").iterdir())) == 1

def test_unknown_legacy_contents_are_not_claimed_or_cleaned(tmp_path):
    for name in ("archives", "records", "incoming"):
        (tmp_path / name).mkdir()
    unrelated = tmp_path / "records" / "catalog.json"
    unrelated.write_text("workspace fixture", encoding="utf-8")
    archive = tmp_path / "archives" / ("a" * 32 + ".zip")
    archive.write_bytes(b"ordinary unpaired archive")
    with pytest.raises(ValueError, match="unrecognized legacy"):
        GatewayServer(("127.0.0.1", 0), tmp_path)
    assert not (tmp_path / "http-quarantine").exists()
    assert archive.read_bytes() == b"ordinary unpaired archive" and unrelated.is_file()
    assert not (tmp_path / ".locks").exists()
