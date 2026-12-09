"""Tests for L1 game existence indexes, 30-line policy cap, and event_context index loading."""

from __future__ import annotations

import asyncio
import json
from pathlib import Path

import pytest

from savemyliver.catalog.policy import MAX_GAME_INDEX_NONEMPTY_LINES, PolicyViolation, check_project
from savemyliver.catalog.scaffold import scaffold
from savemyliver.interfaces import game_mcp

REPO_ROOT = Path(__file__).resolve().parents[1]


def _unpack_mcp(res) -> dict:
    if isinstance(res, tuple):
        return res[1] if len(res) > 1 and isinstance(res[1], dict) else json.loads(res[0][0].text)
    return json.loads(res[0].text)


def test_real_repo_l1_game_indexes_exist_and_satisfy_policy() -> None:
    for game in ("hsr", "zzz", "ef", "ww"):
        idx = REPO_ROOT / "game_packs" / game / "index.md"
        assert idx.is_file()
        nonempty = [line for line in idx.read_text(encoding="utf-8").splitlines() if line.strip()]
        assert 1 <= len(nonempty) <= MAX_GAME_INDEX_NONEMPTY_LINES
    assert check_project(REPO_ROOT)["status"] == "ok"


def test_policy_rejects_oversized_l1_index_but_allows_blank_lines(tmp_path: Path) -> None:
    scaffold(tmp_path, "hsr", "pol", "策略检查")
    (tmp_path / "docs").mkdir()
    idx = tmp_path / "game_packs" / "hsr" / "index.md"
    idx.parent.mkdir(parents=True)

    # Exactly 30 non-empty lines plus blank spacers passes.
    idx.write_text("\n\n".join(f"- line {i}" for i in range(MAX_GAME_INDEX_NONEMPTY_LINES)) + "\n", encoding="utf-8")
    assert check_project(tmp_path)["status"] == "ok"

    # 31 non-empty lines fails.
    idx.write_text("\n".join(f"- line {i}" for i in range(MAX_GAME_INDEX_NONEMPTY_LINES + 1)) + "\n", encoding="utf-8")
    with pytest.raises(PolicyViolation, match="exceeds 30 non-empty lines"):
        check_project(tmp_path)


def test_event_context_returns_bounded_game_index_when_present(tmp_path: Path) -> None:
    scaffold(tmp_path, "hsr", "idx-ctx", "索引上下文")
    srv = game_mcp.create_server(tmp_path)

    async def run():
        # Missing index.md -> keys omitted cleanly.
        ctx_missing = _unpack_mcp(await srv.call_tool("event_context", {"event_id": "hsr.idx-ctx"}))
        assert "game_index" not in ctx_missing and "game_index_path" not in ctx_missing

        # Present concise index.md -> returned verbatim.
        idx = tmp_path / "game_packs" / "hsr" / "index.md"
        idx.parent.mkdir(parents=True, exist_ok=True)
        idx.write_text("# HSR L1\n- 载体：Yomori\n", encoding="utf-8")
        ctx_ok = _unpack_mcp(await srv.call_tool("event_context", {"event_id": "hsr.idx-ctx"}))
        assert ctx_ok["game_index_path"] == "game_packs/hsr/index.md"
        assert "HSR L1" in ctx_ok["game_index"]

        # Oversized index.md is bounded safely to MAX_GAME_INDEX_BYTES without raising.
        idx.write_text("A" * (game_mcp.MAX_GAME_INDEX_BYTES + 2048), encoding="utf-8")
        ctx_trunc = _unpack_mcp(await srv.call_tool("event_context", {"event_id": "hsr.idx-ctx"}))
        assert ctx_trunc["game_index"].endswith("... [truncated]")
        assert len(ctx_trunc["game_index"].encode("utf-8")) <= game_mcp.MAX_GAME_INDEX_BYTES + 32

    asyncio.run(run())
