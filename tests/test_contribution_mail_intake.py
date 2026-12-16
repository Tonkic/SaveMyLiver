import hashlib
import json
from email import policy
from email.message import EmailMessage
from zipfile import ZipFile

import pytest

from savemyliver.contributions import mail_format, mail_ingest
from savemyliver.contributions.maintainer import ReviewStore
from savemyliver.contributions.quarantine import ArchiveRejected


def _zip(path):
    with ZipFile(path, "w") as out:
        out.writestr("submission.json", json.dumps({
            "schema_version": 1, "kind": "blocker_feedback", "activity_id": None,
            "summary": "Private reviewer details",
        }))
    return path.read_bytes()


def _message(archive):
    msg = EmailMessage(policy=policy.SMTP)
    msg["To"] = mail_format.OFFICIAL_RECIPIENT
    msg["From"] = "private-sender@example.invalid"
    msg["Message-ID"] = "<private-message@example.invalid>"
    msg["Subject"] = mail_format.SUBJECT
    msg["X-SML-Verified"] = "yes"
    msg.set_content("Private body outside ZIP." + " 1234")
    msg.add_attachment(archive, maintype="application", subtype="zip",
                       filename=mail_format.ATTACHMENT)
    return msg


def test_approved_draft_round_trip_and_separate_review(tmp_path):
    archive = tmp_path / "contribution.zip"
    raw = _zip(archive)
    digest = hashlib.sha256(raw).hexdigest()
    preview = mail_format.preview_details(
        {"sha256": digest, "kind": "blocker_feedback", "size": len(raw)},
    )
    source = tmp_path / "draft.eml"
    mail_format.export(archive, source, confirm_consent=preview["consent"]["consent_code"])
    root = mail_ingest.init_root(tmp_path / "mail")
    first = mail_ingest.import_eml(root, source)
    assert first["duplicate"] is False
    submission_id = first["submission_id"]
    assert mail_ingest.import_message(root, _message(raw).as_bytes()) == {
        "submission_id": submission_id, "duplicate": True,
    }
    review = ReviewStore(root)
    assert review.get(submission_id)["status"] == "pending"
    assert review.find_digest(digest)["submission_id"] == submission_id
    assert review.find_digest(digest)["status"] == "pending"
    review.review(submission_id, digest, "needs_changes", "evidence")
    assert review.find_digest(digest)["status"] == "needs_changes"
    with pytest.raises(ValueError, match="record not found"):
        review.find_digest("0" * 64)
    assert review.inspect(submission_id)["summary"] == "Private reviewer details"
    assert (root / "archives" / f"{submission_id}.zip").read_bytes() == raw
    for path in root.rglob("*"):
        if path.is_file():
            stored = path.read_bytes()
            for private in (b"private-sender", b"private-message", b"Private body", b"X-SML-Verified"):
                assert private not in stored
    assert not list(root.rglob("*.eml"))


def test_fails_closed_on_wrong_recipients_and_malformed_mime(tmp_path):
    root = mail_ingest.init_root(tmp_path / "mail")
    raw = _zip(tmp_path / "contribution.zip")
    msg = _message(raw)
    msg.replace_header("To", "other@example.invalid")
    with pytest.raises(mail_ingest.IntakeRejected, match="not_contribution_mail"):
        mail_ingest.import_message(root, msg.as_bytes())
    msg = _message(raw)
    msg.add_attachment(raw, maintype="application", subtype="zip", filename=mail_format.ATTACHMENT)
    with pytest.raises(mail_ingest.IntakeRejected, match="unexpected_mime_parts"):
        mail_ingest.import_message(root, msg.as_bytes())
    msg = _message(raw)
    msg.get_payload()[0].make_alternative()
    with pytest.raises(mail_ingest.IntakeRejected, match="unexpected_mime_type"):
        mail_ingest.import_message(root, msg.as_bytes())
    msg = _message(raw)
    msg.get_payload()[1].set_payload("BAD!BASE64")
    with pytest.raises(mail_ingest.IntakeRejected, match="invalid_attachment_encoding"):
        mail_ingest.import_message(root, msg.as_bytes())
    msg = _message(b"invalid archive".ljust(24, b" "))
    with pytest.raises(ArchiveRejected):
        mail_ingest.import_message(root, msg.as_bytes())
    assert ReviewStore(root).list() == []
    assert not list((root / "incoming").iterdir())


def test_import_requires_private_initialized_queue(tmp_path):
    existing = tmp_path / "gateway"
    existing.mkdir(mode=0o700)
    (existing / "records").mkdir()
    with pytest.raises(ValueError, match="expected_empty_private_quarantine"):
        mail_ingest.init_root(existing)
    assert list(existing.iterdir()) == [existing / "records"]
    with pytest.raises(FileNotFoundError):
        mail_ingest.import_message(existing, b"no")
    root = mail_ingest.init_root(tmp_path / "mail")
    raw = _zip(tmp_path / "contribution.zip")
    msg = _message(raw).as_bytes()
    with pytest.raises(mail_ingest.IntakeRejected, match="attachment_too_large"):
        mail_ingest.import_message(root, msg, zip_limit=len(raw) - 1)
    accepted = mail_ingest.import_message(root, msg, zip_limit=len(raw), record_limit=1)
    msg2 = _message(raw + b"trailing")
    # A bad archive never consumes or evicts existing queue records.
    with pytest.raises(ArchiveRejected):
        mail_ingest.import_message(root, msg2.as_bytes(), record_limit=1)
    assert ReviewStore(root).get(accepted["submission_id"])["status"] == "pending"


class _FakeIMAP:
    def __init__(self, messages, *, uidvalidity=1):
        self.messages = messages
        self.uidvalidity = uidvalidity
        self.commands = []
        self.debug = 100
        self.fail_on = None

    def login(self, address, password):
        assert self.debug == 0
        assert address == mail_format.OFFICIAL_RECIPIENT and password == "fake-test-only"
        return "OK", []

    def select(self, folder, readonly):
        assert folder == "INBOX" and readonly is True
        return "OK", []

    def response(self, key):
        return key, [str({"UIDVALIDITY": self.uidvalidity,
                          "UIDNEXT": max(self.messages, default=0) + 1}[key]).encode()]

    def uid(self, action, *args):
        self.commands.append((action, *args))
        if action == "SEARCH":
            assert args[:2] == (None, "UID")
            start, end = map(int, args[2].split(":"))
            assert end - start < 32
            return "OK", [b" ".join(str(uid).encode() for uid in self.messages if start <= uid <= end)]
        assert action == "FETCH"
        uid, expression = args
        uid = int(uid)
        raw = self.messages[uid]
        if expression == "(UID RFC822.SIZE)":
            return "OK", [f"1 (UID {uid} RFC822.SIZE {len(raw)})".encode()]
        if expression.startswith("(UID BODY.PEEK[HEADER.FIELDS (SUBJECT)]"):
            part = next(line for line in raw.splitlines() if line.lower().startswith(b"subject:"))
            part += b"\r\n\r\n"
            return "OK", [(f"1 (BODY[HEADER.FIELDS (SUBJECT)]<0> {{{len(part)}}}".encode(), part),
                          f" UID {uid})".encode()]
        assert expression == f"(UID BODY.PEEK[]<0.{len(raw)}>)"
        assert self._literal_limit == len(raw)
        if uid == self.fail_on:
            return "NO", []
        return "OK", [(f"1 (UID {uid} BODY[]<0> {{{len(raw)}}}".encode(), raw), b")"]

    def logout(self):
        self.commands.append(("LOGOUT",))

    def shutdown(self):
        pass


def test_imap_readonly_cursor_and_duplicate(tmp_path):
    from savemyliver.contributions import mail_imap

    root = mail_ingest.init_root(tmp_path / "mail")
    archive = _zip(tmp_path / "contribution.zip")
    eml = _message(archive)
    raw = eml.as_bytes()
    eml.replace_header("Subject", "Unrelated message")
    session = _FakeIMAP({1: eml.as_bytes(), 2: raw, 3: raw})
    env = {"SML_MAIL_ENABLED": "true", "SML_MAIL_AUTH_CODE": "fake-test-only"}

    def connect(context, **_):
        assert context.check_hostname
        return session

    first = mail_imap.poll(root, env, connector=connect, max_messages=1)
    assert first == {"imported": 1, "duplicates": 0, "ignored": 1, "rejected": 0}
    assert json.loads((root / "imap-cursor.json").read_text()) == {"uidvalidity": 1, "last_uid": 2}
    session.fail_on = 3
    with pytest.raises(mail_imap.PollError, match="imap_fetch_failed"):
        mail_imap.poll(root, env, connector=connect)
    assert json.loads((root / "imap-cursor.json").read_text())["last_uid"] == 2
    session.fail_on = None
    assert mail_imap.poll(root, env, connector=connect)["duplicates"] == 1
    assert len(ReviewStore(root).list()) == 1
    session.uidvalidity = 2
    with pytest.raises(mail_imap.PollError, match="imap_uidvalidity_changed"):
        mail_imap.poll(root, env, connector=connect)
    with pytest.raises(mail_imap.PollError, match="imap_intake_disabled"):
        mail_imap.poll(root, {}, connector=connect)
    with pytest.raises(mail_imap.PollError, match="imap_intake_requires_private_host"):
        mail_imap.poll(root, {**env, "GITHUB_ACTIONS": "true"}, connector=connect)
    assert {row[0] for row in session.commands} == {"SEARCH", "FETCH", "LOGOUT"}


def test_recovers_managed_orphan_only(tmp_path):
    root = mail_ingest.init_root(tmp_path / "mail")
    archive = _zip(tmp_path / "contribution.zip")
    destination = root / "archives"
    destination.mkdir()
    orphan = destination / ("a" * 32 + ".zip")
    outsider = destination / "unrecognized.zip"
    orphan.write_bytes(b"interrupted commit")
    outsider.write_bytes(b"foreign file")
    mail_ingest.import_message(root, _message(archive).as_bytes())
    assert not orphan.exists()
    assert outsider.read_bytes() == b"foreign file"


def test_imap_protocol_rejects_control_or_literal_overruns_without_network():
    import io
    import time

    from savemyliver.contributions import mail_imap

    class Socket:
        def __init__(self, raw):
            self.raw = io.BytesIO(raw)

        def settimeout(self, timeout):
            assert 0 < timeout <= mail_imap.SOCKET_TIMEOUT

        def recv(self, maximum):
            return self.raw.read(min(maximum, 2))

    def transport(raw, remaining):
        session = mail_imap.BoundedIMAP.__new__(mail_imap.BoundedIMAP)
        session.sock = Socket(raw)
        session._remaining = remaining
        session._deadline = time.monotonic() + 10
        session._buffer = bytearray()
        session._literal_limit = 3
        return session

    session = transport(b"line\r\nXYZend\r\n", 100)
    assert session.readline() == b"line\r\n"
    with pytest.raises(mail_imap.PollError, match="imap_protocol_limit"):
        session.read(4)
    assert session.read(3) == b"XYZ"
    assert session.readline() == b"end\r\n"
    session = transport(b"x" * (mail_imap.MAX_CONTROL_LINE + 1) + b"\n", 100_000)
    with pytest.raises(mail_imap.PollError, match="imap_protocol_limit"):
        session.readline()
    session = transport(b"valid\r\n", 2)
    with pytest.raises(mail_imap.PollError, match="imap_protocol_limit"):
        session.readline()
    session = transport(b"partial", 100)
    with pytest.raises(mail_imap.PollError, match="imap_incomplete_reply"):
        session.readline()
    session = transport(b"valid\r\n", 100)
    session._deadline = time.monotonic() - 1
    with pytest.raises(mail_imap.PollError, match="imap_deadline"):
        session.readline()
