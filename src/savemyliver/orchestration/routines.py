"""One-shot daily plans. A queue receipt is not a reward receipt."""

from __future__ import annotations

import hashlib
import json
import os
import subprocess
import time
import uuid
from pathlib import Path

from savemyliver.backends.yomori import conditional_queue
from savemyliver.catalog.profile import GAME_CATALOG, UserProfile, load_profile
from savemyliver.execution.window_lease import WindowLease, window_lock_dir
from savemyliver.knowledge.evidence import atomic_write, identifier, json_bytes
from savemyliver.knowledge.storage import read_json, safe_path
from savemyliver.orchestration.daily_evidence import baseline, inspect_log, script_root
from savemyliver.orchestration.onboarding import (
    bound_channel,
    controller_issue,
    inventory,
    pinned,
    public_channels,
    ready,
    rpc,
)


def okww_paths(root):
    # The caller may not pass a process, runner or command line through MCP.
    source = Path(__file__).resolve().parents[3]
    runner = source / "tools/okww_yomori_task.py"
    if Path(__file__).resolve().parents[2].name != "src":
        runner = source.parent.parent / "okww-tools/tools/okww_yomori_task.py"
        if source.parent.name != "runtime":
            raise ValueError("OKWW needs the source tree or Windows application")
    value = os.environ.get("SAVEMYLIVER_OKWW_ENGINE")
    engine = Path(value) if value else script_root(root) / "OKWW-DualPC-beta175/workshop-engine"
    if not engine.is_absolute() or engine.drive.startswith("\\\\"):
        raise ValueError("OKWW engine must be an absolute local path")
    return engine, runner


def qt_active():
    if os.name != "nt":
        return True
    # The Qt adapter is a distinct input owner and does not use our Python lease.
    exe = Path(os.environ["SystemRoot"]) / "System32/tasklist.exe"
    try:
        result = subprocess.run([str(exe), "/FI", "IMAGENAME eq OKWW-DualPC-Yomori.exe",
                                 "/FO", "CSV", "/NH"], capture_output=True, timeout=5, check=True)
        return b"okww-dualpc-yomori.exe" in result.stdout.lower()
    except (OSError, subprocess.SubprocessError):
        return True


def check_plan(root, games, status, listing, tasks, *, url="", scope_channel=None):
    profile = load_profile(root) or UserProfile()
    if not games or set(games) - GAME_CATALOG.keys() or len(set(games)) != len(games):
        raise ValueError("select distinct games: hsr, zzz, ef, ww")
    if scope_channel is not None and (not conditional_queue.token(scope_channel) or "ww" in games):
        raise ValueError("explicit channel scope is for Yomori queue games only")
    channels = public_channels(status)
    rows, blockers, selected = {}, [], []
    if status.get("controlAllowed") is not True:
        blockers.append("control_permission_required")
    if status.get("queue", {}).get("isRunning") is not False or listing.get("isRunning") is not False:
        blockers.append("queue_busy_or_unknown")
    for game in games:
        entry = profile.games.get(game)
        channel = bound_channel(entry, channels)
        row = rows[game] = {"script": GAME_CATALOG[game]["default_daily_script"], "issues": []}
        issues = row["issues"]
        if not channel:
            issues.append("bind_verified_channel")
            continue
        row["channel_id"] = channel["id"]
        if not ready(channel):
            issues.append("connect_channel")
        if entry.daily_script != row["script"]:
            issues.append("script_not_authorized")
        if game == "ww":
            engine, runner = okww_paths(root)
            if not runner.is_file() or not all((engine / f).is_file() for f in (
                "runtime/python.exe", "main_dualpc.py", "assets/coco_annotations.json"
            )):
                issues.append("install_local_okww")
            if (channel["width"], channel["height"], channel["clientMode"]) != (1920, 1080, "direct_gpu"):
                issues.append("require_direct_gpu_1080p")
            if any((base / "runs/services/okww/safety-stop.json").exists()
                   for base in (root, engine.parent.parent.parent)):
                issues.append("safety_stop")
            if qt_active():
                issues.append("exit_okww_qt_first")
            if ready(channel) and url:
                try:
                    windows = rpc(url, "yomori_windows_list", channel_id=channel["id"],
                                  process_exe="Client-Win64-Shipping.exe").get("windows")
                except (OSError, RuntimeError, ValueError):
                    windows = None
                if not isinstance(windows, list):
                    issues.append("cannot_verify_ww_window")
                elif not windows:
                    issues.append("open_ww_window")
                elif len(windows) != 1 or not isinstance(windows[0], dict):
                    issues.append("ambiguous_ww_window")
                elif (windows[0].get("visible") is not True or windows[0].get("minimized") is not False
                      or not windows[0].get("window_ref") or windows[0].get("width") != 1920
                      or windows[0].get("height") != 1080):
                    issues.append("verify_native_ww_window")
            else:
                issues.append("cannot_verify_ww_window")
            row["supervision_required"] = True
            continue
        try:
            task = pinned(tasks, game, channel["id"], entry.daily_task_ref)
        except ValueError:
            issues.append("bind_reviewed_script_task")
            continue
        row.update(task=task["name"], task_ref=entry.daily_task_ref)
        if task.get("enabled") is not True:
            issues.append("enable_reviewed_task")
        selected.append((channel["id"], task["name"]))
    queue_games = [g for g in games if g != "ww"]
    if queue_games:
        listing_tasks = listing.get("tasks")
        if not isinstance(listing_tasks, list) or not all(
            isinstance(t, dict) and type(t.get("enabled")) is bool for t in listing_tasks
        ):
            raise ValueError("invalid queue list")
        enabled = [t for t in listing_tasks if t["enabled"]]
        scoped_tasks = tasks
        if scope_channel is not None:
            if (any(channel != scope_channel for channel, _ in selected)
                    or any(not conditional_queue.token(t.get("channelId")) for t in enabled)
                    or any(t.get("enabled") is True and not conditional_queue.token(t.get("channelId")) for t in tasks)):
                blockers.append("explicit_channel_scope_mismatch")
            enabled = [t for t in enabled if t.get("channelId") == scope_channel]
            scoped_tasks = [t for t in tasks if t.get("channelId") == scope_channel]
        actual = [(t.get("channelId"), t.get("name")) for t in enabled]
        active_refs = [t.get("taskRef") for t in scoped_tasks if t.get("enabled") is True]
        selected_refs = [rows[g].get("task_ref") for g in queue_games]
        if (any(type(t.get("enabled")) is not bool for t in tasks)
                or len(active_refs) != len(selected_refs) or set(active_refs) != set(selected_refs)
                or len(selected) != len(set(selected)) or len(actual) != len(selected)
                or set(actual) != set(selected) or any(t.get("kind") != "script" for t in enabled)
                or any(sum((v.get("channelId"), v.get("name")) == key for v in tasks) != 1
                       for key in selected)):
            blockers.append("global_queue_scope_mismatch")
    ready_for_review = not blockers and all(not row["issues"] for row in rows.values())
    # Profile order is not execution order. Bind the review order to the same
    # verified listing as the conditional snapshot, including on reservation.
    order = []
    if queue_games and ready_for_review:
        by_task = {(rows[g]["channel_id"], rows[g]["task"]): g for g in queue_games}
        order = [by_task[key] for key in actual]
    return {"games": rows, "blockers": blockers, "queue_games": queue_games,
            **({"queue_order": order} if order else {}),
            "phases": (["queue"] if queue_games else []) + (["ww"] if "ww" in games else []),
            "ready": ready_for_review,
            "global_queue_may_run_finish_actions": bool(queue_games),
            "finish_channel_ids": (([scope_channel] if scope_channel is not None else
                                    sorted(c["id"] for c in channels.values())) if queue_games else []),
            **({"scope_channel": scope_channel} if scope_channel is not None else {})}


SCOPE_WRITE_BLOCKED = (
    "Task toggles require atomic conditional writes, not just conditional start; "
    "review and change the exact tasks manually in Yomori while idle. "
    "Preserve any pending recovery journal; do not replay it."
)


def scope_preview(root, url, games, restore, status, listing):
    pending = safe_path(root, "runs", "daily", "pending-scope.json").exists()
    result = {"ready": False, "automatic_write_supported": False, "pending_recovery": pending,
              "next": "review_scope_manually_in_yomori"}
    if restore or pending:
        return {**result, "next": "review_pending_recovery_manually" if pending else "no_recovery_pending"}
    if not games or "ww" in games or len(set(games)) != len(games):
        raise ValueError("select distinct queue games only")
    tasks = inventory(url)["tasks"]
    profile = load_profile(root) or UserProfile()
    enabled = {t.get("taskRef") for t in tasks if t.get("enabled") is True}
    bound = [g for g, entry in profile.games.items() if entry.daily_task_ref in enabled]
    if not set(games) <= set(bound) or not check_plan(root, bound, status, listing, tasks)["ready"]:
        raise ValueError("inspect the full idle queue and its reviewed bindings first")
    return {**result, "remaining": games, "proposed_exclusions": [g for g in bound if g not in games]}


def plan_path(root, plan_id):
    return safe_path(root, "runs", "daily", identifier(plan_id), "plan.json")


def fingerprint(data):
    return hashlib.sha256(json.dumps(data, sort_keys=True).encode()).hexdigest()


class InventoryUnavailable(ValueError):
    pass


def create_plan(root, url, games, status, listing, adapter=None, *, scope_channel=None):
    try:
        scripts = inventory(url)["tasks"] if any(g != "ww" for g in games) else []
    except (ValueError, KeyError, TypeError, OSError, RuntimeError) as exc:
        raise InventoryUnavailable from exc
    plan = check_plan(root, games, status, listing, scripts, url=url, scope_channel=scope_channel)
    if safe_path(root, "runs", "daily", "pending-scope.json").exists():
        plan["ready"] = False
        plan["blockers"].append("review_pending_recovery_manually")
    plan["preflight_ready"] = plan["ready"]
    plan["execution_supported"] = plan["phases"] == ["ww"]
    approval = None
    if plan["phases"] == ["queue"]:
        if adapter is not None and plan["preflight_ready"]:
            try:
                snapshot = conditional_queue.fetch_snapshot(adapter, scope_channel)
                if (isinstance(snapshot, dict) and snapshot.get("contract") == "conditional-queue-v1"
                        and snapshot.get("executable") is False and snapshot.get("blocker") in (
                            "task_ids_unavailable", "queue_busy", "unsupported_side_effect", "unsupported_queue_scope",
                            "channel_agent_not_ready", "unresolved_operation", "uu_session_fix_busy")):
                    if snapshot["blocker"] == "uu_session_fix_busy" and (
                            not conditional_queue.token(snapshot.get("controller_id"))
                            or snapshot.get("scope_channel") != scope_channel):
                        raise ValueError("invalid blocked conditional snapshot")
                    plan["blockers"].append(snapshot["blocker"])
                    if snapshot["blocker"] == "task_ids_unavailable" and conditional_queue.token(snapshot.get("controller_id")):
                        plan["prepare_confirmation"] = snapshot["controller_id"]
                else:
                    approval = conditional_queue.approved_scope(snapshot, plan, listing)
            except conditional_queue.QueueUnavailable as exc:
                plan["blockers"].append(str(exc))
            except (ValueError, OSError, RuntimeError, TypeError, KeyError):
                plan["blockers"].append("conditional_snapshot_unavailable")
        plan["execution_supported"] = approval is not None
        if not plan["execution_supported"]:
            plan["ready"] = False
            plan["blockers"].append("conditional_start_required")
            if not plan["preflight_ready"]:
                plan["next"] = "review_preflight_blockers"
            elif "prepare_confirmation" in plan:
                plan["next"] = "review_prepare_queue"
            elif plan["blockers"][0] == "uu_session_fix_busy":
                plan["next"] = "wait_for_uu_session_fix_then_replan"
            elif plan["blockers"][0] in ("conditional_start_required", "conditional_snapshot_unavailable"):
                plan["next"] = "review_and_start_manually_in_yomori"
            else:
                plan["next"] = plan["blockers"][0]
        else:
            plan["approved_scope"] = approval
    if len(plan["phases"]) > 1:
        plan["ready"] = False
        plan["next"] = "replan_queue_and_ww_separately"
    elif plan["ready"]:
        pid = uuid.uuid4().hex
        plan.update(plan_id=pid, expires_at=int(time.time()) + 180)
        atomic_write(plan_path(root, pid), json_bytes({"plan": plan, "endpoint": fingerprint(url)}))
    groups = {}
    if scope_channel is None and plan["queue_games"] and not plan.get("plan_id"):
        for game in plan["queue_games"]:
            channel = plan["games"][game].get("channel_id")
            if conditional_queue.token(channel):
                groups.setdefault(channel, []).append(game)
        if len(groups) > 1:
            plan["channel_groups"] = [{"scope_channel": channel, "games": batch} for channel, batch in groups.items()]
            if "uu_session_fix_busy" not in plan["blockers"]:
                plan["next"] = "review_one_channel_at_a_time"
    return plan


def reserve(root, url, pid, phase, status, listing, *, adapter=None, begin_epoch=None):
    """Called under the existing daily-queue lease after acquiring window leases."""
    if safe_path(root, "runs", "daily", "pending-scope.json").exists():
        raise ValueError("review pending queue recovery manually before starting")
    path = plan_path(root, pid)
    stored = read_json(path)
    expected = stored["plan"].copy()
    if (stored["endpoint"] != fingerprint(url) or expected.pop("plan_id") != pid
            or expected.pop("expires_at") <= time.time() or expected["phases"] != [phase]):
        raise ValueError("expired, wrong endpoint or mixed plan; replan one phase at a time")
    if controller_issue(status):
        raise ValueError("Yomori controller state unknown; inspect a fresh plan")
    approval = expected.pop("approved_scope", None)
    expected.pop("preflight_ready", None)
    executable = expected.pop("execution_supported", None)
    if phase == "queue" and (adapter is None or executable is not True or approval is None):
        raise ValueError("conditional start required; review and start manually in Yomori")
    receipt = safe_path(path.parent, "receipt.json")
    if receipt.exists():
        raise ValueError("plan already consumed; inspect daily report")
    games = list(expected["games"])
    scripts = inventory(url)["tasks"] if phase == "queue" else []
    scope_channel = expected.get("scope_channel")
    actual = check_plan(root, games, status, listing, scripts, url=url, scope_channel=scope_channel)
    if not actual["ready"] or actual != expected:
        raise ValueError("plan changed; inspect a fresh daily plan")
    if phase == "queue":
        snapshot = conditional_queue.fetch_snapshot(adapter, scope_channel)
        if conditional_queue.approved_scope(snapshot, actual, listing) != approval:
            raise ValueError("conditional queue scope changed; inspect a fresh plan")
        actual["approved_scope"] = approval
    offsets = {g: baseline(root, g) for g in actual["queue_games"]}
    info = {"state": "dispatch_unknown", "started_at": time.time(), "offsets": offsets}
    if phase == "queue":
        info.update(operation_id=pid, epoch=begin_epoch(), controller_id=approval["controller_id"],
                    endpoint=stored["endpoint"])
    atomic_write(receipt, json_bytes(info))
    return actual


def record(root, pid, state, **details):
    receipt = safe_path(plan_path(root, pid).parent, "receipt.json")
    atomic_write(receipt, json_bytes({**read_json(receipt), "state": state, **details}))


def publish_once(path, record):
    """Atomically publish immutable evidence, never replace an existing file."""
    temp = path.with_name(f".{path.name}-{uuid.uuid4().hex}.tmp")
    try:
        with temp.open("xb") as stream:
            stream.write(json_bytes(record))
            stream.flush()
            os.fsync(stream.fileno())
        try:
            os.link(temp, path)
            return True
        except FileExistsError:
            return False
    finally:
        temp.unlink(missing_ok=True)


_RISK_MARKERS = ("sanity_item_use_events", "sanity_spent")


def _observed_risk(directory, result, run_epoch, observations=None):
    # A separate idempotent flag per (plan, epoch, game, marker). No merging counts,
    # no raw logs, and no report lock on the stop path.
    if type(run_epoch) is not int or run_epoch < 1 or "ef" not in result["games"]:
        return
    row = result["games"]["ef"]
    saw = []
    for marker in _RISK_MARKERS:
        path = safe_path(directory, f"risk-{run_epoch}-ef-{marker}.json")
        if observations and observations.get(marker):
            atomic_write(path, b'{"observed":true}')
        if path.is_file():
            saw.append(marker)
    if saw:
        row["observed_resource_risk"] = {
            "markers": saw, "attribution": "shared_log_unverified",
            "amount_and_account_confirmed": False,
        }


def report(root, pid, url, fetch_status, read_epoch, trusted_outcome=None, current_controller=lambda: None):
    path = plan_path(root, pid)
    stored = read_json(path)
    plan = stored["plan"]
    empty = {"plan_id": pid, "state": "interrupted_or_unknown",
             "games": {g: {"goal": "unverified"} for g in plan["games"]}}
    endpoint = fingerprint(url)
    if stored.get("endpoint") != endpoint:
        return {**empty, "historical_evidence": "endpoint_mismatch"}
    receipt = safe_path(path.parent, "receipt.json")
    info = read_json(receipt) if receipt.is_file() else {"state": "not_started"}
    offsets = info.pop("offsets", {})
    result = {"plan_id": pid, **info, "games": {g: {"goal": "unverified"} for g in plan["games"]}}
    if plan["phases"] == ["ww"]:
        files = list(path.parent.glob("daily-*/result.json"))
        if len(files) == 1 and receipt.exists():
            file = safe_path(path.parent, files[0].parent.name, "result.json")
            data = read_json(file)
            if (data.get("channel_id") != plan["games"]["ww"]["channel_id"]
                    or data.get("execute") is not True or data.get("backend") != "yomori_window"
                    or file.stat().st_mtime + 1 < info["started_at"]):
                raise ValueError("wrong OKWW run evidence")
            result["games"]["ww"].update(outcome=data.get("outcome"), points=data.get("daily_points"),
                                         report=str(file))
            result["state"] = ("review_required" if data.get("outcome") == "reward_review_required"
                               and not data.get("lease_cleanup_error") else "unconfirmed_or_failed")
        return result
    final = safe_path(path.parent, "final.json")
    if not receipt.is_file():
        return result
    controller = plan.get("approved_scope", {}).get("controller_id")
    if (not conditional_queue.token(controller) or info.get("controller_id") != controller
            or info.get("endpoint") != endpoint or info.get("operation_id") != pid):
        return {**empty, "historical_evidence": "identity_mismatch"}
    phase = trusted_outcome
    result["run_state"] = phase or "unknown"
    if info.get("never_dispatched") is True:
        state = "refused" if phase in ("conflict", "rejected") else "unconfirmed_or_failed"
        return {**result, "state": state, "run_state": phase or "unknown"}
    run_epoch = info.get("epoch")
    epoch_before = read_epoch()
    status = fetch_status()
    queue = status.get("queue")
    queue = queue if isinstance(queue, dict) else {}
    active = queue.get("isRunning")
    result["queue_state"] = "running" if active is True else "idle" if active is False else "unknown"
    abnormal = queue.get("hasAbnormal")
    result["queue_abnormal"] = abnormal if type(abnormal) is bool else None

    same_run = type(run_epoch) is int and run_epoch >= 1 and epoch_before == read_epoch() == run_epoch
    def historical():
        result["state"] = "interrupted_or_unknown"
        try:
            cached = read_json(final)
            rows = cached.get("games")
            if (not isinstance(rows, dict) or not rows or set(rows) - set(plan["games"])
                    or any(not isinstance(row, dict) or not isinstance(row.get("signals", {}), dict)
                           for row in rows.values())):
                raise ValueError("invalid historical rows")
        except (OSError, ValueError, TypeError):
            result["historical_evidence"] = "unreadable"
            _observed_risk(path.parent, result, run_epoch)
            return result
        matches = (cached.get("epoch") == run_epoch and cached.get("plan_id") == pid
                   and cached.get("started_at") == info["started_at"]
                   and cached.get("operation_id") == pid and cached.get("controller_id") == controller
                   and cached.get("endpoint") == endpoint and conditional_queue.token(info.get("run_id"))
                   and cached.get("run_id") == info["run_id"]
                   and set(rows) == set(plan["games"])
                   and cached.get("run_state") in ("completed", "failed", "cancelled")
                   and cached.get("run_state") == info.get("terminal_outcome"))
        if matches:
            _observed_risk(path.parent, result, run_epoch)
            if (phase in (None, cached["run_state"]) and active is False and cached.get("queue_state") == "idle"
                    and cached.get("state") in ("queue_error", "review_required", "unconfirmed_or_failed")):
                for row in rows.values():
                    row.pop("script", None)
                    row.pop("reward_signal", None)
                    if row.get("signals"):
                        row["attribution"] = "shared_log_unverified"
                _observed_risk(path.parent, cached, run_epoch)
                return cached
        else:
            _observed_risk(path.parent, result, run_epoch)
        result["historical_evidence"] = "review_required" if matches else "identity_mismatch"
        return result

    if final.exists():
        return historical()
    if phase in conditional_queue.TERMINAL and (info.get("terminal_outcome") != phase
                                                  or type(info.get("never_dispatched")) is not bool):
        phase = None  # receipt changed concurrently; fetch again, never infer
    if phase in ("rejected", "conflict", "cancelled") and not info.get("run_id"):
        result["state"] = "refused" if phase != "cancelled" else "unconfirmed_or_failed"
        return result
    if (not same_run or type(active) is not bool or not conditional_queue.token(info.get("run_id"))
            or phase not in ("running", "completed", "failed", "cancelled")
            or (phase == "running" and not active) or (phase != "running" and active)):
        result["state"] = "interrupted_or_unknown"
        if phase == "running" and active is False:
            result["historical_evidence"] = "run_still_active"
        _observed_risk(path.parent, result, run_epoch)
        return result

    def original_controller_is_current():
        try:
            return current_controller() == controller
        except (OSError, ValueError, RuntimeError, TypeError):
            return False

    # Serialize log sampling and terminal publication per plan, not under the queue lease.
    # Stop is free to proceed while a report reads logs.
    for _attempt in range(100):
        lease = WindowLease(window_lock_dir(root), f"daily-report:{pid}")
        try:
            lease.__enter__()
        except RuntimeError:
            time.sleep(0.01)
            continue
        try:
            if final.exists():
                return historical()
            if read_epoch() != run_epoch:
                result["state"] = "interrupted_or_unknown"
                _observed_risk(path.parent, result, run_epoch)
                return result
            if not original_controller_is_current():
                return {**result, "state": "interrupted_or_unknown", "historical_evidence": "controller_unverified"}
            observed = {g: inspect_log(root, g, offsets.get(g), info["started_at"]) for g in plan["games"]}
            if not original_controller_is_current():
                return {**result, "state": "interrupted_or_unknown", "historical_evidence": "controller_unverified"}
            current = fetch_status()
            current_queue = current.get("queue") if isinstance(current, dict) else None
            if not isinstance(current_queue, dict) or current_queue.get("isRunning") is not active:
                now = current_queue.get("isRunning") if isinstance(current_queue, dict) else None
                return {**result, "state": "interrupted_or_unknown",
                        "queue_state": "running" if now is True else "idle" if now is False else "unknown",
                        "historical_evidence": "queue_changed_during_sampling"}
            if read_epoch() != run_epoch:
                result["state"] = "interrupted_or_unknown"
                _observed_risk(path.parent, result, run_epoch)
                return result
            if active:
                result["progress"] = queue.get("progress")
                for g, row in plan["games"].items():
                    if row["task"] == queue.get("currentTask"):
                        result["games"][g]["observed_running"] = True
            else:
                result["state"] = ("queue_error" if phase == "failed" else
                                   "unconfirmed_or_failed" if phase == "cancelled" else "review_required")
            for g, entry in result["games"].items():
                entry.update(observed[g])
                if entry.get("signals"):
                    entry["attribution"] = "shared_log_unverified"
            ef = observed.get("ef", {})
            fresh_risk = ef.get("signals") if ef.get("log") == "new_data" else None
            _observed_risk(path.parent, result, run_epoch, fresh_risk)
            if not active and read_epoch() == run_epoch and not publish_once(final, result):
                return historical()
            return result
        finally:
            lease.__exit__(None, None, None)
    return {**result, "state": "interrupted_or_unknown", "historical_evidence": "report_busy"}


def launch_ww(root, url, pid, fetch_status, assert_idle, bump_epoch):
    with WindowLease(window_lock_dir(root), "yomori:daily-queue"):
        assert_idle("daily_run(ww)")
        status = fetch_status()
        plan = reserve(root, url, pid, "ww", status, {"isRunning": False})
        directory = plan_path(root, pid).parent
        engine, runner = okww_paths(root)
        bump_epoch()
        # Only the dedicated runner may take the channel lease and perform input.
        with (directory / "okww.log").open("xb") as log:
            process = subprocess.Popen([
                str(engine / "runtime/python.exe"), "-B", str(runner), "daily", "--execute",
                "--engine", str(engine), "--channel-id", plan["games"]["ww"]["channel_id"],
                "--url", url, "--evidence-dir", str(directory), "--stop-file", str(directory / "STOP"),
            ], cwd=runner.parent, env={**os.environ, "SAVEMYLIVER_OKWW_HOME": str(root)},
               stdin=subprocess.DEVNULL, stdout=log, stderr=subprocess.STDOUT)
        record(root, pid, "runner_launched", pid_local=process.pid)
    return {"plan_id": pid, "state": "runner_launched", "goal": "unverified"}
