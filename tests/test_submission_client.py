"""Submission client integration on synthetic drafts and a local, disposable loopback stub."""

import hashlib
import io
import json
import os
import re
import shutil
import subprocess
import sys
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from zipfile import ZipFile

import pytest
from PIL import Image, PngImagePlugin

from savemyliver.contributions import client
from savemyliver.contributions.private_receipt import read_receipt
from savemyliver.knowledge.ui_templates import save_candidate

EVENT = "hsr.example-event"
FIXTURE = Path(__file__).resolve().parents[1] / "event_packs/hsr/example-event"
IDENT = "b" * 32


@pytest.fixture
def staging(tmp_path):
    source = tmp_path / "中文 草稿"
    (source / "evidence").mkdir(parents=True)
    manifest = {"schema_version": 1, "activity_id": None, "kind": "blocker_feedback",
                "summary": "点击后未到达下一页", "evidence_redacted": True,
                "compatibility": {"resolution": [1920, 1080], "game_version": "test"}}
    (source / "submission.json").write_text(json.dumps(manifest), encoding="utf-8")
    (source / "evidence/steps.json").write_text('{"step": "wait", "result": "blocked"}', encoding="utf-8")
    (source / "evidence/full.log").write_text("not for upload")
    (source / "private.json").write_text("not for upload")
    return source, tmp_path / "待确认.zip", tmp_path / "私人" / "receipt"


def test_offline_cli_preview_and_selected_png(staging):
    source, output, _ = staging
    tags = PngImagePlugin.PngInfo()
    tags.add_text("Comment", "not for upload")
    image = Image.new("RGBA", (128, 90), "red")
    image.putpixel((31, 47), (255, 0, 0, 0))
    image.save(source / "evidence/screen.png", pnginfo=tags)
    with pytest.raises(ValueError, match="confirm"):
        client.preview(source, output, evidence=["screen.png"])
    assert not output.exists()
    cmd = [sys.executable, "-m", "savemyliver.contributions.client", "preview", str(source),
           "--endpoint", "https://review.invalid", "--output", str(output), "--confirm-redacted",
           "--evidence", "screen.png", "--evidence", "steps.json"]
    run = subprocess.run(cmd, cwd=output.parent, capture_output=True, check=True, timeout=20)
    info = json.loads(run.stdout.decode("utf-8"))
    assert info["manifest"]["summary"] == "点击后未到达下一页"
    assert info["consent_required"] and not info["uploaded"] and not info["has_code"]
    assert info["endpoint"] == "https://review.invalid:443"
    assert info["consent"]["destination"] == "https://review.invalid:443"
    assert info["consent"]["kind"] == "blocker_feedback"
    assert info["sha256"] == hashlib.sha256(output.read_bytes()).hexdigest()
    assert b"not for upload" not in output.read_bytes()
    assert [f["path"] for f in info["files"]] == [
        "evidence/screen.png", "evidence/steps.json", "submission.json",
    ]
    with ZipFile(output) as z:
        with Image.open(io.BytesIO(z.read("evidence/screen.png"))) as clean:
            assert not clean.info and clean.getpixel((127, 89)) == (24, 24, 28)
            assert clean.getpixel((31, 47)) == (24, 24, 28)
        for member in info["files"]:
            assert hashlib.sha256(z.read(member["path"])).hexdigest() == member["sha256"]
    with Image.open(source / "evidence/screen.png") as original:
        assert original.info["Comment"] == "not for upload"
    other = output.with_name("second.zip")
    assert client.preview(source, other, evidence=["steps.json", "screen.png"],
                          confirm_redacted=True)["sha256"] == info["sha256"]
    with pytest.raises(FileExistsError):
        client.preview(source, output)


@pytest.mark.parametrize("kind", ["activity_fix", "new_activity"])
def test_whole_pack_no_execution_or_template_metadata_leak(staging, kind, tmp_path):
    source, output, _ = staging
    (source / "submission.json").write_text(json.dumps({
        "schema_version": 1, "kind": kind, "activity_id": EVENT, "summary": "测试模板和策略",
    }), encoding="utf-8")
    shutil.copytree(FIXTURE, source / "pack")
    (source / "pack/scripts/policy.py").write_text("raise RuntimeError('must not execute')")
    frame = Image.new("RGB", (1920, 1080))
    frame.putpixel((20, 23), (90, 180, 200))
    local = tmp_path / "workspace"
    shutil.copytree(FIXTURE, local / "event_packs/hsr/example-event")
    save_candidate(local, EVENT, "anchor", frame, [20, 20, 24, 24],
                   {"comment": "not for upload"}, in_pack=True)
    shutil.copytree(local / "event_packs/hsr/example-event/templates", source / "pack/templates")
    info = client.preview(source, output, confirm_redacted=True)
    assert info["has_code"] and info["activity_id"] == EVENT
    assert b"not for upload" not in output.read_bytes()
    with ZipFile(output) as z:
        with Image.open(io.BytesIO(z.read("pack/templates/anchor.png"))) as image:
            assert set(image.info) == {"savemyliver"}
            metadata = json.loads(image.info["savemyliver"])
            assert metadata["source"] == {} and metadata["event"] == EVENT
            assert metadata["rgb_sha256"] == hashlib.sha256(image.tobytes()).hexdigest()
    (source / "pack/references/private.json").write_text("{}")
    with pytest.raises(ValueError):
        client.preview(source, output.with_name("invalid.zip"), confirm_redacted=True)


@pytest.mark.parametrize("item", ["../private.json", "full.log", "/tmp/data.json", "steps.json:stream", "a\\b.json"])
def test_selection_denies_implicit_paths_and_logs(staging, item):
    source, output, _ = staging
    with pytest.raises(ValueError):
        client.preview(source, output, evidence=[item])
    assert not output.exists()


def test_sensitive_contents_never_published_or_printed(staging, capsys):
    source, output, _ = staging
    (source / "evidence/steps.json").write_text('{"summary":"password: test-private-value"}')
    assert client.main(["preview", str(source), "--output", str(output), "--evidence", "steps.json"]) == 1
    captured = capsys.readouterr()
    assert "test-private-value" not in captured.err and "test-private-value" not in captured.out
    assert not output.exists()


def test_selected_links_and_confirmed_digest_mismatch_fail_before_network(staging, monkeypatch):
    source, output, receipt = staging
    monkeypatch.setattr(client, "_request", lambda *_: pytest.fail("unexpected network request"))
    info = client.preview(source, output, endpoint="https://review.invalid")
    output.write_bytes(output.read_bytes() + b"unapproved")
    with pytest.raises(ValueError):
        client.submit(output, endpoint="https://review.invalid",
                      confirm_consent=info["consent"]["consent_code"], receipt=receipt)
    assert not receipt.exists()
    try:
        (source / "evidence/link.json").symlink_to(source / "private.json")
    except OSError:
        pytest.skip("no symlink support")
    with pytest.raises(ValueError):
        client.preview(source, output.with_name("other.zip"), evidence=["link.json"])


@pytest.mark.parametrize("url", [
    "http://[::1]evil.invalid", "http://review.invalid", "http://127.0.0.1.example.org", "http://127.0.0.1@review.invalid",
    "https://user:pass@review.invalid", "https://review.invalid/query", "https://review.invalid?q=1",
    "https://review.invalid#frag", "https://review.invalid:0", "file:///tmp/foo", "https://bad\nhost",
])
def test_untrusted_endpoint_rejected(staging, url):
    _, _, receipt = staging
    with pytest.raises(ValueError):
        client.status(endpoint=url, receipt=receipt)


@pytest.fixture
def receiver():
    requests = []

    class Handler(BaseHTTPRequestHandler):
        def log_message(self, *args):
            pass

        def respond(self):
            content = self.rfile.read(int(self.headers.get("Content-Length", "0")))
            requests.append((self.command, self.path, self.headers, content))
            self.send_response(self.server.code)
            if self.server.code == 307:
                self.send_header("Location", "/v1/redirect")
            self.end_headers()
            self.wfile.write(json.dumps({"submission_id": self.server.ident, "status": "pending",
                                         "duplicate": len(requests) > 1,
                                         "unknown": self.headers["Authorization"]}).encode())

        do_POST = do_GET = respond

    with ThreadingHTTPServer(("127.0.0.1", 0), Handler) as server:
        server.code = 307
        server.ident = IDENT
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        try:
            yield f"http://127.0.0.1:{server.server_port}", server, requests
        finally:
            server.shutdown()
            thread.join(timeout=5)


def test_loopback_retry_private_receipt_and_status(staging, receiver, capsys):
    source, output, receipt = staging
    endpoint, server, sent = receiver
    info = client.preview(source, output, endpoint=endpoint)
    args = ["--endpoint", endpoint, "--receipt", str(receipt)]
    upload = ["submit", str(output), "--confirm-consent", info["consent"]["consent_code"], *args]
    assert client.main(upload) == 1
    assert len(sent) == 1 and receipt.exists()  # no 307 follow
    state = read_receipt(receipt)
    assert state["submission_id"] == "" and re.fullmatch("[a-zA-Z0-9_-]{43}", state["token"])
    assert state["token"] not in capsys.readouterr().err
    if os.name == "nt":
        assert state["token"].encode() not in receipt.read_bytes()
    else:
        assert receipt.stat().st_mode & 0o077 == 0
    assert client.main(["status", *args]) == 1 and len(sent) == 1
    server.code = 200
    assert client.main(upload) == 0
    captured = capsys.readouterr()
    assert json.loads(captured.out) == {"submission_id": IDENT, "status": "pending", "duplicate": True}
    assert state["token"] not in captured.out
    for method, path, headers, body in sent:
        assert method == "POST" and path == "/v1/submissions"
        assert body == output.read_bytes() and headers["Content-Type"] == "application/zip"
        assert headers["Authorization"] == "Bearer " + state["token"]
        assert headers["Idempotency-Key"] == state["key"]
        assert "Cookie" not in headers
    assert client.status(endpoint=endpoint, receipt=receipt) == {"submission_id": IDENT, "status": "pending"}
    method, path, headers, body = sent[-1]
    assert method == "GET" and path == f"/v1/submissions/{IDENT}" and not body
    assert headers["Authorization"] == "Bearer " + state["token"]
    assert "Idempotency-Key" not in headers
    with pytest.raises(ValueError, match="endpoint"):
        client.status(endpoint="https://other.invalid", receipt=receipt)
    other = output.with_name("other.zip")
    changed = client.preview(source, other, endpoint=endpoint, evidence=["steps.json"])
    with pytest.raises(ValueError, match="different archive"):
        client.submit(other, endpoint=endpoint, confirm_consent=changed["consent"]["consent_code"], receipt=receipt)
    assert len(sent) == 3
    server.ident = "0" * 32
    with pytest.raises(ValueError, match="invalid submission response"):
        client.status(endpoint=endpoint, receipt=receipt)


@pytest.mark.parametrize("change", ["recipient", "kind", "channel", "digest"])
def test_preview_consent_blocks_mismatch_without_network(staging, monkeypatch, change):
    from savemyliver.contributions import consent

    source, output, receipt = staging
    endpoint = "https://review.invalid"
    info = client.preview(source, output, endpoint=endpoint)
    code = info["consent"]["consent_code"]
    fields = {key: value for key, value in info["consent"].items() if key != "consent_code"}
    if change == "recipient":
        endpoint = "https://other.invalid"
    else:
        field, value = {
            "kind": ("kind", "new_activity"), "channel": ("channel", "email"), "digest": ("sha256", "0"*64),
        }[change]
        fields[field] = value
        code = consent.details(**fields)["consent_code"]
    monkeypatch.setattr(client, "_request", lambda *_: pytest.fail("unexpected network request"))
    with pytest.raises(ValueError, match="confirmation does not match"):
        client.submit(output, endpoint=endpoint, confirm_consent=code, receipt=receipt)
    assert not receipt.exists()


def test_official_mail_draft_round_trip_offline(staging, capsys):
    from email import policy
    from email.parser import BytesParser

    from savemyliver.contributions import mail_format

    source, output, _ = staging
    draft = output.with_suffix(".eml")
    assert client.main(["preview", str(source), "--output", str(output), "--email"]) == 0
    info = json.loads(capsys.readouterr().out)
    assert info["to"] == mail_format.OFFICIAL_RECIPIENT
    assert info["consent"]["destination"] == info["to"] and info["consent"]["channel"] == "email"
    params = ["export-email", str(output), "--output", str(draft), "--confirm-consent",
              info["consent"]["consent_code"]]
    assert client.main(params) == 0
    result = json.loads(capsys.readouterr().out)
    assert result["status"] == "draft_only" and result["sent"] is False
    assert result["message_size"] == draft.stat().st_size == info["message_size"]
    message = BytesParser(policy=policy.default).parsebytes(draft.read_bytes())
    assert str(message["To"]) == info["to"] and message["Subject"] == info["subject"]
    assert message["From"] is None and message["Bcc"] is None and message["Cc"] is None
    assert message.get_body().get_content().strip() == info["body"]
    parts = list(message.iter_attachments())
    assert len(parts) == 1 and parts[0].get_filename() == info["attachment_name"]
    assert parts[0].get_payload(decode=True) == output.read_bytes()
    assert client.main(params) == 1   # would overwrite a local draft
    assert draft.is_file()


def test_mail_draft_rejects_other_confirmation_and_provider_limit(staging, capsys):
    source, output, _ = staging
    draft = output.with_suffix(".eml")
    info = client.preview(source, output, email=True)
    http = client.consent.details(sha256=info["sha256"], kind=info["kind"], channel="http",
                                  destination="https://review.invalid:443")
    params = ["export-email", str(output), "--output", str(draft), "--confirm-consent"]
    assert client.main([*params, http["consent_code"]]) == 1
    assert client.main([*params, info["consent"]["consent_code"], "--max-message-bytes", "128"]) == 1
    assert not draft.exists()
    output.write_bytes(b"changed")
    assert client.main([*params, info["consent"]["consent_code"]]) == 1
    assert not draft.exists() and capsys.readouterr().out == ""
