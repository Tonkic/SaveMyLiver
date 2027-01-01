"""Unit tests for email event-pack intake, community catalog builder, and PR review helpers."""

from __future__ import annotations

import io
import json
import sys
import tempfile
import unittest
import zipfile
from contextlib import redirect_stderr, redirect_stdout
from email.headerregistry import Address
from email.message import EmailMessage
from pathlib import Path
from unittest import mock

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "tools"))

import build_community_catalog  # noqa: E402
import mail_pack_intake  # noqa: E402
import tonkic_pr_review  # noqa: E402


def _find_exe() -> Path:
    for rel in (
        "target/release/savemyliver.exe",
        "target/release/savemyliver",
        "target/debug/savemyliver.exe",
        "target/debug/savemyliver",
    ):
        p = ROOT / rel
        if p.is_file():
            return p
    raise FileNotFoundError("Compiled savemyliver binary required for integration tests")


def _sample_named_graph(activity_name: str = "测试活动", game_name: str = "绝区零") -> dict:
    return {
        "activity_name": activity_name,
        "game_name": game_name,
        "start_date": "2026-04-01",
        "entry": "lobby",
        "budget": 2,
        "nodes": [
            {"id": "lobby", "skill": "inspect", "next": ["summary"]},
            {"id": "summary", "next": []},
        ],
    }


def _make_smlpack_bytes(pack_id: str, version: str, graph: dict) -> bytes:
    with tempfile.NamedTemporaryFile(suffix=".smlpack", delete=False) as tf:
        path = Path(tf.name)
    try:
        with zipfile.ZipFile(path, "w", compression=zipfile.ZIP_DEFLATED) as zf:
            zf.writestr(
                "manifest.json",
                json.dumps({"format": 1, "id": pack_id, "version": version}),
            )
            zf.writestr("graph.json", json.dumps(graph, ensure_ascii=False))
        return path.read_bytes()
    finally:
        path.unlink(missing_ok=True)


def _make_eml(
    *,
    sender: str = "secret.user@example.com",
    subject: str = "PRIVATE SUBJECT 12345",
    body: str = "DO NOT LEAK THIS BODY OR MY UID 10001234",
    attachments: list[tuple[str, bytes, str, str]],
) -> bytes:
    msg = EmailMessage()
    msg["From"] = sender
    msg["To"] = "savemyliver@163.com"
    msg["Subject"] = subject
    msg.set_content(body)
    for filename, data, maintype, subtype in attachments:
        msg.add_attachment(data, maintype=maintype, subtype=subtype, filename=filename)
    return msg.as_bytes()


class FakeImap:
    def __init__(self, host: str, port: int, **kwargs):
        self.host = host
        self.port = port
        self.commands: list[tuple] = []

    def login(self, user: str, password: str):
        self.commands.append(("login", user))
        return "OK", [b"logged in"]

    def _simple_command(self, name: str, *args):
        self.commands.append((name, *args))
        return "OK", [b"ok"]

    def select(self, mailbox: str, readonly: bool = False):
        self.commands.append(("select", mailbox, readonly))
        assert readonly is True
        return "OK", [b"1"]

    def logout(self):
        self.commands.append(("logout",))
        return "BYE", [b"bye"]


class ImapPollTests(unittest.TestCase):
    env = {
        "SML_MAIL_ADDRESS": str(Address(username="tester", domain="example.invalid")),
        "SML_MAIL_IMAP_HOST": "imap.example.invalid",
        "SML_MAIL_AUTH_CODE": "test-only",
    }

    def test_port_rules_match_for_check_and_poll(self):
        for raw, expected in [(None, 993), ("", 993), (" \t", 993), ("993", 993), (" 1993 ", 1993)]:
            with self.subTest(port=raw):
                env = dict(self.env)
                if raw is not None:
                    env["SML_MAIL_IMAP_PORT"] = raw
                session = FakeImap("fake", expected)
                session.uid = mock.Mock(return_value=("OK", [b""]))
                connect = mock.Mock(return_value=session)
                self.assertEqual(mail_pack_intake.check_imap_connection(env, connect), "ok")
                mail_pack_intake.fetch_recent_raw_messages(env, connector=connect)
                self.assertEqual([call.args[1] for call in connect.call_args_list], [expected, expected])
        for raw in ["0", "65536", "-1", "not-a-port", "9_93"]:
            with self.subTest(port=raw):
                env = {**self.env, "SML_MAIL_IMAP_PORT": raw}
                connect = mock.Mock()
                self.assertEqual(mail_pack_intake.check_imap_connection(env, connect), "invalid_configuration")
                with self.assertRaisesRegex(ValueError, "invalid_mail_configuration"):
                    mail_pack_intake.fetch_recent_raw_messages(env, connector=connect)
                connect.assert_not_called()

    def test_connection_loss_stops_even_after_one_successful_fetch(self):
        code, report, err, calls = self.poll([
            ("OK", [b"1234567 3"]), ("OK", [(b"header", b"PRIVATE")]), OSError("PRIVATE")
        ])
        self.assertNotEqual(code, 0)
        self.assertFalse(report.get("approved"))
        self.assertTrue(err)
        self.assertEqual(len(calls), 3)

    def poll(self, replies):
        session = FakeImap("fake", 993)
        session.uid = mock.Mock(side_effect=replies)
        out, err = io.StringIO(), io.StringIO()
        with tempfile.TemporaryDirectory() as tmp, mock.patch.object(mail_pack_intake.os, "environ", self.env), \
                mock.patch.object(mail_pack_intake.imaplib, "IMAP4_SSL", return_value=session), \
                redirect_stdout(out), redirect_stderr(err):
            path = Path(tmp) / "report.json"
            code = mail_pack_intake.main(["poll", "--skip-ai", "--exe", "unused", "--max-messages", "2",
                                          "--report-json", str(path)])
            report = path.read_text(encoding="utf-8") if path.exists() else "{}"
        self.assertEqual(session.commands[-1], ("logout",))
        self.assertIn(("select", "INBOX", True), session.commands)
        for private in ["1234567", "PRIVATE", self.env["SML_MAIL_ADDRESS"], self.env["SML_MAIL_AUTH_CODE"]]:
            self.assertNotIn(private, out.getvalue() + err.getvalue() + report)
        return code, json.loads(report), err.getvalue(), session.uid.call_args_list

    def test_empty_search_is_success_but_failed_or_malformed_search_is_not(self):
        code, report, err, calls = self.poll([("OK", [b""])])
        self.assertEqual((code, report["counts"]["scanned"], err), (0, 0, ""))
        self.assertEqual(calls, [mock.call("SEARCH", None, "ALL")])
        for reply in [("NO", [b"PRIVATE"]), ("OK", [None]), ("OK", []), ("OK", [b"bad uid"]),
                      OSError("PRIVATE")]:
            with self.subTest(reply=reply):
                code, report, err, calls = self.poll([reply])
                self.assertNotEqual(code, 0)
                self.assertTrue(err)
                self.assertFalse(report.get("approved"))
                self.assertEqual(len(calls), 1)

    def test_failed_fetch_cannot_pass_as_an_empty_inbox(self):
        for reply in [("NO", [b"PRIVATE"]), ("OK", []), ("OK", [b")"]), ("OK", [(b"", None)]),
                      ("OK", [(b"", b"")])]:
            with self.subTest(reply=reply):
                code, report, err, _ = self.poll([("OK", [b"1234567"]), reply])
                self.assertNotEqual(code, 0)
                self.assertIn("FETCH", err)
                self.assertEqual(report["counts"]["fetch_failed"], 1)
                self.assertEqual(report["approved"], [])

    def test_partial_fetch_warns_and_processes_only_successful_messages(self):
        fetched = ("OK", [(b"header", b"PRIVATE"), b")"])
        for first, failed in [(("NO", [b"PRIVATE"]), 1), (fetched, 0)]:
            code, report, err, calls = self.poll([("OK", [b"1 1234567 3"]), first, fetched])
            self.assertEqual(code, 0)
            self.assertEqual(report["counts"]["fetch_failed"], failed)
            self.assertEqual(report["counts"]["scanned"], 2 - failed)
            self.assertEqual(report["counts"]["rejected_attachment"], 2 - failed)
            self.assertEqual("::warning::" in err, bool(failed))
            self.assertEqual(calls[1:], [mock.call("FETCH", uid, "(BODY.PEEK[])") for uid in (b"1234567", b"3")])


class MailPackIntakeTests(unittest.TestCase):
    def test_imap_check_uses_readonly_examine_and_id(self) -> None:
        created: list[FakeImap] = []

        def connector(host: str, port: int, **kwargs):
            inst = FakeImap(host, port, **kwargs)
            created.append(inst)
            return inst

        env = {
            "SML_MAIL_ADDRESS": "savemyliver@163.com",
            "SML_MAIL_IMAP_HOST": "imap.163.com",
            "SML_MAIL_IMAP_PORT": "993",
            "SML_MAIL_FOLDER": "INBOX",
            "SML_MAIL_AUTH_CODE": "valid-auth-code-token",
        }
        status = mail_pack_intake.check_imap_connection(env, connector=connector)
        self.assertEqual(status, "ok")
        self.assertEqual(len(created), 1)
        cmds = created[0].commands
        self.assertTrue(any(c[0] == "ID" for c in cmds))
        self.assertIn(("select", "INBOX", True), cmds)

    def test_extract_rejects_forbidden_script_attachments(self) -> None:
        raw = _make_eml(
            attachments=[
                ("evil.py", b"print('pwn')", "text", "x-python"),
            ]
        )
        kind, reason, payload = mail_pack_intake.extract_attachment_from_eml(raw)
        self.assertIsNone(kind)
        self.assertEqual(reason, "forbidden_attachment_type")
        self.assertIsNone(payload)

    def test_extract_rejects_multiple_pack_attachments(self) -> None:
        pack = _make_smlpack_bytes("demo-pack", "1.0.0", _sample_named_graph())
        raw = _make_eml(
            attachments=[
                ("a.smlpack", pack, "application", "octet-stream"),
                ("b.smlpack", pack, "application", "octet-stream"),
            ]
        )
        kind, reason, payload = mail_pack_intake.extract_attachment_from_eml(raw)
        self.assertIsNone(kind)
        self.assertEqual(reason, "multiple_pack_attachments")
        self.assertIsNone(payload)

    def test_end_to_end_smlpack_validation_and_zero_pii_leak(self) -> None:
        exe = _find_exe()
        pack_bytes = _make_smlpack_bytes("zzz-demo-event", "1.0.0", _sample_named_graph())
        raw_eml = _make_eml(
            sender="alice.private@secret.invalid",
            subject="CONFIDENTIAL_SUBJECT_XYZ",
            body="CONFIDENTIAL_BODY_TOKEN_999",
            attachments=[("zzz-demo-event.smlpack", pack_bytes, "application", "octet-stream")],
        )

        seen_prompts: list[str] = []

        def fake_ai(cand: dict) -> dict:
            sys_p, usr_p = mail_pack_intake.build_ai_review_prompts(cand)
            seen_prompts.append(sys_p + "\n" + usr_p)
            return {
                "verdict": "approve",
                "summary": "纯声明式测试活动包审核通过。",
                "blocking_issues": [],
                "suggestions": [],
            }

        res = mail_pack_intake.process_raw_messages(
            [raw_eml],
            exe=exe,
            repo_root=ROOT,
            known_digests=set(),
            ai_reviewer=fake_ai,
        )
        self.assertEqual(res["counts"]["approved"], 1)
        self.assertEqual(len(res["approved"]), 1)
        self.assertEqual(res["approved"][0]["id"], "zzz-demo-event")

        serialized = json.dumps(res, ensure_ascii=False) + "\n".join(seen_prompts)
        for secret in (
            "alice.private@secret.invalid",
            "CONFIDENTIAL_SUBJECT_XYZ",
            "CONFIDENTIAL_BODY_TOKEN_999",
        ):
            self.assertNotIn(secret, serialized)

    def test_rejects_unnamed_pack_missing_activity_name(self) -> None:
        exe = _find_exe()
        unnamed = _sample_named_graph()
        del unnamed["activity_name"]
        pack_bytes = _make_smlpack_bytes("unnamed-helper", "1.0.0", unnamed)
        raw_eml = _make_eml(
            attachments=[("unnamed-helper.smlpack", pack_bytes, "application", "octet-stream")]
        )
        res = mail_pack_intake.process_raw_messages(
            [raw_eml],
            exe=exe,
            repo_root=ROOT,
            known_digests=set(),
            ai_reviewer=None,
        )
        self.assertEqual(res["counts"]["rejected_rust"], 1)
        self.assertEqual(res["counts"]["approved"], 0)

    def test_ai_rejection_blocks_approval(self) -> None:
        exe = _find_exe()
        pack_bytes = _make_smlpack_bytes("zzz-rejected", "1.0.0", _sample_named_graph())
        raw_eml = _make_eml(
            attachments=[("zzz-rejected.smlpack", pack_bytes, "application", "octet-stream")]
        )

        def reject_ai(_cand: dict) -> dict:
            return {
                "verdict": "request_changes",
                "summary": "包含疑似广告文本。",
                "blocking_issues": ["活动名疑似垃圾内容"],
                "suggestions": [],
            }

        res = mail_pack_intake.process_raw_messages(
            [raw_eml],
            exe=exe,
            repo_root=ROOT,
            known_digests=set(),
            ai_reviewer=reject_ai,
        )
        self.assertEqual(res["counts"]["rejected_ai"], 1)
        self.assertEqual(res["counts"]["approved"], 0)

    def test_catalog_groups_games_and_preserves_downloads(self) -> None:
        def row(pack_id: str, game: str | None, date: str | None) -> dict:
            return dict(id=pack_id, game_name=game, start_date=date, version="1.0.0",
                        file=f"{pack_id}.smlpack", sha256="a" * 64)

        page = build_community_catalog.render_landing_html([
            row("undated", "A&B", None),
            row("example", None, None),
            row("earlier", "A&B", "2026-01-01"),
            row("recent", "A&B", "2026-03-01"),
        ])
        self.assertEqual(page.count('scope="rowgroup"'), 2)
        self.assertEqual(page.count("A&amp;B"), 1)
        self.assertEqual(page.count("🎮"), 1)
        self.assertLess(page.index("recent.smlpack"), page.index("earlier.smlpack"))
        self.assertLess(page.index("earlier.smlpack"), page.index("undated.smlpack"))
        self.assertLess(page.index("undated.smlpack"), page.index("未分类"))
        self.assertEqual(page.count('href="community/example.smlpack"'), 1)
        self.assertIn('href="docs/user/"', page)
        self.assertIn('href="docs/developer/developer.html"', page)
        self.assertIn('href="roadmap/"', page)
        self.assertIn("暂无已发布活动包", build_community_catalog.render_landing_html([]))

    def test_shared_activity_and_dialogue_have_one_pack_each(self) -> None:
        packs = {path.parent.name: json.loads(path.read_bytes())
                 for path in (ROOT / "event_packs").glob("*/graph.json")}
        versions = build_community_catalog.load_versions(ROOT / "tools/community_versions.json")
        knight = {key for key, graph in packs.items()
                  if graph.get("activity_name", "").startswith("启幕编演：骑士初临")}
        self.assertEqual(knight, {"zzz-knight-curtain"})
        self.assertEqual({key for key in versions if key.startswith("zzz-knight-curtain")}, knight)
        self.assertEqual({key for key in packs if key.startswith("zzz-skip-")}, {"zzz-skip-dialogue"})
        self.assertNotIn("activity_name", packs["zzz-skip-dialogue"])

    def test_game_directory_is_data_only(self) -> None:
        src = ROOT / "catalog/games.json"
        self.assertEqual(build_community_catalog.game_directory(src), src.read_bytes())
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "names.json"
            for games in [[], [{"name": "Example", "exe": "test"}],
                          [{"name": "First", "aliases": ["Second"]}, {"name": "second"}]]:
                path.write_text(json.dumps({"format": 1, "games": games}), encoding="utf-8")
                with self.assertRaises(ValueError):
                    build_community_catalog.game_directory(path)

    def test_build_community_catalog_check(self) -> None:
        exe = _find_exe()
        with tempfile.TemporaryDirectory() as tmp:
            out_dir = Path(tmp) / "site"
            summary = build_community_catalog.build_catalog(
                root=ROOT,
                out_dir=out_dir,
                exe=exe,
                versions_file=ROOT / "tools" / "community_versions.json",
            )
            self.assertGreaterEqual(summary["inspected_count"], 3)
            self.assertTrue((out_dir / "community" / "index.json").is_file())
            self.assertEqual((out_dir / "community/games.json").read_bytes(),
                             (ROOT / "catalog/games.json").read_bytes())
            self.assertTrue((out_dir / "index.html").is_file())
            docs = out_dir / "docs"
            for asset in ("user/index.html", "user/guide.css", "developer/guide.css", "developer/map.js", "developer/map.css",
                          "developer/dag.js", "developer/dag.css",
                          "developer/engineering.js", "developer/engineering.css",
                          "assets/savemyliver-icon.png", "assets/savemyliver-avatar.png"):
                self.assertEqual((docs / asset).read_bytes(), (ROOT / "docs" / asset).read_bytes())
            page = (docs / "developer/developer.html").read_text(encoding="utf-8")
            graph = json.loads(page.split('id="map-data">', 1)[1].split('</script>', 1)[0])
            state = json.loads((out_dir / "roadmap/static-state.json").read_bytes())
            self.assertEqual(graph.pop('goals'), [{k: goal[k] for k in ('id', 'title')}
                                                   for goal in state['data']['goals']])
            page = (docs / 'developer/engineering.html').read_text(encoding='utf-8')
            plan = json.loads(page.split('id="map-data">', 1)[1].split('</script>', 1)[0])
            self.assertEqual(plan['goals'], [{k: goal[k] for k in ('id','title','feature','deps','status')}
                                             for goal in state['data']['goals']])
            self.assertRegex(graph.pop('revision'), r'^[0-9a-f]{40}$')
            self.assertEqual(graph, state['architecture']['layerGraph'])

    def test_pure_event_pack_pr_detection(self) -> None:
        good_diff = (
            "diff --git a/event_packs/zzz-sign-in/graph.json b/event_packs/zzz-sign-in/graph.json\n"
            "+++ b/event_packs/zzz-sign-in/graph.json\n"
            "diff --git a/tools/community_versions.json b/tools/community_versions.json\n"
            "+++ b/tools/community_versions.json\n"
        )
        self.assertTrue(tonkic_pr_review.is_pure_event_pack_pr(good_diff))
        for same_repo in (False, True):
            with self.subTest(same_repo=same_repo):
                eligible = tonkic_pr_review.should_auto_merge(
                    author="contributor",
                    same_repo=same_repo,
                    allowlist_raw="tonkic",
                    verdict="approve",
                    blocking_issues=[],
                    pure_event_pack=True,
                    allow_event_pack_auto_merge=True,
                )
                self.assertEqual(eligible, same_repo)
        bad_diff = good_diff + "diff --git a/src/main.rs b/src/main.rs\n+++ b/src/main.rs\n"
        self.assertFalse(tonkic_pr_review.is_pure_event_pack_pr(bad_diff))


if __name__ == "__main__":
    unittest.main()
