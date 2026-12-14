"""Tests for offline event-package deliverable audit (savemyliver audit)."""

from __future__ import annotations

import json
import shutil
from pathlib import Path

import pytest
import yaml
from PIL import Image, ImageDraw, PngImagePlugin

from savemyliver.catalog.audit import audit_all_packages, audit_package
from savemyliver.catalog.scaffold import scaffold
from savemyliver.commands.main import dispatch, main, parser
from savemyliver.knowledge.ui_templates import mask_uid, save_candidate

REPO_ROOT = Path(__file__).resolve().parents[1]


def _textured_patch(seed: tuple[int, int, int], size: tuple[int, int] = (20, 20)) -> Image.Image:
    w, h = size
    img = Image.new("RGB", (w, h), (18, 22, 28))
    draw = ImageDraw.Draw(img)
    draw.rectangle((2, 2, w - 3, h - 3), outline=seed, width=2)
    draw.line((2, 2, w - 3, h - 3), fill=(240, 240, 240), width=2)
    draw.line((2, h - 3, w - 3, 2), fill=(seed[2], seed[0], seed[1]), width=1)
    return img


def _build_complete_pack(root: Path, slug: str = "clean-pack") -> tuple[Path, Image.Image, Image.Image, dict]:
    pkg = Path(scaffold(root, "hsr", slug, "完整审计包")["path"])
    ev = yaml.safe_load((pkg / "event.yaml").read_text("utf-8"))
    ev["compatibility"]["resolution"] = [200, 140]
    ev["status"] = "candidate"
    (pkg / "event.yaml").write_text(yaml.safe_dump(ev, sort_keys=False), encoding="utf-8")

    scene_start = Image.new("RGB", (200, 140), (35, 40, 48))
    scene_start.paste(_textured_patch((230, 80, 50)), (30, 30))
    scene_done = Image.new("RGB", (200, 140), (35, 40, 48))
    scene_done.paste(_textured_patch((60, 220, 120)), (100, 30))

    event_id = f"hsr.{slug}"
    save_candidate(root, event_id, "start_tpl", scene_start, [30, 30, 20, 20], {"backend": "yomori"}, in_pack=True)
    save_candidate(root, event_id, "done_tpl", scene_done, [100, 30, 20, 20], {"backend": "yomori"}, in_pack=True)

    (pkg / "skills" / "worker.py").write_text("async def step(ctx):\n    return 'done'\n", encoding="utf-8")
    graph = {
        "entry": "start",
        "max_steps": 10,
        "stall_polls": 2,
        "step_interval_ms": 0,
        "max_unchanged_actions": 3,
        "nodes": {
            "start": {
                "match": {"template": "start_tpl", "search_xywh": [0, 0, 200, 140], "threshold": 0.92},
                "action": {"kind": "skill", "call": "skills/worker.py:step"},
                "next": ["done"],
            },
            "done": {
                "match": {"template": "done_tpl", "search_xywh": [0, 0, 200, 140], "threshold": 0.92},
                "action": {"kind": "none"},
                "terminal": True,
            },
        },
    }
    (pkg / "graph.yaml").write_text(yaml.safe_dump(graph, sort_keys=False), encoding="utf-8")
    return pkg, scene_start, scene_done, graph


def test_audit_real_repo_and_complete_synthetic_pack(tmp_path: Path) -> None:
    kitchen = audit_package(REPO_ROOT, "hsr.ruffy-kitchen")
    assert kitchen["verdict"] == "PASS"
    assert kitchen["success"] is True
    assert kitchen["replay_allowed"] is False
    assert kitchen["live_verification_required"] is True

    all_report = audit_all_packages(REPO_ROOT)
    assert all_report["counts"]["FAIL"] == 0
    assert all_report["replay_allowed"] is False

    pkg, scene_start, scene_done, graph = _build_complete_pack(tmp_path)

    # Without fixtures -> PARTIAL (--strict returns success=False).
    partial = audit_package(tmp_path, "hsr.clean-pack")
    assert partial["verdict"] == "PARTIAL" and partial["success"] is True
    assert audit_package(tmp_path, "hsr.clean-pack", strict=True)["success"] is False

    # Fixtures that match ZERO graph nodes trigger WARN -> PARTIAL (not false PASS).
    fx_dir = pkg / "fixtures"
    fx_dir.mkdir(exist_ok=True)
    blank = mask_uid(Image.new("RGB", (200, 140), (35, 40, 48)))
    blank.save(fx_dir / "negative_only.png")
    zero_hit = audit_package(tmp_path, "hsr.clean-pack")
    assert zero_hit["verdict"] == "PARTIAL"
    fx_zero = next(c for c in zero_hit["checks"] if c["name"] == "fixture_regression")
    assert fx_zero["status"] == "WARN" and fx_zero["details"]["total_unique_hits"] == 0

    # Adding a positive UID-masked fixture alongside the negative fixture -> PASS!
    mask_uid(scene_start).save(fx_dir / "start_masked.png")
    passed = audit_package(tmp_path, "hsr.clean-pack")
    assert passed["verdict"] == "PASS" and passed["success"] is True and passed["replay_allowed"] is False
    adv = next(c for c in passed["checks"] if c["name"] == "adversarial_probes")
    assert adv["details"]["probes_run"] == 6  # 2 nodes x (solid_black, solid_white, incompatible_resolution)

    # Unmasked fixture corner triggers WARN -> PARTIAL.
    unmasked = scene_done.copy()
    ImageDraw.Draw(unmasked).rectangle((0, 130, 48, 139), fill=(255, 255, 255))
    unmasked.save(fx_dir / "done_unmasked.png")
    warned = audit_package(tmp_path, "hsr.clean-pack")
    assert warned["verdict"] == "PARTIAL"
    fx_warn = next(c for c in warned["checks"] if c["name"] == "fixture_regression")
    assert fx_warn["status"] == "WARN"
    (fx_dir / "done_unmasked.png").unlink()

    # Static AST/compile skill check catches missing symbols AND uncompilable top-level 'return' WITHOUT executing code.
    sentinel = tmp_path / "should_not_execute.txt"
    (pkg / "skills" / "worker.py").write_text(
        f"from pathlib import Path\nPath({str(sentinel)!r}).write_text('boom')\n"
        "async def wrong_name(ctx):\n    return 'done'\n",
        encoding="utf-8",
    )
    bad_skill = audit_package(tmp_path, "hsr.clean-pack")
    assert bad_skill["verdict"] == "FAIL"
    assert not sentinel.exists()

    (pkg / "skills" / "worker.py").write_text(
        f"from pathlib import Path\nPath({str(sentinel)!r}).write_text('boom')\n"
        "return 1\nasync def step(ctx):\n    return 'done'\n",
        encoding="utf-8",
    )
    bad_return = audit_package(tmp_path, "hsr.clean-pack")
    assert bad_return["verdict"] == "FAIL"
    assert next(c for c in bad_return["checks"] if c["name"] == "graph_structure")["status"] == "FAIL"
    assert not sentinel.exists()

    # Bare type annotation without assignment (AnnAssign with value=None) does NOT bind a runtime module attribute.
    (pkg / "skills" / "worker.py").write_text("step: object\n", encoding="utf-8")
    bare_ann = audit_package(tmp_path, "hsr.clean-pack")
    assert bare_ann["verdict"] == "FAIL"
    assert next(c for c in bare_ann["checks"] if c["name"] == "graph_structure")["status"] == "FAIL"

    # Annotated assignment WITH value binds the symbol and passes static check.
    (pkg / "skills" / "worker.py").write_text("async def _impl(ctx):\n    return 'done'\nstep: object = _impl\n", encoding="utf-8")
    assert audit_package(tmp_path, "hsr.clean-pack")["verdict"] == "PASS"
    (pkg / "skills" / "worker.py").write_text("async def step(ctx):\n    return 'done'\n", encoding="utf-8")

    # Corrupted non-UTF-8 references/rules.md produces structured manifest_contract FAIL instead of crashing audit_all.
    rules_path = pkg / "references" / "rules.md"
    orig_rules = rules_path.read_bytes()
    rules_path.write_bytes(b"\xff\xfe\x00invalid-utf8")
    bad_rules = audit_all_packages(tmp_path)
    assert bad_rules["verdict"] == "FAIL" and bad_rules["counts"]["FAIL"] == 1
    assert next(c for c in bad_rules["packages"][0]["checks"] if c["name"] == "manifest_contract")["status"] == "FAIL"
    rules_path.write_bytes(orig_rules)

    # Broken reflection JSONL and non-fixture file references trigger FAIL.
    (pkg / "references" / "reflections.jsonl").write_text("{broken\n", encoding="utf-8")
    assert audit_package(tmp_path, "hsr.clean-pack")["verdict"] == "FAIL"
    (pkg / "references" / "reflections.jsonl").write_text(
        json.dumps({"id": "abc", "kind": "rule", "title": "t", "reflection": "body", "fixture": "references/rules.md"}) + "\n",
        encoding="utf-8",
    )
    bad_fx = audit_package(tmp_path, "hsr.clean-pack")
    assert bad_fx["verdict"] == "FAIL"
    assert next(c for c in bad_fx["checks"] if c["name"] == "reflections_hygiene")["status"] == "FAIL"
    (pkg / "references" / "reflections.jsonl").unlink()

    # Search ROI smaller than template triggers structured graph_structure FAIL even with --no-adversarial.
    bad_graph = dict(graph)
    bad_graph["nodes"] = {
        **graph["nodes"],
        "start": {
            **graph["nodes"]["start"],
            "match": {"template": "start_tpl", "search_xywh": [30, 30, 10, 10], "threshold": 0.92},
        },
    }
    (pkg / "graph.yaml").write_text(yaml.safe_dump(bad_graph, sort_keys=False), encoding="utf-8")
    small_roi = audit_package(tmp_path, "hsr.clean-pack", run_adversarial=False)
    assert small_roi["verdict"] == "FAIL"
    assert next(c for c in small_roi["checks"] if c["name"] == "graph_structure")["status"] == "FAIL"
    (pkg / "graph.yaml").write_text(yaml.safe_dump(graph, sort_keys=False), encoding="utf-8")

    # Leaked private metadata in bundled template triggers FAIL.
    tpl_file = pkg / "templates" / "start_tpl.png"
    with Image.open(tpl_file) as im:
        meta = json.loads(im.info["savemyliver"])
        rgb = im.convert("RGB")
    meta["source"] = {"backend": "rustdesk", "peer_id": "999999"}
    tags = PngImagePlugin.PngInfo()
    tags.add_text("savemyliver", json.dumps(meta))
    rgb.save(tpl_file, format="PNG", pnginfo=tags)
    leaked = audit_package(tmp_path, "hsr.clean-pack")
    assert leaked["verdict"] == "FAIL"
    assert next(c for c in leaked["checks"] if c["name"] == "template_assets")["status"] == "FAIL"

    # CLI validation.
    with pytest.raises(ValueError, match="exactly one"):
        dispatch(parser().parse_args(["--root", str(tmp_path), "audit"]))
    assert main(["--root", str(REPO_ROOT), "audit", "hsr.ruffy-kitchen"]) == 0


def test_audit_package_path_binds_templates_and_reflections_strictly_to_audited_dir(tmp_path: Path) -> None:
    official_pkg, scene_start, _, _ = _build_complete_pack(tmp_path, slug="same-id")
    fx_dir = official_pkg / "fixtures"
    fx_dir.mkdir(exist_ok=True)
    mask_uid(scene_start).save(fx_dir / "start.png")
    assert audit_package(tmp_path, "hsr.same-id")["verdict"] == "PASS"

    # Copy the package to a working copy outside event_packs/ with the SAME manifest.id.
    copy_dir = tmp_path / "work_copy" / "same-id"
    shutil.copytree(official_pkg, copy_dir)
    assert audit_package(tmp_path, "work_copy/same-id")["verdict"] == "PASS"

    # 1) Deleting a template inside work_copy MUST FAIL (must NOT silently read official_pkg's template!).
    (copy_dir / "templates" / "start_tpl.png").unlink()
    missing_res = audit_package(tmp_path, "work_copy/same-id")
    assert missing_res["verdict"] == "FAIL"
    assert next(c for c in missing_res["checks"] if c["name"] == "graph_structure")["status"] == "FAIL"

    # Restore template, then corrupt work_copy's reflections.jsonl -> MUST FAIL (must NOT read official_pkg's reflections!).
    shutil.copy2(official_pkg / "templates" / "start_tpl.png", copy_dir / "templates" / "start_tpl.png")
    (copy_dir / "references" / "reflections.jsonl").write_text("{corrupt-in-copy\n", encoding="utf-8")
    corrupt_res = audit_package(tmp_path, "work_copy/same-id")
    assert corrupt_res["verdict"] == "FAIL"
    assert next(c for c in corrupt_res["checks"] if c["name"] == "reflections_hygiene")["status"] == "FAIL"

    # 2) Standalone working copy whose ID does NOT exist under event_packs/ still audits its own reflections.
    shutil.rmtree(official_pkg)
    standalone_res = audit_package(tmp_path, "work_copy/same-id")
    assert standalone_res["verdict"] == "FAIL"
    assert next(c for c in standalone_res["checks"] if c["name"] == "reflections_hygiene")["status"] == "FAIL"

    # 3) Path escape and stray malformed graph.yaml handling.
    with pytest.raises(ValueError, match="escapes repository root"):
        audit_package(tmp_path, "..")
    (copy_dir / "references" / "reflections.jsonl").unlink()
    assert audit_package(tmp_path, copy_dir)["verdict"] == "PASS"
    stray_pkg = tmp_path / "work_copy" / "stray-graph"
    shutil.copytree(copy_dir, stray_pkg)
    ev = yaml.safe_load((stray_pkg / "event.yaml").read_text("utf-8"))
    ev["execution"] = {"preferred_backend": "mock", "supported_backends": ["mock"]}
    ev["entrypoints"] = {"mock": {"type": "native", "path": "SKILL.md"}}
    (stray_pkg / "event.yaml").write_text(yaml.safe_dump(ev, sort_keys=False), encoding="utf-8")
    (stray_pkg / "graph.yaml").write_text("not: [valid: yaml\n", encoding="utf-8")
    stray_res = audit_package(tmp_path, stray_pkg)
    assert stray_res["verdict"] == "FAIL"
    assert next(c for c in stray_res["checks"] if c["name"] == "graph_structure")["status"] == "FAIL"


@pytest.mark.parametrize(("edit", "reason"), [
    ({"match": {"template": "start_tpl", "search_xywh": [0, 0, 8, 8]}}, "smaller than template"),
    ({"match": {"template": "start_tpl", "search_xywh": [0, 0, 201, 140]}}, "exceeds frame resolution"),
    ({"action": {"kind": "drag", "x": 20, "y": 20, "end_x": 200, "end_y": 40}}, "outside frame"),
    ({"action": {"kind": "click_match", "offset_xy": [20, 0]}}, "outside the frame"),
])
def test_invalid_geometry_is_not_ready_in_mcp_before_backend(tmp_path, monkeypatch, edit, reason):
    import asyncio

    from savemyliver.interfaces import game_mcp

    pkg, _, _, graph = _build_complete_pack(tmp_path)
    graph["nodes"]["start"].update(edit)
    (pkg / "graph.yaml").write_text(yaml.safe_dump(graph), encoding="utf-8")
    assert audit_package(tmp_path, "hsr.clean-pack", run_adversarial=False)["verdict"] == "FAIL"

    def no_backend(*args, **kwargs):
        pytest.fail("invalid graph must be rejected before accessing the game backend")

    monkeypatch.setattr(game_mcp, "call_mcp", no_backend)
    monkeypatch.setattr(game_mcp, "observe_channel", no_backend)
    server = game_mcp.create_server(tmp_path)
    blocks = asyncio.run(server.call_tool("event_run", {"event_id": "hsr.clean-pack", "target": "demo"}))
    result = json.loads(blocks[0].text)
    assert result["status"] == "not_ready"
    assert reason in result["readiness"]["reason"]


def test_draft_graph_templates_share_the_entry_frame_resolution(tmp_path):
    from savemyliver.orchestration.event_context import inspect_event

    pkg, _, done, _ = _build_complete_pack(tmp_path)
    manifest = yaml.safe_load((pkg / "event.yaml").read_text("utf-8"))
    manifest["status"] = "draft"
    (pkg / "event.yaml").write_text(yaml.safe_dump(manifest), encoding="utf-8")

    larger = Image.new("RGB", (220, 140), "#232830")
    larger.paste(done, (0, 0))
    save_candidate(tmp_path, "hsr.clean-pack", "unmatched_size", larger,
                   [100, 30, 20, 20], {}, in_pack=True)
    graph_path = pkg / "graph.yaml"
    graph = yaml.safe_load(graph_path.read_text("utf-8"))
    graph["nodes"]["done"]["match"]["template"] = "unmatched_size"
    graph_path.write_text(yaml.safe_dump(graph), encoding="utf-8")

    readiness = inspect_event(tmp_path, "hsr.clean-pack")[3]
    assert readiness["ready"] is False and "common graph resolution" in readiness["reason"]
    assert audit_package(tmp_path, "hsr.clean-pack", run_adversarial=False)["verdict"] == "FAIL"
