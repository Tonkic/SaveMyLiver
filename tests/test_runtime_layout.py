"""Offline installed runtime: real CLI/MCP processes, no Git, game or Yomori session."""

import asyncio
import json
import os
import shutil
import subprocess
import sys
from pathlib import Path

import pytest
from mcp import ClientSession, StdioServerParameters
from mcp.client.stdio import stdio_client
from PIL import Image

from savemyliver.catalog.audit import audit_all_packages, audit_package
from savemyliver.catalog.layout import event_pack_dir, event_pack_dirs, resolve_root
from savemyliver.catalog.manifest import load_package
from savemyliver.catalog.policy import check_project
from savemyliver.catalog.registry import Registry
from savemyliver.catalog.scaffold import scaffold
from savemyliver.knowledge.evidence import EvidenceStore
from savemyliver.knowledge.memory import EventMemory
from savemyliver.knowledge.reflections import load_reflections, record_reflection
from savemyliver.knowledge.ui_templates import resolve_template_path, save_candidate
from savemyliver.orchestration.event_context import event_details
from savemyliver.orchestration.graph_runner import _load_skill_callable, load_graph

SOURCE = Path(__file__).resolve().parents[1]
EXAMPLE = Path("event_packs/hsr/example-event")
EVENT = "hsr.example-event"


@pytest.fixture
def installed(tmp_path, monkeypatch):
    home = tmp_path / "我的 数据"
    resources = tmp_path / "应用 程序" / "resources"
    cwd = tmp_path / "启动 目录"
    cwd.mkdir()
    monkeypatch.chdir(cwd)
    shutil.copytree(SOURCE / EXAMPLE, resources / EXAMPLE)
    index = resources / "game_packs/hsr/index.md"
    index.parent.mkdir(parents=True)
    index.write_text("内置活动索引", encoding="utf-8")
    monkeypatch.setenv("SAVEMYLIVER_HOME", str(home))
    monkeypatch.setenv("SAVEMYLIVER_RESOURCE_ROOT", str(resources))
    monkeypatch.setenv("PYTHONPATH", str(SOURCE / "src"))
    return home, resources, cwd


def cli(*args):
    proc = subprocess.run(
        [sys.executable, "-m", "savemyliver", *map(str, args)],
        capture_output=True, timeout=30,
    )
    assert not proc.returncode, proc.stderr.decode("utf-8")
    return json.loads(proc.stdout.decode("utf-8"))


def test_installed_cli_separates_catalog_config_and_runs(installed):
    home, resources, cwd = installed
    info = cli("doctor")
    assert Path(info["root"]) == home and Path(info["resources"]) == resources
    assert info["packages"] == [EVENT] and info["live_input_enabled"] is False
    assert not home.exists()  # Read-only discovery must not extract resources or create files.
    assert cli("validate", EXAMPLE)["manifest"]["id"] == EVENT
    assert cli("index")[0]["id"] == EVENT
    assert cli("demo")["mode"] == "simulation"
    assert Path(cli("setup", "--games", "hsr", "--no-daily")["saved"]) == home / "local/profile.yaml"
    assert (home / "data/events.sqlite").is_file() and (home / "runs/traces").is_dir()
    assert not (home / EXAMPLE).exists() and not list(cwd.iterdir())
    assert not any((resources / folder).exists() for folder in ("data", "local", "runs"))


def test_installed_stdio_mcp_reads_bundle_and_writes_local_draft(installed):
    home, resources, cwd = installed
    original = load_package(resources / EXAMPLE)[1]
    observation = home / "runs/observations/sample"
    observation.mkdir(parents=True)
    Image.new("RGB", (80, 60)).save(observation / "frame.png")
    source = observation / "record.json"
    source.write_text('{"backend":"onedragon","screenshot":"frame.png"}', encoding="utf-8")
    record, = EvidenceStore(home).import_observation(source, context={"event_id": EVENT})
    params = StdioServerParameters(
        command=sys.executable, args=["-m", "savemyliver", "mcp"], cwd=cwd,
        env={k: os.environ[k] for k in ("SAVEMYLIVER_HOME", "SAVEMYLIVER_RESOURCE_ROOT", "PYTHONPATH")},
    )

    async def scenario():
        async with stdio_client(params) as (reader, writer), ClientSession(reader, writer) as client:
            await client.initialize()

            async def call(tool, **kwargs):
                response = await client.call_tool(tool, kwargs)
                assert not response.isError, response.content
                return json.loads(response.content[0].text)

            details = await call("event_context", event_id=EVENT, detail="full")
            assert details["game_index"] == "内置活动索引"
            frame = await call("game_observe", evidence_ref=record["ref"])
            await call("event_reflect", event_id=EVENT, title="入口", reflection="等待画面稳定",
                       snapshot_frame_id=frame["frame_id"], fixture_name="entry")

    asyncio.run(scenario())
    draft = home / "local/drafts/hsr/example-event"
    assert (draft / "fixtures/entry.png").is_file()
    assert (draft / "references/reflections.jsonl").is_file()
    assert load_reflections(home, EVENT)[0]["title"] == "入口"
    assert load_package(resources / EXAMPLE)[1] == original and not list(cwd.iterdir())


def test_overlay_and_upgrade_do_not_replace_user_files(installed, monkeypatch):
    home, resources, _ = installed
    record = resources / EXAMPLE / "references/reflections.jsonl"
    record.write_text('{"id":"original","title":"内置"}\n', encoding="utf-8")
    profile = home / "local/profile.yaml"
    model = home / "models/自选 模型/model.json"
    trace = home / "runs/traces/previous.jsonl"
    for path in (profile, model, trace):
        path.parent.mkdir(exist_ok=True, parents=True)
        path.write_bytes(b"preserve")
    digest = load_package(resources / EXAMPLE)[1]
    assert EventMemory(home, EVENT).context["package_digest"] == digest
    first = record_reflection(home, EVENT, "个人经验", "场景切换")
    record_reflection(home, EVENT, "精简经验", "待检查", supersedes_id=first["id"])
    assert [r["title"] for r in load_reflections(home, EVENT)] == ["内置", "精简经验"]
    frame = Image.new("RGB", (100, 100))
    frame.putpixel((13, 13), (150, 20, 7))
    save_candidate(home, EVENT, "anchor", frame, [10, 10, 12, 12], {}, in_pack=True)
    path = resolve_template_path(home, EVENT, "anchor")
    assert path.is_file() and path.is_relative_to(home / "local/drafts")
    assert load_package(resources / EXAMPLE)[1] == digest
    assert check_project(home)["event_packs"] == 1
    assert audit_package(home, EVENT)["package"] == EXAMPLE.as_posix()
    assert audit_package(home, EXAMPLE)["package"] == EXAMPLE.as_posix()
    assert len(audit_all_packages(home)["packages"]) == 1
    with pytest.raises(FileExistsError):
        scaffold(home, "hsr", "example-event", "不能隐式覆盖内置包")
    updated = resources.parent.parent / "升级版" / "resources"
    shutil.copytree(resources, updated)
    (updated / EXAMPLE / "references/rules.md").write_text("新规则", encoding="utf-8")
    monkeypatch.setenv("SAVEMYLIVER_RESOURCE_ROOT", str(updated))
    assert event_pack_dir(home, "hsr", "example-event") == updated / EXAMPLE
    assert EventMemory(home, EVENT).context["package_digest"] != digest
    assert all(p.read_bytes() == b"preserve" for p in (profile, model, trace))
    assert load_reflections(home, EVENT)[-1]["title"] == "精简经验" and path.is_file()

    # A complete installed user pack shadows the entire bundle, without file-level merging.
    shutil.copytree(resources / EXAMPLE, home / EXAMPLE)
    (home / EXAMPLE / "references/reflections.jsonl").unlink()
    assert event_pack_dirs(home) == [home / EXAMPLE]
    assert [r["title"] for r in load_reflections(home, EVENT)] == ["精简经验"]
    with Registry(home / "data/events.sqlite") as registry:
        assert len(registry.index(home / "event_packs")) == 1
        assert Path(registry.get(EVENT)["path"]) == home / EXAMPLE
    user_index = home / "game_packs/hsr/index.md"
    user_index.parent.mkdir(parents=True)
    user_index.write_text("个人索引", encoding="utf-8")
    assert event_details(home, EVENT, "", "", "full")["game_index"] == "个人索引"


def test_bundled_graph_and_skill_no_bytecode(installed, monkeypatch):
    home, resources, _ = installed
    monkeypatch.delenv("SAVEMYLIVER_RESOURCE_ROOT")
    pkg = Path(scaffold(resources, "hsr", "new-event", "新建活动")["path"])
    (pkg / "skills/test.py").write_text("def step(ctx): return 42\n", encoding="utf-8")
    monkeypatch.setenv("SAVEMYLIVER_RESOURCE_ROOT", str(resources))
    assert load_graph(home, "hsr.new-event")[0] == pkg
    assert _load_skill_callable(pkg, "skills/test.py:step")(None) == 42
    assert not (pkg / "skills/__pycache__").exists()


def test_precedence_and_fail_closed(installed, monkeypatch):
    home, resources, cwd = installed
    assert resolve_root() == home
    assert resolve_root(cwd) == cwd
    with pytest.raises(ValueError, match="overlap"):
        resolve_root(resources / "local")
    with pytest.raises(ValueError, match="overlap"):
        resolve_root(resources.parent)
    monkeypatch.delenv("SAVEMYLIVER_HOME")
    monkeypatch.delenv("XDG_DATA_HOME", raising=False)
    monkeypatch.setenv("LOCALAPPDATA", str(home.parent / "本地 数据"))
    assert resolve_root() == home.parent / "本地 数据/SaveMyLiver"
    monkeypatch.setenv("SAVEMYLIVER_RESOURCE_ROOT", "relative/path")
    with pytest.raises(ValueError, match="absolute"):
        resolve_root()
    monkeypatch.setenv("SAVEMYLIVER_RESOURCE_ROOT", str(resources.parent / "missing"))
    with pytest.raises(FileNotFoundError):
        resolve_root()
    monkeypatch.delenv("SAVEMYLIVER_RESOURCE_ROOT")
    assert resolve_root() == cwd
    assert resolve_root(home) == home
    monkeypatch.setenv("SAVEMYLIVER_HOME", "user_data")
    with pytest.raises(ValueError, match="absolute"):
        resolve_root()


@pytest.mark.skipif(os.name == "nt", reason="POSIX installed data home")
def test_linux_installed_entrypoints_agree_on_xdg_without_moving_data(installed, monkeypatch):
    home, resources, cwd = installed
    xdg = home.parent / "自选 XDG 路径"
    legacy = home.parent / "原有位置"
    monkeypatch.delenv("SAVEMYLIVER_HOME")
    monkeypatch.delenv("XDG_DATA_HOME", raising=False)
    monkeypatch.setenv("XDG_DATA_HOME", str(xdg))
    monkeypatch.setenv("LOCALAPPDATA", str(legacy))

    def product(*args):
        result = subprocess.run(
            [sys.executable, "-m", "savemyliver.commands.product", *args],
            check=True, capture_output=True, encoding="utf-8", timeout=20,
        )
        return json.loads(result.stdout)

    expected = xdg / "SaveMyLiver"
    assert Path(cli("doctor")["root"]) == expected
    assert Path(product("--resources", str(resources), "doctor")["home"]) == expected
    assert not expected.exists() and not legacy.exists()

    monkeypatch.setenv("XDG_DATA_HOME", "ignore-this-relative-path")
    assert Path(cli("doctor")["root"]) == legacy / "SaveMyLiver"
    assert Path(product("--home", str(home), "--resources", str(resources), "doctor")["home"]) == home
    assert not list(cwd.iterdir())


def test_linked_draft_cannot_write_into_bundle(installed):
    home, resources, _ = installed
    (home / "local").mkdir(parents=True)
    try:
        (home / "local/drafts").symlink_to(resources / "event_packs", target_is_directory=True)
    except OSError:
        pytest.skip("directory symlinks unavailable")
    with pytest.raises(ValueError, match="linked"):
        record_reflection(home, EVENT, "禁止", "跨目录写入")
    assert not (resources / EXAMPLE / "references/reflections.jsonl").exists()


def test_fresh_stdio_catalog_lists_reference_packs_without_indexing(installed):
    home, resources, cwd = installed
    author = home / EXAMPLE
    shutil.copytree(resources / EXAMPLE, author)
    malformed = resources / "event_packs/hsr/bad"
    malformed.mkdir()
    (malformed / "event.yaml").write_text("[", encoding="utf-8")
    next_pack = resources / "event_packs/hsr/second-example"
    shutil.copytree(resources / EXAMPLE, next_pack)
    manifest = next_pack / "event.yaml"
    manifest.write_text(manifest.read_text("utf-8").replace(EVENT, "hsr.second-example"), encoding="utf-8")
    params = StdioServerParameters(
        command=sys.executable, args=["-m", "savemyliver", "mcp"], cwd=cwd,
        env={k: os.environ[k] for k in ("SAVEMYLIVER_HOME", "SAVEMYLIVER_RESOURCE_ROOT", "PYTHONPATH")},
    )

    async def scenario():
        async with asyncio.timeout(30):
            async with stdio_client(params) as (reader, writer), ClientSession(reader, writer) as client:
                await client.initialize()

                async def catalog(**kwargs):
                    result = await client.call_tool("event_context", {"detail": "catalog", **kwargs})
                    assert not result.isError, result.content
                    return json.loads(result.content[0].text)

                first = await catalog(game="hsr", limit=1)
                row, = first["entries"]
                assert row["event_id"] == EVENT and row["source"] == "user"
                assert row["availability"] == "reference_only" and first["unavailable"] == 1
                assert first["next_cursor"] == EVENT
                last = await catalog(game="hsr", limit=1, after=first["next_cursor"])
                row, = last["entries"]
                assert row["event_id"] == "hsr.second-example" and row["source"] == "bundled"
                assert last["next_cursor"] is None
                assert (await catalog(query="SECOND-example"))["entries"] == [row]
                assert (await catalog(game="ww"))["entries"] == []

    asyncio.run(scenario())
    assert not (home / "data").exists() and not (home / "runs").exists() and not list(cwd.iterdir())

def test_catalog_ignores_other_games_invalid_paths_and_does_not_reveal_shadowed_pack(installed):
    from savemyliver.catalog.discovery import discover_events

    home, _, _ = installed
    bad = home / "event_packs/zzz/broken"
    bad.parent.mkdir(parents=True)
    try:
        bad.symlink_to(home / "nonexistent", target_is_directory=True)
    except OSError:
        pytest.skip("directory symlinks unavailable")
    assert discover_events(home, game="hsr")["entries"][0]["event_id"] == EVENT
    assert discover_events(home, game="zzz")["unavailable"] == 1
    masked = home / EXAMPLE
    masked.parent.mkdir(parents=True)
    masked.symlink_to(home / "missing pack", target_is_directory=True)
    result = discover_events(home, game="hsr")
    assert result["unavailable"] == 1 and result["entries"] == []
