"""Exercise the account-free product path with real HTTP and independent CLI processes."""
from __future__ import annotations

import json
import shutil
import subprocess
import sys
import threading
from pathlib import Path

from savemyliver.contributions.gateway import GatewayServer

SOURCE = Path(__file__).resolve().parents[1] / "event_packs" / "hsr" / "example-event"


def call(module: str, *args: str | Path) -> dict:
    result = subprocess.run(
        [sys.executable, "-X", "utf8", "-B", "-m", f"savemyliver.contributions.{module}",
         *(str(value) for value in args)],
        check=True, capture_output=True, text=True, encoding="utf-8", timeout=20,
    )
    return json.loads(result.stdout)


def test_player_to_maintainer_to_draft_export_and_private_status(tmp_path):
    gateway_root = tmp_path / "隔离区"
    source = tmp_path / "活动 暂存"
    source.mkdir()
    shutil.copytree(SOURCE, source / "pack", ignore=shutil.ignore_patterns("__pycache__", "*.pyc"))
    (source / "submission.json").write_text(json.dumps({
        "schema_version": 1,
        "kind": "new_activity",
        "activity_id": "hsr.example-event",
        "summary": "模拟验证，用于本地投稿验收。",
        "compatibility": {"game_version": "simulated", "resolution": [1920, 1080]},
    }, ensure_ascii=False), encoding="utf-8")
    archive = tmp_path / "submission.zip"
    receipt = tmp_path / "player-private" / "receipt.json"
    output = tmp_path / "reviewed export"
    with GatewayServer(("127.0.0.1", 0), gateway_root) as server:
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        url = f"http://127.0.0.1:{server.server_port}"
        try:
            preview = call("client", "preview", source, "--output", archive, "--endpoint", url)
            digest = preview["sha256"]
            assert preview["manifest"]["summary"] == "模拟验证，用于本地投稿验收。"
            flags = ["--endpoint", url, "--receipt", receipt]
            first = call("client", "submit", archive, "--confirm-consent", preview["consent"]["consent_code"], *flags)
            retry = call("client", "submit", archive, "--confirm-consent", preview["consent"]["consent_code"], *flags)
            ident = first["submission_id"]
            assert retry["submission_id"] == ident and retry["duplicate"] is True
            assert first["status"] == "pending" and receipt.is_file()
            assert "token" not in first and "token_hash" not in first
            inspected = call("maintainer", "--root", gateway_root, "inspect", ident)
            assert "模拟验证" in str(inspected) and "token_hash" not in inspected
            review = call("maintainer", "--root", gateway_root, "review", ident,
                          "--digest", digest, "--decision", "approved", "--reason", "reviewed")
            assert review["status"] == "approved"
            exported = call("maintainer", "--root", gateway_root, "export-draft", ident, "--output", output)
            assert exported["activity_id"] == "hsr.example-event"
            assert (output / "event_packs/hsr/example-event/event.yaml").is_file()
            assert not list(output.rglob("submission.json")) and not (output / "evidence").exists()
            state = call("client", "status", *flags)
            assert state["submission_id"] == ident and state["status"] == "approved"

            blocker = tmp_path / "blocker"
            blocker.mkdir()
            (blocker / "submission.json").write_text(json.dumps({
                "schema_version": 1, "kind": "blocker_feedback", "activity_id": None,
                "summary": "活动画面需要人工接管。",
            }, ensure_ascii=False), encoding="utf-8")
            blocker_zip = tmp_path / "blocker.zip"
            second = call("client", "preview", blocker, "--output", blocker_zip, "--endpoint", url)
            other_flags = ["--endpoint", url, "--receipt", tmp_path / "blocker-receipt.json"]
            ticket = call("client", "submit", blocker_zip, "--confirm-consent", second["consent"]["consent_code"], *other_flags)
            reported = call("maintainer", "--root", gateway_root, "inspect", ticket["submission_id"])
            assert "人工接管" in str(reported)
            call("maintainer", "--root", gateway_root, "review", ticket["submission_id"],
                 "--digest", second["sha256"], "--decision", "needs_changes", "--reason", "evidence")
            state = call("client", "status", *other_flags)
            assert state["submission_id"] == ticket["submission_id"]
            assert state["status"] == "needs_changes" and state["review_reason_code"] == "evidence"
            assert "redacted evidence" in state["review_reason"] and state["reviewed_at_ms"] > 0
            retry = call("client", "submit", blocker_zip, "--confirm-consent",
                         second["consent"]["consent_code"], *other_flags)
            assert retry == {**state, "duplicate": True}
        finally:
            server.shutdown()
            thread.join(timeout=5)
