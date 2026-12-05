"""Executable ownership policy tests."""

from pathlib import Path

import pytest

from savemyliver.catalog.policy import PolicyViolation, check_project

ROOT = Path(__file__).resolve().parents[1]


VALID_EVENT = """id: hsr.sample-event
game: hsr
name: 示例活动
gameplay: ui.demo
version: 0.1.0
status: candidate
compatibility:
  resolution: [1920, 1080]
  game_version: simulated
execution:
  preferred_backend: mock
  supported_backends: [mock]
entrypoints:
  mock:
    type: native
    path: references/entrypoint.md
verification:
  required_scene: observed
  fresh_screenshot: true
limits:
  max_retries: 0
  timeout_seconds: 30
  max_actions: 1
"""


def make_project(tmp_path, *, manifest=VALID_EVENT):
    package = tmp_path / "event_packs" / "hsr" / "sample-event"
    (package / "references").mkdir(parents=True)
    (tmp_path / "docs").mkdir()
    (package / "event.yaml").write_text(manifest, encoding="utf-8")
    (package / "SKILL.md").write_text("# 示例\n", encoding="utf-8")
    (package / "references" / "rules.md").write_text("# 规则\n", encoding="utf-8")
    (package / "references" / "entrypoint.md").write_text("# 入口\n", encoding="utf-8")
    return tmp_path


def test_current_project_satisfies_ownership_policy():
    result = check_project(ROOT)
    assert result["status"] == "ok"
    assert result["event_packs"] >= 8
    assert result["activity_markdown_files"] >= result["event_packs"]


def test_history_directory_is_rejected(tmp_path):
    root = make_project(tmp_path)
    (root / "docs" / "history").mkdir()
    with pytest.raises(PolicyViolation, match="docs/history"):
        check_project(root)


def test_manifest_id_must_match_event_directory(tmp_path):
    root = make_project(tmp_path, manifest=VALID_EVENT.replace("hsr.sample-event", "hsr.other-event"))
    with pytest.raises(PolicyViolation, match="does not match package path"):
        check_project(root)


def test_required_rules_file_is_enforced(tmp_path):
    root = make_project(tmp_path)
    (root / "event_packs" / "hsr" / "sample-event" / "references" / "rules.md").unlink()
    with pytest.raises(PolicyViolation, match=r"rules\.md"):
        check_project(root)


def test_local_links_must_exist_inside_repository(tmp_path):
    root = make_project(tmp_path)
    skill = root / "event_packs" / "hsr" / "sample-event" / "SKILL.md"
    skill.write_text("[bad](../../outside.md)\n", encoding="utf-8")
    with pytest.raises(PolicyViolation, match="link"):
        check_project(root)
