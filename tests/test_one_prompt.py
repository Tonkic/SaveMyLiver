"""Offline MCP flow and fail-closed regression cases for first use."""

import asyncio
import importlib.util
import random
import subprocess
import sys
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from threading import Event
from types import SimpleNamespace

import pytest
from PIL import Image

from savemyliver.backends.yomori import conditional_queue
from savemyliver.catalog.distribution import approve_local_pack
from savemyliver.catalog.profile import GAME_CATALOG, load_profile, save_profile
from savemyliver.execution.window_lease import WindowLease, window_lock_dir
from savemyliver.interfaces import game_mcp
from savemyliver.knowledge.storage import read_json
from savemyliver.knowledge.ui_templates import save_candidate
from savemyliver.orchestration import daily_guidance, journey, onboarding, routines
from savemyliver.orchestration.daily_evidence import baseline, inspect_log, log_file
from savemyliver.orchestration.event_context import inspect_event
from savemyliver.orchestration.graph_runner import run_event_graph

URL = "http://127.0.0.1:23100/mcp/"


class FakeConditional:
    """Offline transaction: read + compare + reserve without yielding to another edit."""

    def __init__(self, tasks, calls):
        self.tasks, self.calls = tasks, calls
        self.finish = "f" * 64
        self.controller_id = "qa-controller-1"
        self.receipts = {}
        self.launched = []
        self.before_compare = lambda: None
        self.drop_reply = False

    def snapshot(self):
        rows = [dict(task_id=t["name"], channel_id=t["channelId"], task_ref=t["taskRef"],
                     binding_digest=routines.fingerprint(t["taskRef"]))
                for t in self.tasks if t["enabled"]]
        return dict(contract="conditional-queue-v1", controller_id=self.controller_id, revision=routines.fingerprint(self.tasks),
                    finish_digest=self.finish, tasks=rows, executable=True, max_channels=1, finish_policy="keep",
                    blocker=None)

    def start(self, request):
        self.calls.append("start")
        self.before_compare()
        key = request["operation_id"]
        if key in self.receipts:
            existing, response = self.receipts[key]
            return response if existing == request else dict(controller_id=self.controller_id, operation_id=key, status="conflict", terminal=True, is_running=False, never_dispatched=True, run_id=None)
        channel = request.get("scope_channel")
        current = self.snapshot_for(channel) if channel is not None else self.snapshot()
        current = {key: current[key] for key in ("controller_id", "contract", "revision", "finish_digest", "tasks")}
        if channel is not None:
            current["scope_channel"] = channel
        current["tasks"] = [{k: v for k, v in row.items() if k != "task_ref"} for row in current["tasks"]]
        if current == {k: v for k, v in request.items() if k != "operation_id"}:
            self.launched.extend(t["task_id"] for t in request["tasks"])
            response = dict(controller_id=self.controller_id, operation_id=key, status="accepted", run_id="test-" + key, is_running=True, terminal=False, never_dispatched=False)
        else:
            response = dict(controller_id=self.controller_id, operation_id=key, status="conflict", terminal=True, is_running=False, never_dispatched=True, run_id=None)
        self.receipts[key] = (request, response)
        if self.drop_reply:
            raise TimeoutError("offline lost response")
        return response

    def receipt(self, key):
        return self.receipts.get(key, ({}, {}))[1]

    def finish_run(self, key, status="completed"):
        request, prior = self.receipts[key]
        reply = {**prior, "status": status, "terminal": True, "is_running": False}
        self.receipts[key] = request, reply
        return reply

    def cancel(self, request):
        key = request["operation_id"]
        if request["controller_id"] != self.controller_id or key not in self.receipts:
            raise NotImplementedError("no scoped cancellation for this fake operation")
        self.calls.append("stop")
        return self.finish_run(key, "cancelled")


@pytest.fixture
def local(tmp_path, monkeypatch):
    ch = dict(id="abc", name="gamer", state="Connected", agentOnline=True, mcpReady=True,
              width=1920, height=1080, clientMode="direct_gpu")
    status = {"channels": [ch], "controlAllowed": True, "queue": {"isRunning": False}}
    tasks = [dict(name=g, projectId=GAME_CATALOG[g]["yomori_script_id"], channelId="abc",
                  taskRef=str(i)*64, enabled=True, kind="script", index=i)
             for i, g in enumerate(("hsr", "ef"), 1)]
    listing = {"tasks": tasks, "isRunning": False}
    refs = {t["name"]: t["taskRef"] for t in tasks}
    onboarding.bind(tmp_path, URL, status, tasks, dict.fromkeys(refs, "abc"), refs)
    monkeypatch.setattr(routines, "inventory", lambda url: {"tasks": tasks})
    monkeypatch.setattr(game_mcp, "call_mcp", lambda *_a, **_kw: {"structuredContent": status})
    calls = []

    def manage(action, *, task="", **kw):
        if action == "list":
            return listing
        if action == "start":
            pytest.fail("unconditional start must never reach the fake legacy controller")
        calls.append(action)
        if action in ("enable", "disable"):
            item = tasks[int(task)-1]
            item["enabled"] = action == "enable"
            item["taskRef"] = str(item["index"])*64 if item["enabled"] else "d"*64
            return dict(item)
        return {"started": True, "isRunning": True}

    monkeypatch.setattr(game_mcp, "manage_tasks", manage)
    adapter = FakeConditional(tasks, calls)
    monkeypatch.setattr(conditional_queue, "reviewed_adapter", lambda _: adapter)
    server = game_mcp.create_server(tmp_path, yomori_url=URL)

    def call(tool, **args):
        result = asyncio.run(server.call_tool(tool, args))
        return result[1]

    return SimpleNamespace(root=tmp_path, status=status, tasks=tasks, listing=listing,
                           calls=calls, call=call, refs=refs, adapter=adapter)


def test_binding_preserves_other_games_and_rejects_wrong_script(local):
    p = load_profile(local.root)
    p.games["ef"].game_exe = "custom"
    save_profile(local.root, p)
    onboarding.bind(local.root, URL, local.status, local.tasks, {"hsr": "abc"}, {})
    assert load_profile(local.root) == p
    with pytest.raises(ValueError):
        onboarding.bind(local.root, URL, local.status, local.tasks, {"hsr": "abc"}, {"hsr": "2"*64})
    assert load_profile(local.root) == p


@pytest.mark.parametrize("mode", ["confirm", "decline", "uu_busy", "change_before_run"])
def test_installed_desktop_reviews_real_mcp_in_execution_order(local, monkeypatch, mode):
    path = Path(__file__).resolve().parents[1] / "tools/windows/configure.py"
    spec = importlib.util.spec_from_file_location("desktop_worker", path)
    worker = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(worker)
    # A user can reorder tasks independently of the order of their profile.
    local.tasks.reverse()
    prompts, snapshots = [], []

    def scoped(channel):
        snapshots.append(channel)
        snap = {**local.adapter.snapshot(), "scope_channel": channel}
        if mode == "uu_busy":
            snap.update(executable=False, blocker="uu_session_fix_busy")
        return snap

    def dialog(text, *, confirm=False):
        prompts.append(text)
        if confirm and mode == "change_before_run":
            local.tasks.reverse()
        return confirm and mode != "decline"

    monkeypatch.setattr(local.adapter, "snapshot_for", scoped, raising=False)
    monkeypatch.setattr(worker, "dialog", dialog)
    server = game_mcp.create_server(local.root, yomori_url=URL)
    asyncio.run(worker.daily(local.root, server))
    if mode == "uu_busy":
        assert snapshots == ["abc"] and len(prompts) == 1 and "等待" in prompts[0] and "UU" in prompts[0]
    else:
        assert "1. ef：ef（ID：ef）" in prompts[0] and "2. hsr：hsr（ID：hsr）" in prompts[0]
        assert "Keep" in prompts[0]
    assert local.calls == (["start"] if mode == "confirm" else [])
    assert local.adapter.launched == (["ef", "hsr"] if mode == "confirm" else [])


@pytest.mark.parametrize("drift", ["reorder", "delete", "same_name", "external_toggle"])
def test_scope_never_dispatches_legacy_toggle_or_starts_on_pending_recovery(local, drift):
    preview = local.call("daily_scope", games=["hsr"])
    assert not preview["automatic_write_supported"] and not preview["ready"]
    assert preview["proposed_exclusions"] == ["ef"]
    preexisting = local.call("daily_plan", games=["hsr", "ef"])["plan_id"]
    if drift == "reorder":
        local.tasks.reverse()
    elif drift == "delete":
        local.tasks.pop()
    elif drift == "same_name":
        local.tasks[1] = dict(local.tasks[1], taskRef="c" * 64)
    else:
        local.tasks[1]["enabled"] = False
    snapshot = [dict(task) for task in local.tasks]
    pending = local.root / "runs/daily/pending-scope.json"
    with pytest.raises(Exception, match="atomic conditional writes"):
        local.call("daily_scope", games=["hsr"], confirm=True)
    assert not pending.exists()
    # A previous client crashed after journaling but before verified readback.
    pending.write_bytes(b'{"items":[{"game":"ef"}]}')
    assert local.call("daily_scope", restore=True)["pending_recovery"]
    with pytest.raises(Exception, match="atomic conditional writes"):
        local.call("daily_scope", restore=True, confirm=True)
    for action in ("enable", "disable"):
        with pytest.raises(Exception, match="atomic conditional writes"):
            local.call("daily_tasks", action=action, task="1")
    assert not local.call("daily_plan", games=["hsr", "ef"])["ready"]
    with pytest.raises(Exception, match="pending queue recovery"):
        local.call("daily_run", plan_id=preexisting, confirm_scope=True, confirm_finish=True)
    assert local.tasks == snapshot and not local.calls
    assert pending.read_bytes() == b'{"items":[{"game":"ef"}]}'
    local.call("daily_tasks", action="stop")
    assert local.calls == ["stop"]


def test_stale_receipt_and_single_dispatch(local):
    args = {"games": ["hsr", "ef"]}
    pid = local.call("daily_plan", **args)["plan_id"]
    with pytest.raises(Exception, match="confirm"):
        local.call("daily_run", plan_id=pid)
    local.tasks[0]["taskRef"] = "c"*64
    with pytest.raises(Exception, match="changed"):
        local.call("daily_run", plan_id=pid, confirm_scope=True, confirm_finish=True)
    assert not local.calls
    local.tasks[0]["taskRef"] = "1"*64
    assert local.call("daily_run", plan_id=pid, confirm_scope=True, confirm_finish=True)["handoff_confirmed"]
    with pytest.raises(Exception, match="consumed|handoff"):
        local.call("daily_run", plan_id=pid, confirm_scope=True, confirm_finish=True)
    assert local.calls == ["start"]
    local.adapter.finish_run(pid)
    result = local.call("daily_report", plan_id=pid)
    assert result["state"] == "review_required"
    assert result["games"]["hsr"]["goal"] == "unverified"


@pytest.mark.parametrize("game,line,marker", [
    ("ef", "LiaisonGiftTask:未检测到地图状态，发送地图按键", "map_not_detected"),
    ("zzz", "指令[ 吼吼饼铺 ] 节点 移动交互 -> 领取奖励 返回状态 未识别目标文本", "bakery_text_not_found"),
    ("hsr", "任务完成：领取每日实训奖励", "training_reward_step_finished"),
])
def test_only_new_script_signals(tmp_path, game, line, marker, monkeypatch):
    monkeypatch.delenv("SAVEMYLIVER_SCRIPT_ROOT", raising=False)
    path = log_file(tmp_path, game)
    path.parent.mkdir(parents=True)
    path.write_text(line, encoding="utf-8")
    start = baseline(tmp_path, game)
    assert inspect_log(tmp_path, game, start, 0)["log"] == "no_new_data"
    with path.open("a", encoding="utf-8") as stream:
        stream.write(line + " PRIVATE")
    result = inspect_log(tmp_path, game, start, 0)
    assert result["signals"] == {marker: 1} and "PRIVATE" not in str(result)
    path.write_text("changed"*100 + line, encoding="utf-8")
    assert inspect_log(tmp_path, game, start, 0)["log"] == "rotated"


def test_ef_partial_failure_survives_reward_and_exit(local, monkeypatch):
    monkeypatch.delenv("SAVEMYLIVER_SCRIPT_ROOT", raising=False)
    path = log_file(local.root, "ef")
    path.parent.mkdir(parents=True)
    path.write_text("DailyTask:任务失败标记 | old\n", encoding="utf-8")
    pid = local.call("daily_plan", games=list(local.refs))["plan_id"]
    local.call("daily_run", plan_id=pid, confirm_scope=True, confirm_finish=True)
    with path.open("a", encoding="utf-8") as stream:
        stream.write("RegionalBuildTask:买卖货失败: PRIVATE\n"
                     "DailyTask:任务失败标记 | ⭐造装备: 未找到制作按钮，任务失败\n"
                     "DailyTask:任务失败标记 | ⭐造装备: 任务返回 False\n"
                     "DailyTask:任务 ⭐造装备 执行失败\n"
                     "DailyBattleTask:已使用 3 个 应急理智加强剂\n"
                     "DailyRewardTask:日常奖励领取完成\n"
                     "TaskExecutor:Successfully Executed Task, Exiting Game and App!\n")
    local.adapter.finish_run(pid)
    for _ in range(2):
        row = local.call("daily_report", plan_id=pid)["games"]["ef"]
        assert row["goal"] == "unverified" and "PRIVATE" not in str(row)
        assert row["attribution"] == "shared_log_unverified"
        assert row["signals"] == {"regional_trade_failed": 1, "craft_equipment_failed": 1,
                                  "task_failure_markers": 2, "sanity_item_use_events": 1,
                                  "reward_step_finished": 1, "task_executor_finished": 1}


def test_plan_checks_queue_channel_and_authorization(local):
    for key in ("mcpReady", "agentOnline"):
        local.status["channels"][0][key] = False
        assert not local.call("daily_plan", games=list(local.refs))["ready"]
        local.status["channels"][0][key] = True
    local.status["controlAllowed"] = False
    assert not local.call("daily_plan", games=list(local.refs))["ready"]
    assert not local.calls


def test_ww_without_game_or_with_other_client_is_not_ready(local, monkeypatch):
    onboarding.bind(local.root, URL, local.status, [], {"ww": "abc"}, {})
    engine = local.root / "workshop-engine"
    for rel in ("runtime/python.exe", "main_dualpc.py", "assets/coco_annotations.json"):
        path = engine / rel
        path.parent.mkdir(parents=True, exist_ok=True)
        path.touch()
    monkeypatch.setenv("SAVEMYLIVER_OKWW_ENGINE", str(engine))
    monkeypatch.setattr(routines, "rpc", lambda *a, **kw: {"windows": []})
    monkeypatch.setattr(routines, "qt_active", lambda: False)
    plan = local.call("daily_plan", games=["ww"])
    assert not plan["ready"] and "open_ww_window" in plan["games"]["ww"]["issues"]
    win = dict(visible=True, minimized=False, width=1920, height=1080, window_ref="a"*32)
    monkeypatch.setattr(routines, "rpc", lambda *a, **kw: {"windows": [win]})
    pid = local.call("daily_plan", games=["ww"])["plan_id"]
    with pytest.raises(Exception, match="supervision"):
        local.call("daily_run", plan_id=pid, confirm_scope=True, confirm_finish=True)
    monkeypatch.setattr(routines, "qt_active", lambda: True)
    with pytest.raises(Exception, match="changed"):
        local.call("daily_run", plan_id=pid, confirm_scope=True, supervised=True)
    assert not local.calls


def test_draft_journey_and_masked_goal(local):
    event = "hsr.test-journey"
    assert local.call("event_journey", game="hsr", query="no match")["next"] == "observe_then_draft"
    local.call("event_journey", action="draft", event_id=event, name="New event")
    assert local.call("event_journey", game="hsr", query="New event")["next"] == "review_pack"
    with pytest.raises(Exception, match="existing"):
        local.call("event_journey", action="draft", event_id=event, name="New event")
    obs = SimpleNamespace(backend="yomori", target_id="abc", window_id="yomori:abc", source={},
                          requested_xywh=None, full_size=(1920, 1080), yomori_queue_epoch=1,
                          yomori_queue_idle_at_capture=True, captured_monotonic=time.monotonic(),
                          image=Image.new("RGB", (1920, 1080), "white"))

    def save(step):
        return journey.checkpoint(local.root, event, "1.0", step, "reviewed", obs, 1, 15)

    for invalid, value in (("backend", "evidence"), ("target_id", "wrong"),
                           ("yomori_queue_epoch", 2), ("captured_monotonic", 0)):
        previous = getattr(obs, invalid)
        setattr(obs, invalid, value)
        with pytest.raises(ValueError):
            save("entry")
        setattr(obs, invalid, previous)
    save("entry")
    with pytest.raises(ValueError):
        save("rewards")
    save("settlement")
    with pytest.raises(ValueError):
        save("rewards")
    obs.image = Image.new("RGB", (1920, 1080), "blue")
    result = save("rewards")
    assert not result["verified"] and not result["replay_allowed"]
    saved = next(local.root.glob("runs/activity-progress/**/progress.json"))
    image = saved.parent / (read_json(saved)["checkpoints"][-1]["evidence"] + ".png")
    with Image.open(image) as screenshot:
        assert screenshot.getpixel((1918, 1078)) == (24, 24, 28)
        assert screenshot.getpixel((960, 540)) == (0, 0, 255)
    assert journey.progress(local.root, event, "2.0")["state"] == "needs_review"
    assert journey.progress(local.root, event, "1.0")["state"] == "historical_only"


def test_workshop_entry_imports_without_catalog(tmp_path):
    root = Path(__file__).resolve().parents[1]
    code = """import runpy, sys
sys.modules['yaml'] = sys.modules['pydantic'] = None
sys.argv = [sys.argv[1], '--help']
runpy.run_path(sys.argv[0], run_name='__main__')
"""
    result = subprocess.run([sys.executable, "-I", "-c", code, str(root / "tools/okww_yomori_task.py")],
                            cwd=tmp_path, capture_output=True, timeout=20)
    assert result.returncode == 0 and b"--channel-id" in result.stdout, result.stderr


def test_known_graph_version_and_terminal_boundary():
    root = Path(__file__).resolve().parents[1]
    for event in ("zzz.stage-screening", "hsr.ruffy-kitchen"):
        result = journey.plan_activity(root, "", "", event, "other", "")
        assert result["next"] in ("review_version", "review_pack")
        assert not result["replay_allowed"]


def test_draft_to_simulated_graph_then_reject_changed_package(tmp_path, monkeypatch):
    resources = tmp_path / "resources"
    resources.mkdir()
    monkeypatch.setenv("SAVEMYLIVER_RESOURCE_ROOT", str(resources))
    home = tmp_path / "data"
    event = "ef.new-offline-trial"
    path = Path(journey.create_draft(home, event, "Simulated trial")["path"])
    frames = []
    for seed, name in enumerate(("entry_anchor", "complete_anchor")):
        image = Image.new("RGB", (1920, 1080), "black")
        patch = Image.frombytes("RGB", (64, 48), random.Random(seed).randbytes(64 * 48 * 3))
        image.paste(patch, (450, 350))
        frames.append(image)
        save_candidate(home, event, name, image, [450, 350, 64, 48], {"source": "synthetic"},
                       in_pack=True, second_patch=patch.copy())
    _, digest, _, readiness = inspect_event(home, event)
    assert not readiness["ready"] and "Unreviewed" in readiness["reason"]
    approve_local_pack(home, event, digest)
    _, _, plan, readiness = inspect_event(home, event)
    assert readiness["ready"]
    calls, acts = [], []

    async def capture():
        calls.append(True)
        return frames[int(bool(acts))], b""

    async def act(*args, **kwargs):
        acts.append((args, kwargs))
        return {}

    result, _, _ = asyncio.run(run_event_graph(home, event, capture, act, plan=plan))
    assert result["status"] == "completed" and len(acts) == 1 and len(calls) >= 3
    (path / "SKILL.md").write_text("changed", encoding="utf-8")
    assert not inspect_event(home, event)[-1]["ready"]


def test_bound_queue_cannot_skip_review_and_inventory_drift(local, monkeypatch):
    with pytest.raises(Exception, match="daily_plan"):
        local.call("daily_tasks", action="start")
    pid = local.call("daily_plan", games=list(local.refs))["plan_id"]
    with pytest.raises(Exception, match="Finish"):
        local.call("daily_run", plan_id=pid, confirm_scope=True)
    extra = dict(local.tasks[0], taskRef="c" * 64, name="other")
    monkeypatch.setattr(routines, "inventory", lambda url: {"tasks": [*local.tasks, extra]})
    with pytest.raises(Exception, match="changed"):
        local.call("daily_run", plan_id=pid, confirm_scope=True, confirm_finish=True)
    assert local.calls == []
    local.status["controlAllowed"] = False
    with pytest.raises(ValueError, match="authorization"):
        onboarding.bind(local.root, URL, local.status, local.tasks, {"hsr": "abc"}, {})


def test_shared_log_cannot_assert_success_for_another_instance(local, monkeypatch):
    pid = local.call("daily_plan", games=list(local.refs))["plan_id"]
    local.call("daily_run", plan_id=pid, confirm_scope=True, confirm_finish=True)
    monkeypatch.setattr(routines, "inspect_log", lambda *args: {"signals": {"routine_finished": 1}})
    local.adapter.finish_run(pid)
    for _ in range(2):
        row = local.call("daily_report", plan_id=pid)["games"]["hsr"]
        assert row["attribution"] == "shared_log_unverified"
        assert row["goal"] == "unverified" and "script" not in row



def test_guide_cold_start_recomputes_without_writes(tmp_path, monkeypatch):
    status = {}
    monkeypatch.setattr(game_mcp, "call_mcp", lambda *a, **kw: {"structuredContent": status})
    srv = game_mcp.create_server(tmp_path, yomori_url=URL)

    def guide():
        return asyncio.run(srv.call_tool("game_setup", {"action": "guide"}))[1]

    assert guide()["next"] == "check_install_start_or_enable_yomori_mcp"
    status.update(queue={"isRunning": False}, channels=[], controlAllowed=False)
    assert guide()["next"] == "authorize_control_in_yomori"
    status["controlAllowed"] = True
    assert guide()["next"] == "create_private_channel_in_yomori"
    channel = dict(id="abc", name="PRIVATE", state="Disconnected", agentOnline=True, mcpReady=True)
    status["channels"].append(channel)
    assert guide()["next"] == "review_and_connect_channel"
    channel["state"] = "Connected"
    scripts = {"tasks": [], "entries": []}
    monkeypatch.setattr(onboarding, "inventory", lambda _: scripts)
    result = guide()
    assert set(result["games"]) == {"ww", "ef", "zzz", "hsr"}
    assert not result["login_verified"] and "PRIVATE" not in str(result)
    assert all(g["next"] == "verify_game_login_and_bind_channel" for g in result["games"].values())
    assert load_profile(tmp_path) is None
    onboarding.bind(tmp_path, URL, status, [], {"hsr": "abc"}, {})
    scripts["entries_known"] = False
    assert guide()["games"]["hsr"]["next"] == "check_script_inventory"
    scripts["entries_known"] = True
    assert guide()["games"]["hsr"]["next"] == "preview_download"
    entry = {"projectId": "sra", "entryId": "app", "needsManualSetup": True}
    scripts["entries"].append(entry)
    assert guide()["games"]["hsr"]["next"] == "manual_script_setup"
    entry["needsManualSetup"] = False
    assert guide()["games"]["hsr"]["next"] == "preview_create"
    scripts["tasks"].append(dict(name="SRA", taskRef="a" * 64, projectId="sra",
                                 channelId="abc", customArguments="PRIVATE"))
    assert guide()["games"]["hsr"]["next"] == "review_and_bind_task"
    assert "PRIVATE" not in str(guide())
    status["queue"]["isRunning"] = True
    assert guide()["next"] == "wait_for_queue_idle"


def failed_attempt(local, monkeypatch, *, failure=True):
    monkeypatch.delenv("SAVEMYLIVER_SCRIPT_ROOT", raising=False)
    monkeypatch.setattr(onboarding, "inventory", lambda url: {"tasks": local.tasks, "entries": []})
    path = log_file(local.root, "ef")
    path.parent.mkdir(parents=True)
    # Operator scopes the queue in Yomori's UI; no legacy MCP write.
    local.tasks[0]["enabled"] = False
    pid = local.call("daily_plan", games=["ef"])["plan_id"]
    local.call("daily_run", plan_id=pid, confirm_scope=True, confirm_finish=True)
    time.sleep(0.02)
    path.write_text(("DailyBattleTask:未发现奖励领取点\nDailyTask:发生异常，终止游戏\n"
                     "DailyBattleTask:扣除本轮消耗理智: 80\n" if failure else "") +
                    "TaskExecutor:Successfully Executed Task, Exiting Game and App!\n", encoding="utf-8")
    local.adapter.finish_run(pid, "failed" if failure else "completed")
    result = local.call("daily_report", plan_id=pid)
    assert not result["retry_allowed"]
    if failure:
        assert result["games"]["ef"]["review_flags"] == [
            "battle_reward_missing", "execution_aborted", "review_resource_use"]
    local.tasks[0]["enabled"] = True
    local.calls.clear()
    return dict(games=["hsr", "ef"], defer_from=pid)


def test_deferral_remains_preview_only_even_with_exact_confirmation(local, monkeypatch):
    args = failed_attempt(local, monkeypatch)
    preview = local.call("daily_plan", **args)
    assert preview["deferred"] == ["ef"] and preview["remaining"] == ["hsr"]
    assert not preview["automatic_write_supported"] and not preview["ready"] and "plan_id" not in preview
    for confirmed, token in ((False, ""), (True, "wrong"), (True, preview["preview"])):
        with pytest.raises(Exception, match="atomic conditional writes"):
            local.call("daily_scope", **args, confirm=confirmed, preview=token)
    assert not local.calls and all(t["enabled"] for t in local.tasks)
    assert not (local.root / "runs/daily/pending-scope.json").exists()


@pytest.mark.parametrize("case", ["changed", "busy", "success", "alone", "wrong_host", "expired", "new_epoch"])
def test_deferral_refuses_unsafe_or_unrelated_evidence(local, monkeypatch, case):
    args = failed_attempt(local, monkeypatch, failure=case != "success")
    if case == "changed":
        local.tasks[1]["taskRef"] = "c" * 64
    elif case == "busy":
        local.status["queue"]["isRunning"] = True
    elif case == "alone":
        args["games"] = ["ef"]
    elif case == "wrong_host":
        plan = routines.plan_path(local.root, args["defer_from"])
        plan.write_bytes(routines.json_bytes({**read_json(plan), "endpoint": "elsewhere"}))
    elif case == "expired":
        from savemyliver.orchestration import daily_guidance
        monkeypatch.setattr(daily_guidance, "time", SimpleNamespace(time=lambda: time.time() + 86401))
    elif case == "new_epoch":
        local.call("daily_tasks", action="stop")
        local.calls.clear()
    with pytest.raises(Exception, match="changed|failure signal|at least|same endpoint|stale"):
        local.call("daily_plan", **args)
    assert local.calls == []


def test_settings_capability_does_not_trust_configured_tool_server(local, monkeypatch):
    profile = load_profile(local.root)
    profile.games["ef"].script_mcp_url = "http://127.0.0.1:24111/mcp/"
    save_profile(local.root, profile)

    def unexpected_rpc(*_args, **_kwargs):
        pytest.fail("the capability check must not contact any MCP server")

    monkeypatch.setattr(game_mcp, "call_mcp", unexpected_rpc)
    capability = local.call("game_setup", action="capabilities", game="ef")
    assert capability["script_mcp_configured"] is True
    assert capability["adapter_status"] == "no_reviewed_daily_settings_adapter"
    assert "snapshot_compare_write_readback" in capability["required_for_settings"]
    assert capability["settings_write_supported"] is False
    assert capability["rollback_supported"] is False
    assert capability["single_subtask_retry_supported"] is False
    assert "24111" not in str(capability)
    assert not local.calls
    with pytest.raises(Exception, match="supported game"):
        local.call("game_setup", action="capabilities", game="unknown")


def test_daily_diagnosis_distinguishes_reward_hint_from_actual_reward():
    report = {"state": "queue_error", "games": {
        "ef": {"log": "new_data", "partial": False, "signals": {
            "task_executor_finished": 1, "reward_step_finished": 1, "sanity_spent": 2,
            "battle_reward_missing": 1, "execution_aborted": 1,
        }},
        "hsr": {"log": "rotated", "partial": True, "signals": {"routine_finished": 1}},
    }}
    result = daily_guidance.advise(report)
    ef = result["games"]["ef"]["diagnosis"]
    assert ef["script_end_hint"] and ef["reward_log_hint"]
    assert ef["game_reward_verified"] is False
    assert ef["next"] == "manual_diagnosis_without_replay"
    assert ef["manual_checks"][0] == "verify_resources_consumed_do_not_replay"
    assert "inspect_battle_settlement_and_unclaimed_rewards" in ef["manual_checks"]
    assert result["games"]["hsr"]["diagnosis"]["script_end_hint"] is False
    assert result["games"]["hsr"]["diagnosis"]["next"] == "verify_log_attribution_and_visible_rewards"
    assert result["retry_allowed"] is False


@pytest.mark.parametrize(("state", "next_step"), [
    ("runner_launched", "await_terminal_or_verify_stop"),
    ("review_required", "check_visible_daily_rewards"),
    ("unconfirmed_or_failed", "verify_workshop_exit_and_bound_world"),
])
def test_ww_diagnosis_never_promotes_runner_exit_to_accepted_reward(state, next_step):
    report = {"state": state, "games": {"ww": {"outcome": "reward_review_required"}}}
    diagnosis = daily_guidance.advise(report)["games"]["ww"]["diagnosis"]
    assert diagnosis["next"] == next_step
    assert not diagnosis["script_end_hint"]
    assert not diagnosis["game_reward_verified"]


@pytest.mark.parametrize("active", [True, False, None])
@pytest.mark.parametrize("abnormal", [True, False, None])
def test_queue_activity_is_independent_from_abnormal(local, monkeypatch, active, abnormal):
    pid = start_queue(local)
    monkeypatch.setattr(routines, "inspect_log", lambda *a: {
        "log": "new_data", "partial": False, "signals": {"task_failure_markers": 1}})
    local.status["queue"].update(isRunning=active, hasAbnormal=abnormal)
    if active is False:
        local.adapter.finish_run(pid, "failed" if abnormal is True else "completed")
    result = local.call("daily_report", plan_id=pid)
    assert result["queue_state"] == {True: "running", False: "idle", None: "unknown"}[active]
    assert result["queue_abnormal"] is abnormal
    assert not result["retry_allowed"]
    row = result["games"]["ef"]
    final = routines.plan_path(local.root, pid).with_name("final.json")
    if active is False:
        assert final.exists() and row["diagnosis"]["next"] == "manual_diagnosis_without_replay"
        assert result["state"] == ("queue_error" if abnormal is True else "review_required")
        assert local.call("daily_report", plan_id=pid) == result
    else:
        assert not final.exists() and row["diagnosis"]["next"] == "await_terminal_or_verify_stop"
        assert result["state"] == ("running" if active is True else "interrupted_or_unknown")
        local.status["queue"]["isRunning"] = False
        local.adapter.finish_run(pid)
        assert local.call("daily_report", plan_id=pid)["queue_state"] == "idle"
        assert final.exists()


def start_queue(local):
    pid = local.call("daily_plan", games=["hsr", "ef"])["plan_id"]
    local.call("daily_run", plan_id=pid, confirm_scope=True, confirm_finish=True)
    return pid


def test_resource_warning_survives_rotation_stop_and_restart_but_not_new_plan(local, monkeypatch):
    status = {"log": "new_data", "partial": False, "signals": {"sanity_spent": 2}}
    monkeypatch.setattr(routines, "inspect_log", lambda *a: status)
    pid = start_queue(local)
    local.status["queue"]["isRunning"] = True
    with ThreadPoolExecutor(2) as pool:
        reads = list(pool.map(lambda _: local.call("daily_report", plan_id=pid), range(2)))
    # A competing receipt reader may return unknown rather than read logs without proof.
    assert any("review_resource_use" in r["games"]["ef"]["review_flags"] for r in reads)
    assert "review_resource_use" in local.call("daily_report", plan_id=pid)["games"]["ef"]["review_flags"]
    status = {"log": "rotated"}
    assert local.call("daily_report", plan_id=pid)["games"]["ef"]["observed_resource_risk"]["markers"] == [
        "sanity_spent"]
    local.call("daily_tasks", action="stop")
    local.status["queue"]["isRunning"] = False
    reloaded = game_mcp.create_server(local.root, yomori_url=URL)
    status = {"log": "new_data", "partial": False, "signals": {"sanity_item_use_events": 9}}
    stopped = asyncio.run(reloaded.call_tool("daily_report", {"plan_id": pid}))[1]
    row = stopped["games"]["ef"]
    assert stopped["state"] == "interrupted_or_unknown" and not stopped["retry_allowed"]
    assert row["review_flags"] == ["review_resource_use"] and "signals" not in row
    assert row["observed_resource_risk"]["markers"] == ["sanity_spent"]
    assert not row["observed_resource_risk"]["amount_and_account_confirmed"]
    status = {"log": "unavailable"}
    later = start_queue(local)
    assert "observed_resource_risk" not in local.call("daily_report", plan_id=later)["games"]["ef"]


def test_stop_does_not_wait_on_log_reads_or_record_cross_epoch_data(local, monkeypatch):
    entered, release = Event(), Event()
    pid = start_queue(local)
    local.status["queue"]["isRunning"] = True

    def delayed(*args):
        entered.set()
        assert release.wait(10)
        return {"log": "new_data", "partial": False, "signals": {"sanity_spent": 1}}

    monkeypatch.setattr(routines, "inspect_log", delayed)
    with ThreadPoolExecutor(2) as pool:
        report = pool.submit(local.call, "daily_report", plan_id=pid)
        try:
            assert entered.wait(5)
            stop = pool.submit(local.call, "daily_tasks", action="stop")
            assert stop.result(timeout=5)["action"] == "stop"
        finally:
            release.set()
        result = report.result(timeout=5)
    assert result["state"] == "interrupted_or_unknown" and not result["retry_allowed"]
    assert "observed_resource_risk" not in result["games"]["ef"]


def test_unbound_legacy_final_does_not_import_resource_warning(local, monkeypatch):
    pid = start_queue(local)
    path = routines.plan_path(local.root, pid)
    receipt = read_json(path.with_name("receipt.json"))
    path.with_name("final.json").write_bytes(routines.json_bytes({
        "plan_id": pid, "epoch": receipt["epoch"], "started_at": receipt["started_at"],
        "state": "queue_error", "games": {"ef": {"signals": {"sanity_spent": 2}}},
    }))
    local.call("daily_tasks", action="stop")
    result = local.call("daily_report", plan_id=pid)
    assert result["state"] == "interrupted_or_unknown" and not result["retry_allowed"]
    assert result["games"]["ef"]["review_flags"] == []


@pytest.mark.parametrize("payload", [
    {},
    {"tasks": [], "entries": None},
    {"tasks": [], "entries": {}},
    {"tasks": [], "entries": [123]},
    {"tasks": [], "entries": [{"projectId": "okef", "entry": None}]},
    {"tasks": [], "entries": [{"projectId": "okef", "entry": {"needsManualSetup": "PRIVATE"}}]},
    {"tasks": ["PRIVATE"], "entries": []},
])
def test_guide_malformed_inventory_preserves_other_steps(local, monkeypatch, payload):
    profile = load_profile(local.root)
    profile.games["ef"].daily_task_ref = ""
    save_profile(local.root, profile)
    monkeypatch.setattr(onboarding, "rpc", lambda *a, **kw: payload)
    guide = local.call("game_setup", action="guide")
    assert guide["games"]["ef"]["next"] == "check_script_inventory"
    assert guide["games"]["ww"]["next"] == "verify_game_login_and_bind_channel"
    assert "PRIVATE" not in str(guide) and not local.calls


def test_bad_entry_does_not_hide_another_games_valid_binding(local, monkeypatch):
    monkeypatch.setattr(onboarding, "rpc", lambda *a, **kw: {
        "tasks": local.tasks, "entries": [{"projectId": "okef", "entry": None}]})
    profile = load_profile(local.root)
    profile.games["ef"].daily_task_ref = ""
    save_profile(local.root, profile)
    rows = local.call("game_setup", action="guide")["games"]
    assert rows["ef"]["next"] == "review_and_bind_task" and rows["hsr"]["next"] == "daily_plan"


@pytest.mark.parametrize(("which", "expected"), [
    ("correct", "review_and_bind_task"),
    ("multi", "review_multiple_task_candidates"),
    ("conflict", "preview_download"),
    ("unknown", "review_unidentified_wrapper_manually"),
    ("cross_channel", "preview_download"),
])
def test_guide_and_bind_share_candidate_rules(local, monkeypatch, which, expected):
    profile = load_profile(local.root)
    profile.games["ef"].daily_task_ref = ""
    save_profile(local.root, profile)
    task = dict(local.tasks[1], type="wrapper")
    if which == "conflict":
        task["projectId"] = "sra"
    elif which == "unknown":
        task["projectId"] = None
    elif which == "cross_channel":
        task["channelId"] = "other"
    tasks = [task] + ([dict(task, name="other", taskRef="a" * 64)] if which == "multi" else [])
    monkeypatch.setattr(onboarding, "rpc", lambda *a, **kw: {"tasks": tasks, "entries": []})
    assert local.call("game_setup", action="guide")["games"]["ef"]["next"] == expected
    if which in ("conflict", "cross_channel"):
        with pytest.raises(ValueError, match="wrong script|channel mismatch"):
            onboarding.pinned(tasks, "ef", "abc", task["taskRef"])
    else:
        assert onboarding.pinned(tasks, "ef", "abc", task["taskRef"]) == task
    assert not local.calls


def test_terminal_cache_does_not_override_current_busy_or_unknown_queue(local):
    pid = start_queue(local)
    local.adapter.finish_run(pid)
    assert local.call("daily_report", plan_id=pid)["state"] == "review_required"
    for active in (True, None):
        local.status["queue"]["isRunning"] = active
        result = local.call("daily_report", plan_id=pid)
        assert result["queue_state"] == ("running" if active else "unknown")
        assert result["games"]["ef"]["diagnosis"]["next"] == "await_terminal_or_verify_stop"
        assert not result["retry_allowed"]


@pytest.mark.parametrize("incomplete", [False, True])
def test_old_or_partial_controller_only_allows_queue_preflight(local, monkeypatch, incomplete):
    old = local.call("daily_plan", games=["hsr", "ef"])["plan_id"]
    adapter = SimpleNamespace(snapshot=lambda: {"contract": "conditional-queue-v1"}) if incomplete else None
    monkeypatch.setattr(conditional_queue, "reviewed_adapter", lambda _: adapter)
    preview = local.call("daily_plan", games=["hsr", "ef"])
    assert preview["preflight_ready"] and not preview["ready"] and not preview["execution_supported"]
    assert "plan_id" not in preview and preview["next"] == "review_and_start_manually_in_yomori"
    for act in ("start", " StArT "):
        with pytest.raises(Exception, match="use daily_plan and daily_run"):
            local.call("daily_tasks", action=act)
    if incomplete:
        with pytest.raises(Exception, match="conditional snapshot"):
            local.call("daily_run", plan_id=old, confirm_scope=True, confirm_finish=True)
    else:
        with pytest.raises(Exception, match="conditional start required"):
            local.call("daily_run", plan_id=old, confirm_scope=True, confirm_finish=True)
    assert not local.calls
    assert not list((local.root / "runs").rglob("receipt.json"))
    assert not list((local.root / "runs").rglob("yomori_queue_handoff.json"))


@pytest.mark.parametrize("change", ["insert", "delete", "replace", "finish", "reorder"])
@pytest.mark.parametrize("when", ["before_recheck", "inside_transaction"])
def test_conditional_scope_drift_never_launches(local, change, when):
    pid = local.call("daily_plan", games=["hsr", "ef"])["plan_id"]

    def edit():
        if change == "insert":
            local.tasks.append(dict(local.tasks[-1], name="extra", taskRef="e" * 64))
        elif change == "delete":
            local.tasks.pop()
        elif change == "replace":
            local.tasks[-1] = dict(local.tasks[-1], taskRef="e" * 64)
        elif change == "reorder":
            local.tasks.reverse()
        else:
            local.adapter.finish = "e" * 64

    args = dict(plan_id=pid, confirm_scope=True, confirm_finish=True)
    if when == "before_recheck":
        edit()
        with pytest.raises(Exception, match="changed"):
            local.call("daily_run", **args)
        assert not local.calls
    else:
        local.adapter.before_compare = edit
        assert local.call("daily_run", **args)["state"] == "refused"
        assert local.calls == ["start"]
    assert not local.adapter.launched


def test_lost_response_recovered_by_read_after_restart_never_resubmits(local):
    pid = local.call("daily_plan", games=["hsr", "ef"])["plan_id"]
    local.adapter.drop_reply = True
    args = dict(plan_id=pid, confirm_scope=True, confirm_finish=True)
    assert local.call("daily_run", **args)["state"] == "dispatch_unknown"
    sentinel = local.root / "runs/locks/yomori_queue_handoff.json"
    assert sentinel.exists()
    with pytest.raises(Exception, match="handoff"):
        local.call("daily_run", **args)
    assert local.calls == ["start"]
    local.status["queue"]["isRunning"] = True
    reloaded = game_mcp.create_server(local.root, yomori_url=URL)
    result = asyncio.run(reloaded.call_tool("daily_report", {"plan_id": pid}))[1]
    assert result["run_id"] == "test-" + pid and result["state"] == "running"
    assert sentinel.exists() and local.adapter.launched == ["hsr", "ef"]
    with pytest.raises(Exception, match="consumed|handoff"):
        local.call("daily_run", **args)
    assert local.calls == ["start"]
    request, reply = local.adapter.receipts[pid]
    assert local.adapter.start(request) == reply and local.adapter.launched == ["hsr", "ef"]


@pytest.mark.parametrize(("field", "value", "next_step"), [
    ("queue", None, "check_yomori_queue_status"),
    ("queue", {}, "check_yomori_queue_status"),
    ("queue", {"isRunning": "false"}, "check_yomori_queue_status"),
    ("channels", None, "check_yomori_channels"),
    ("channels", [None], "check_yomori_channels"),
    ("channels", [{"id":"abc"}, {"id":"ABC"}], "check_yomori_channels"),
    ("controlAllowed", "true", "check_yomori_control_status"),
])
def test_malformed_controller_returns_same_safe_next_step(local, monkeypatch, field, value, next_step):
    monkeypatch.setattr(onboarding, "rpc", lambda *a, **kw: local.status)
    previous = local.status[field]
    local.status[field] = value
    for tool, args in (("game_setup", {"action":"guide"}), ("game_setup", {"action":"scan"}),
                       ("daily_plan", {"games":["hsr", "ef"]})):
        assert local.call(tool, **args)["next"] == next_step
    assert not local.calls
    local.status[field] = previous
    monkeypatch.setattr(onboarding, "inventory", lambda _: {"tasks": local.tasks, "entries": []})
    assert local.call("game_setup", action="guide")["next"] == "review_game_steps"


@pytest.mark.parametrize("format_", ["legacy", "foreign", "invalid_json", "invalid_rows"])
def test_historical_bytes_never_backfilled_or_replaced(local, monkeypatch, format_):
    pid = start_queue(local)
    path = routines.plan_path(local.root, pid)
    receipt = read_json(path.with_name("receipt.json"))
    final = path.with_name("final.json")
    old = {"plan_id": pid, "epoch": receipt["epoch"], "started_at": receipt["started_at"],
           "state": "queue_error", "games": {"ef": {"signals": {"sanity_spent": 2}}}}
    if format_ == "foreign":
        old["plan_id"] = "not-this-plan"
    elif format_ == "invalid_rows":
        old["games"]["ef"] = None
    raw = b"{invalid" if format_ == "invalid_json" else routines.json_bytes(old)
    final.write_bytes(raw)
    monkeypatch.setattr(routines, "inspect_log", lambda *a: pytest.fail("no log backfill for an existing final"))
    with ThreadPoolExecutor(2) as pool:
        results = list(pool.map(lambda _: local.call("daily_report", plan_id=pid), range(2)))
    local.call("daily_tasks", action="stop")
    reloaded = game_mcp.create_server(local.root, yomori_url=URL)
    results.append(asyncio.run(reloaded.call_tool("daily_report", {"plan_id":pid}))[1])
    for result in results:
        assert result["state"] == "interrupted_or_unknown"
        assert not result["games"]["ef"]["diagnosis"]["reward_log_hint"]
        assert not result["retry_allowed"]
    assert final.read_bytes() == raw


def test_conditional_start_locks_finish_channels_until_authoritative_handoff(local, monkeypatch):
    # This channel has no visible daily task but can receive implicit Finish work.
    local.status["channels"].append(dict(id="finish-only", name="other"))
    pid = local.call("daily_plan", games=["hsr", "ef"])["plan_id"]
    lock_dir = window_lock_dir(local.root)
    args = dict(plan_id=pid, confirm_scope=True, confirm_finish=True)
    with WindowLease(lock_dir, "yomori:finish-only"):
        with pytest.raises(Exception, match="active input owner"):
            local.call("daily_run", **args)
    assert not local.calls
    original = local.adapter.start
    polls = []

    def start(request):
        return {**original(request), "is_running": False}

    def receipt(operation_id):
        for channel in ("abc", "finish-only", "daily-queue"):
            with pytest.raises(RuntimeError, match="active input owner"), WindowLease(lock_dir, f"yomori:{channel}"):
                pytest.fail("the lease must still be held while upstream acknowledges start")
        polls.append(operation_id)
        return {**local.adapter.receipts[operation_id][1], "is_running": len(polls) == 3}

    monkeypatch.setattr(local.adapter, "start", start)
    monkeypatch.setattr(local.adapter, "receipt", receipt)
    monkeypatch.setattr(game_mcp, "YOMORI_START_HANDOFF_POLL_SECONDS", 0.005)
    assert local.call("daily_run", **args)["handoff_confirmed"]
    assert polls == [pid] * 3 and local.calls == ["start"]
    assert (lock_dir / "yomori_queue_handoff.json").exists()


def test_bound_receipt_wins_over_idle_and_publishes_one_terminal(local, monkeypatch):
    pid = start_queue(local)
    reads = []
    monkeypatch.setattr(routines, "inspect_log", lambda *_: reads.append(1) or {
        "log": "new_data", "partial": False, "signals": {"reward_step_finished": 1}})
    final = routines.plan_path(local.root, pid).with_name("final.json")
    inconsistent = local.call("daily_report", plan_id=pid)
    assert inconsistent["historical_evidence"] == "run_still_active" and not reads and not final.exists()
    local.adapter.finish_run(pid)
    report = local.call("daily_report", plan_id=pid)
    assert report["run_state"] == "completed" and report["state"] == "review_required"
    assert report["run_id"] == "test-" + pid and len(reads) == 2 and not report["retry_allowed"]
    assert not report["games"]["ef"]["diagnosis"]["game_reward_verified"]
    assert not (local.root / "runs/locks/yomori_queue_handoff.json").exists()
    raw = final.read_bytes()
    local.call("daily_tasks", action="stop")
    assert local.call("daily_report", plan_id=pid)["run_state"] == "completed"
    assert len(reads) == 2 and final.read_bytes() == raw


@pytest.mark.parametrize("wrong", ["controller_id", "operation_id", "run_id", "bad_terminal"])
def test_wrong_cancel_proof_does_not_clear_guard(local, monkeypatch, wrong):
    pid = start_queue(local)
    data = dict(local.adapter.receipt(pid), status="cancelled", terminal=True, is_running=False)
    if wrong == "bad_terminal":
        data["is_running"] = "false"
    else:
        data[wrong] = "foreign"
    monkeypatch.setattr(local.adapter, "cancel", lambda _: data)
    stopped = local.call("daily_tasks", action="stop")
    assert stopped["stop_requested"] and not stopped["stopped"] and stopped["pending_operation"]
    directory = routines.plan_path(local.root, pid).parent
    assert not (directory / "cancel-proof.json").exists() and not (directory / "final.json").exists()


def test_stop_reaches_origin_even_while_start_rpc_waits(local, monkeypatch):
    pid = local.call("daily_plan", games=["hsr", "ef"])["plan_id"]
    inside, done = Event(), Event()
    start = local.adapter.start

    def waiting(request):
        response = start(request)
        inside.set()
        assert done.wait(5)
        return response  # response produced before cancel, safe only as a stale observation

    monkeypatch.setattr(local.adapter, "start", waiting)
    with ThreadPoolExecutor(2) as pool:
        submitted = pool.submit(local.call, "daily_run", plan_id=pid, confirm_scope=True, confirm_finish=True)
        try:
            assert inside.wait(5)
            stopped = pool.submit(local.call, "daily_tasks", action="stop").result(timeout=5)
            assert stopped["stopped"] and stopped["pending_operation"]
            assert local.calls == ["start", "stop"]
        finally:
            done.set()
        submitted.result(timeout=5)
    local.call("daily_report", plan_id=pid)
    assert not (local.root / "runs/locks/yomori_queue_handoff.json").exists()
    assert local.calls == ["start", "stop"]


def test_confirmed_stop_without_scoped_receipt_is_not_cancellation(local, monkeypatch):
    pid = start_queue(local)
    monkeypatch.setattr(local.adapter, "cancel", None)
    monkeypatch.setattr(game_mcp, "manage_tasks", lambda action, **kw: {"stopped": True, "isRunning": False})
    assert local.call("daily_tasks", action="stop")["pending_operation"]
    assert local.call("daily_report", plan_id=pid)["run_state"] == "running"
    assert (local.root / "runs/locks/yomori_queue_handoff.json").exists()


def test_same_endpoint_new_controller_cannot_adopt_receipt(local, monkeypatch):
    pid = start_queue(local)
    original = local.adapter.receipt(pid)
    monkeypatch.setattr(local.adapter, "receipt", lambda _: {
        **original, "controller_id": "reinstalled", "status": "completed", "is_running": False, "terminal": True})
    monkeypatch.setattr(routines, "inspect_log", lambda *a: pytest.fail("foreign controller cannot read logs"))
    result = local.call("daily_report", plan_id=pid)
    assert not (routines.plan_path(local.root, pid).with_name("final.json")).exists()
    assert result["run_state"] == "dispatch_unknown"


def test_pending_acceptance_survives_generic_stop_and_receipt_disconnect(local, monkeypatch):
    pid = local.call("daily_plan", games=["hsr", "ef"])["plan_id"]
    def pending(_):
        return {"controller_id": local.adapter.controller_id, "operation_id": pid,
                "status": "accepted", "run_id": "reserved-job", "is_running": False,
                "terminal": False, "never_dispatched": False}
    monkeypatch.setattr(local.adapter, "start", pending)
    monkeypatch.setattr(local.adapter, "receipt", pending)
    monkeypatch.setattr(game_mcp, "YOMORI_START_HANDOFF_TIMEOUT_SECONDS", 0)
    assert local.call("daily_run", plan_id=pid, confirm_scope=True, confirm_finish=True)["state"] == "accepted_pending"
    monkeypatch.setattr(game_mcp, "manage_tasks", lambda action, **kw: {"stopped": True, "isRunning": False})
    local.call("daily_tasks", action="stop")
    guard = local.root / "runs/locks/yomori_queue_handoff.json"
    assert guard.exists()
    def disconnected(_):
        raise ConnectionError("fixture disconnected")
    monkeypatch.setattr(local.adapter, "receipt", disconnected)
    reloaded = game_mcp.create_server(local.root, yomori_url=URL)
    result = asyncio.run(reloaded.call_tool("daily_report", {"plan_id": pid}))[1]
    assert result["run_state"] == "unknown" and guard.exists()
    assert not (routines.plan_path(local.root, pid).with_name("final.json")).exists()


def test_controller_switch_during_log_read_discards_all_new_evidence(local, monkeypatch):
    pid = start_queue(local)
    local.adapter.finish_run(pid)

    def switched(*args):
        local.adapter.controller_id = "replaced-during-log-sampling"
        return {"log": "new_data", "partial": False, "signals": {"sanity_spent": 2, "reward_step_finished": 1}}

    monkeypatch.setattr(routines, "inspect_log", switched)
    result = local.call("daily_report", plan_id=pid)
    directory = routines.plan_path(local.root, pid).parent
    assert result["historical_evidence"] == "controller_unverified"
    assert not list(directory.glob("risk-*.json")) and not (directory / "final.json").exists()
    assert not result["games"]["ef"]["diagnosis"]["reward_log_hint"]


def test_two_channels_require_separate_explicit_approvals(local, monkeypatch):
    local.status["channels"].append(dict(local.status["channels"][0], id="def", name="other"))
    local.tasks[1]["channelId"] = "def"
    onboarding.bind(local.root, URL, local.status, local.tasks, {"ef": "def"}, {"ef": local.refs["ef"]})

    def scoped(channel):
        snap = local.adapter.snapshot()
        return {**snap, "scope_channel": channel,
                "tasks": [t for t in snap["tasks"] if t["channel_id"] == channel]}

    full = local.call("daily_plan", games=["hsr", "ef"])
    assert "plan_id" not in full and full["next"] == "review_one_channel_at_a_time"
    assert full["channel_groups"] == [
        {"scope_channel": "abc", "games": ["hsr"]}, {"scope_channel": "def", "games": ["ef"]}]
    legacy = local.call("daily_plan", games=["hsr"], scope_channel="abc")
    assert "plan_id" not in legacy  # never fall back to a controller that ignores the selector
    monkeypatch.setattr(local.adapter, "snapshot_for", scoped, raising=False)
    assert "plan_id" not in local.call("daily_plan", games=["ef"], scope_channel="abc")
    for channel, game in (("abc", "hsr"), ("def", "ef")):
        preview = local.call("daily_plan", games=[game], scope_channel=channel)
        assert preview["execution_supported"] and preview["finish_channel_ids"] == [channel]
        assert preview["approved_scope"]["scope_channel"] == channel
        assert [t["task_id"] for t in preview["approved_scope"]["tasks"]] == [game]
    reviewed = local.call("daily_plan", games=["hsr"], scope_channel="abc")
    assert local.tasks[1]["enabled"] is True
    monkeypatch.setattr(local.adapter, "snapshot_for", lambda _: scoped("def"))
    with pytest.raises(Exception, match="does not match the approved channel"):
        local.call("daily_run", plan_id=reviewed["plan_id"], confirm_scope=True, confirm_finish=True)
    assert not local.calls


def test_scoped_approval_cannot_ignore_another_task_in_same_channel(local, monkeypatch):
    def scoped(channel):
        return {**local.adapter.snapshot(), "scope_channel": channel}

    monkeypatch.setattr(local.adapter, "snapshot_for", scoped, raising=False)
    assert "plan_id" not in local.call("daily_plan", games=["hsr"], scope_channel="abc")
    assert [t["enabled"] for t in local.tasks] == [True, True]


@pytest.mark.parametrize("port", [23100, 24321])
@pytest.mark.parametrize("secret", ["", "fixture"])
def test_default_queue_client(monkeypatch, port, secret):
    import io
    import json

    endpoint = f"http://127.0.0.1:{port}/mcp/"
    actions = []

    def request(req, timeout):
        assert req.full_url == endpoint
        assert req.get_header("Authorization") == ("Bearer fixture" if secret else None)
        params = json.loads(req.data)["params"]
        assert params["name"] == "yomori_conditional_queue"
        actions.append(params["arguments"])
        return io.BytesIO(b'{"result":{"structuredContent":{"controller_id":"original"}}}')

    monkeypatch.setenv("YOMORI_MCP_TOKEN", secret)
    monkeypatch.setattr(conditional_queue.observe._LOCAL_MCP_OPENER, "open", request)
    client = conditional_queue.reviewed_adapter(endpoint)
    client.snapshot_for("abc")
    assert actions == [{"action": "identity"}, {"action": "snapshot", "scope_channel": "abc"}]
    with pytest.raises(ValueError):
        client.start({"controller_id": "other"})
    with pytest.raises(ValueError):
        conditional_queue.reviewed_adapter(endpoint).receipt_for("other", "op")
    assert actions[2:] == [{"action": "receipt", "controller_id": "other", "operation_id": "op"}]


@pytest.mark.parametrize("url", ["http://example.org:23100/mcp/", URL + "?token=x", URL + "#x",
                                 "http://user@localhost:23100/mcp/", "http://localhost:0/mcp/"])
def test_queue_rejects_unsafe_endpoint(url):
    with pytest.raises(ValueError):
        conditional_queue.ConditionalMcp(url)


@pytest.mark.parametrize(("message", "reason"), [
    ("未知工具：yomori_conditional_queue", "update_yomori_conditional_queue"),
    ("需要有效 Bearer 令牌", "check_yomori_mcp_token"),
    ("CONDITIONAL_QUEUE_CONTROL_DISABLED", "control_permission_required"),
])
def test_default_queue_diagnostics(local, monkeypatch, message, reason):
    def error(*args, **kwargs):
        raise RuntimeError(message + " PRIVATE")

    monkeypatch.setattr(conditional_queue, "reviewed_adapter", conditional_queue.ConditionalMcp)
    monkeypatch.setattr(conditional_queue.observe, "call_mcp", error)
    plan = local.call("daily_plan", games=list(local.refs))
    assert reason in plan["blockers"] and "plan_id" not in plan and "PRIVATE" not in str(plan)
    assert not local.calls


@pytest.mark.parametrize("scope", [None, "abc"])
def test_uu_fix_waits_for_fresh_preflight_without_dispatch(local, monkeypatch, scope):
    actions = []

    def rpc(name, args, **kwargs):
        assert name == "yomori_conditional_queue"
        actions.append(args["action"])
        assert args["action"] in ("identity", "snapshot")
        data = local.adapter.snapshot()
        if args["action"] == "snapshot":
            assert args.get("scope_channel") == scope
            data.update(scope_channel=scope, blocker="uu_session_fix_busy", executable=False)
        return {"structuredContent": data}

    monkeypatch.setattr(conditional_queue, "reviewed_adapter", conditional_queue.ConditionalMcp)
    monkeypatch.setattr(conditional_queue.observe, "call_mcp", rpc)
    kwargs = {"scope_channel": scope} if scope else {}
    plan = local.call("daily_plan", games=list(local.refs), **kwargs)
    assert plan["blockers"][0] == "uu_session_fix_busy"
    assert plan["next"] == "wait_for_uu_session_fix_then_replan"
    assert not plan["ready"] and not plan["execution_supported"]
    assert "plan_id" not in plan and "prepare_confirmation" not in plan and "approved_scope" not in plan
    assert actions == ["identity", "snapshot"] and not local.calls


@pytest.mark.parametrize("bad", [{"controller_id": "foreign"}, {"scope_channel": "other"},
                                 {"executable": True}, {"contract": "other"}])
def test_uu_busy_does_not_trust_contradictory_or_foreign_snapshot(local, monkeypatch, bad):
    def rpc(name, args, **kwargs):
        data = local.adapter.snapshot()
        if args["action"] == "snapshot":
            data.update(blocker="uu_session_fix_busy", executable=False)
            data.update(bad)
        return {"structuredContent": data}

    monkeypatch.setattr(conditional_queue, "reviewed_adapter", conditional_queue.ConditionalMcp)
    monkeypatch.setattr(conditional_queue.observe, "call_mcp", rpc)
    plan = local.call("daily_plan", games=list(local.refs))
    assert plan["blockers"][0] == "conditional_snapshot_unavailable"
    assert not plan["ready"] and "plan_id" not in plan and not local.calls


def test_uu_busy_does_not_suggest_switching_channels(local, monkeypatch):
    local.status["channels"].append(dict(local.status["channels"][0], id="def", name="other"))
    local.tasks[1]["channelId"] = "def"
    onboarding.bind(local.root, URL, local.status, local.tasks, {"ef": "def"}, {"ef": local.refs["ef"]})
    busy = {**local.adapter.snapshot(), "executable": False, "blocker": "uu_session_fix_busy"}
    monkeypatch.setattr(local.adapter, "snapshot", lambda: busy)
    plan = local.call("daily_plan", games=list(local.refs))
    assert len(plan["channel_groups"]) == 2 and plan["next"] == "wait_for_uu_session_fix_then_replan"
    assert not plan["execution_supported"] and "plan_id" not in plan and not local.calls


def test_uu_fix_race_after_approval_never_starts(local, monkeypatch):
    plan = local.call("daily_plan", games=list(local.refs))
    busy = {**local.adapter.snapshot(), "executable": False, "blocker": "uu_session_fix_busy"}
    monkeypatch.setattr(local.adapter, "snapshot", lambda: busy)
    with pytest.raises(Exception, match="conditional snapshot"):
        local.call("daily_run", plan_id=plan["plan_id"], confirm_scope=True, confirm_finish=True)
    assert not local.calls and not local.adapter.launched


def test_default_queue_prepare_requires_review_then_rereads(local, monkeypatch):
    actions = []
    controller = local.adapter.controller_id

    def rpc(name, args, **kwargs):
        assert name == "yomori_conditional_queue"
        actions.append(args["action"])
        data = local.adapter.snapshot()
        if args["action"] == "prepare":
            assert args["controller_id"] == controller
        elif "prepare" not in actions:
            data.update(blocker="task_ids_unavailable", executable=False)
            data["tasks"][0]["task_id"] = ""
        return {"structuredContent": data}

    monkeypatch.setattr(conditional_queue, "reviewed_adapter", conditional_queue.ConditionalMcp)
    monkeypatch.setattr(conditional_queue.observe, "call_mcp", rpc)
    preview = local.call("daily_plan", games=list(local.refs))
    assert preview["prepare_confirmation"] == controller and "plan_id" not in preview
    assert actions == ["identity", "snapshot"]
    with pytest.raises(Exception, match="review the current controller"):
        local.call("game_setup", action="prepare_queue", confirmation="other")
    local.status["controlAllowed"] = False
    with pytest.raises(Exception, match="check Yomori control"):
        local.call("game_setup", action="prepare_queue", confirmation=controller)
    assert "prepare" not in actions
    local.status["controlAllowed"] = True
    assert local.call("game_setup", action="prepare_queue", confirmation=controller)["task_ids_ready"]
    assert actions[-4:] == ["identity", "snapshot", "prepare", "snapshot"]
    assert local.call("daily_plan", games=list(local.refs))["plan_id"]
    assert not local.calls
