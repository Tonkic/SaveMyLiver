"""Tests for reflection distillation (supersedes_id), strict max_chars budget, and fixture non-overwrite safety."""

from __future__ import annotations

import asyncio
import io
import json
from pathlib import Path

import pytest
from PIL import Image

from savemyliver.catalog.scaffold import scaffold
from savemyliver.interfaces import game_mcp
from savemyliver.knowledge import reflections as reflections_mod
from savemyliver.knowledge.reflections import (
    load_reflections,
    record_reflection,
    retrieve_reflections,
)
from savemyliver.knowledge.ui_templates import mask_uid


def _png_bytes(img: Image.Image) -> bytes:
    buf = io.BytesIO()
    img.save(buf, format="PNG")
    return buf.getvalue()


def _unpack_mcp(res) -> dict:
    if isinstance(res, tuple):
        return res[1] if len(res) > 1 and isinstance(res[1], dict) else json.loads(res[0][0].text)
    return json.loads(res[0].text)


def test_reflection_supersedes_merges_entries_inherits_fixture_and_deduplicates(tmp_path: Path) -> None:
    pkg = Path(scaffold(tmp_path, "hsr", "distill", "提纯测试")["path"])
    fx_path = pkg / "fixtures" / "case1.png"
    fx_path.parent.mkdir(parents=True, exist_ok=True)
    mask_uid(Image.new("RGB", (64, 64), (20, 20, 20))).save(fx_path)

    r1 = record_reflection(
        tmp_path,
        "hsr.distill",
        "初版记录",
        "按钮需要短按",
        kind="note",
        node="start",
        fixture="fixtures/case1.png",
    )
    # Exact duplicate returns existing entry without appending another line.
    dup = record_reflection(tmp_path, "hsr.distill", "初版记录", "按钮需要短按", kind="note", node="start")
    assert dup.get("deduplicated") is True and dup["id"] == r1["id"]
    assert len(load_reflections(tmp_path, "hsr.distill")) == 1

    r2 = record_reflection(
        tmp_path,
        "hsr.distill",
        "补充坑点",
        "按钮需 hold_ms>=80ms",
        kind="template_fix",
        node="start",
    )
    assert len(load_reflections(tmp_path, "hsr.distill")) == 2

    # Merge r1 + r2 in place and inherit the single unique fixture.
    merged = record_reflection(
        tmp_path,
        "hsr.distill",
        "统一按钮点击不变量",
        "所有 UGUI 按钮按 80ms 长按触发并避开渐变底纹。",
        kind="invariant",
        node="start",
        supersedes_id=f"{r1['id']}, {r2['id']}",
    )
    assert merged["supersedes"] == [r1["id"], r2["id"]]
    assert merged["fixture"] == "fixtures/case1.png"
    rows = load_reflections(tmp_path, "hsr.distill")
    assert len(rows) == 1 and rows[0]["id"] == merged["id"]

    with pytest.raises(ValueError, match="no valid reflection IDs"):
        record_reflection(tmp_path, "hsr.distill", "无效分隔", "测试", supersedes_id=" , , ")
    with pytest.raises(ValueError, match="not found to supersede"):
        record_reflection(tmp_path, "hsr.distill", "缺失ID", "测试", supersedes_id="deadbeef0000")

    # Round-trip write, recall, and supersede with Unicode U+2028/U+2029 inside JSON strings.
    ls_entry = record_reflection(
        tmp_path,
        "hsr.distill",
        "含行分隔符\u2028标题",
        "第一段\u2028第二段\u2029第三段",
        kind="rule",
        node="unicode_node",
    )
    recalled_ls = retrieve_reflections(tmp_path, "hsr.distill", node="unicode_node", limit=5)
    assert any(item["id"] == ls_entry["id"] and "\u2028" in item["reflection"] and "\u2029" in item["reflection"] for item in recalled_ls)
    merged_ls = record_reflection(
        tmp_path,
        "hsr.distill",
        "提纯后\u2028标题",
        "提纯后正文\u2029无损保留",
        kind="invariant",
        node="unicode_node",
        supersedes_id=ls_entry["id"],
    )
    assert merged_ls["supersedes"] == [ls_entry["id"]]
    assert any(item["id"] == merged_ls["id"] for item in load_reflections(tmp_path, "hsr.distill", strict=True))


def test_retrieve_reflections_strictly_enforces_max_chars_even_on_huge_first_entry(tmp_path: Path) -> None:
    scaffold(tmp_path, "hsr", "budget", "预算测试")
    # Single huge top-ranked reflection (~50 KiB) must be truncated strictly within max_chars!
    huge_body = "规则细节-" * 10_000
    huge = record_reflection(tmp_path, "hsr.budget", "超长核心不变量", huge_body, kind="invariant", node="combat")
    small = record_reflection(tmp_path, "hsr.budget", "简短规则", "短内容", kind="note", node="other")

    budget = 300
    res = retrieve_reflections(tmp_path, "hsr.budget", node="combat", limit=5, max_chars=budget)
    assert len(res) >= 1
    assert res[0]["id"] == huge["id"]
    assert res[0].get("truncated") is True
    assert res[0]["reflection"].endswith("...")
    assert len(json.dumps(res, ensure_ascii=False)) <= budget

    # Tiny budget that cannot fit even minimal entry metadata returns [] instead of overflowing.
    tiny = retrieve_reflections(tmp_path, "hsr.budget", node="combat", limit=5, max_chars=40)
    assert tiny == []
    assert len(json.dumps(tiny, ensure_ascii=False)) <= 40

    # Moderate budget packs small entry without truncation when queried directly.
    normal = retrieve_reflections(tmp_path, "hsr.budget", node="other", limit=5, max_chars=260)
    assert len(normal) == 1 and normal[0]["id"] == small["id"]
    assert "truncated" not in normal[0]
    assert len(json.dumps(normal, ensure_ascii=False)) <= 260

    with pytest.raises(ValueError, match="max_chars"):
        retrieve_reflections(tmp_path, "hsr.budget", max_chars=-1)
    with pytest.raises(ValueError, match="max_chars"):
        retrieve_reflections(tmp_path, "hsr.budget", max_chars=1)
    with pytest.raises(ValueError, match="max_chars"):
        retrieve_reflections(tmp_path, "hsr.budget", max_chars=True)
    # max_chars=2 can serialize empty list "[]" without violating budget.
    assert retrieve_reflections(tmp_path, "hsr.budget", node="combat", limit=5, max_chars=2) == []


def test_event_reflect_never_overwrites_existing_fixture_and_cleans_up_on_write_failure(
    monkeypatch: pytest.MonkeyPatch,
    tmp_path: Path,
) -> None:
    pkg = Path(scaffold(tmp_path, "hsr", "safe-fx", "切片保护")["path"])
    img_a = Image.new("RGB", (80, 60), (40, 50, 60))
    img_b = Image.new("RGB", (80, 60), (200, 100, 30))
    state = {"raw": _png_bytes(img_a)}

    monkeypatch.setattr(
        game_mcp,
        "observe_channel",
        lambda *_a, **_kw: (state["raw"], {"channelId": "c1", "width": 80, "height": 60}),
    )
    monkeypatch.setattr(
        game_mcp,
        "call_mcp",
        lambda name, *_a, **_kw: {"structuredContent": {"queue": {"isRunning": False}}} if name == "yomori_status" else {"structuredContent": {}},
    )
    srv = game_mcp.create_server(tmp_path)

    async def run():
        # 1) First capture creates fixtures/shared_case.png cleanly.
        obs1 = _unpack_mcp(await srv.call_tool("game_observe", {"target": "c1"}))
        ref1 = _unpack_mcp(
            await srv.call_tool(
                "event_reflect",
                {
                    "event_id": "hsr.safe-fx",
                    "title": "首条记录",
                    "reflection": "保存原始切片",
                    "snapshot_frame_id": obs1["frame_id"],
                    "fixture_name": "shared_case",
                },
            )
        )
        assert ref1["fixture"] == "fixtures/shared_case.png"
        fx_file = pkg / "fixtures" / "shared_case.png"
        original_bytes = fx_file.read_bytes()

        # 2) Second capture reusing the same fixture_name MUST be rejected without overwriting the existing file!
        state["raw"] = _png_bytes(img_b)
        obs2 = _unpack_mcp(await srv.call_tool("game_observe", {"target": "c1"}))
        with pytest.raises(Exception, match="fixture already exists"):
            await srv.call_tool(
                "event_reflect",
                {
                    "event_id": "hsr.safe-fx",
                    "title": "同名覆盖尝试",
                    "reflection": "不应覆盖原图",
                    "snapshot_frame_id": obs2["frame_id"],
                    "fixture_name": "shared_case",
                },
            )
        assert fx_file.read_bytes() == original_bytes

        # 3) Unknown supersedes_id fails BEFORE creating a new fixture file.
        with pytest.raises(Exception, match="not found to supersede"):
            await srv.call_tool(
                "event_reflect",
                {
                    "event_id": "hsr.safe-fx",
                    "title": "无效合并",
                    "reflection": "不应落盘切片",
                    "snapshot_frame_id": obs2["frame_id"],
                    "fixture_name": "orphan_a",
                    "supersedes_id": "deadbeef0000",
                },
            )
        assert not (pkg / "fixtures" / "orphan_a.png").exists()

        # 4) Size-limit failure during record_reflection cleans up newly created fixture file cleanly.
        monkeypatch.setattr(reflections_mod, "MAX_REFLECTIONS_BYTES", 200)
        with pytest.raises(Exception, match="size limit exceeded"):
            await srv.call_tool(
                "event_reflect",
                {
                    "event_id": "hsr.safe-fx",
                    "title": "超限写入",
                    "reflection": "A" * 300,
                    "snapshot_frame_id": obs2["frame_id"],
                    "fixture_name": "orphan_b",
                },
            )
        assert not (pkg / "fixtures" / "orphan_b.png").exists()
        assert fx_file.read_bytes() == original_bytes

    asyncio.run(run())
