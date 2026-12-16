"""Read-only onboarding and narrow, evidence-bound daily queue proposals."""

import time

from savemyliver.backends.yomori import conditional_queue
from savemyliver.catalog.profile import GAME_CATALOG, UserProfile, load_profile, resolve_script_mcp
from savemyliver.knowledge.storage import read_json, safe_path
from savemyliver.orchestration import onboarding, routines


def _script_step(game, entry, channel, scripts):
    if scripts is None:
        return "check_script_inventory"
    if entry.daily_task_ref:
        try:
            task = onboarding.pinned(scripts["tasks"], game, channel["id"], entry.daily_task_ref)
        except ValueError:
            return "review_changed_binding"
        if entry.daily_script != GAME_CATALOG[game]["default_daily_script"]:
            return "review_changed_binding"
        if task.get("enabled") is not True:
            return "review_task_settings_and_enable"
        return "daily_plan"
    project = GAME_CATALOG[game]["yomori_script_id"]
    tasks = scripts["tasks"]
    candidates = [(t, onboarding.task_kind(t, game, channel["id"])) for t in tasks]
    matching = [t for t, kind in candidates if kind == "project"]
    if matching:
        if (len(matching) != 1
                or sum(t.get("taskRef") == matching[0]["taskRef"] for t in tasks) != 1):
            return "review_multiple_task_candidates"
        return "review_and_bind_task"
    if any(kind == "manual_wrapper" for _, kind in candidates):
        return "review_unidentified_wrapper_manually"
    if (not scripts.get("entries_known", True)
            or project in scripts.get("invalid_entry_projects", ())):
        return "check_script_inventory"
    entries = [e for e in scripts["entries"] if e["projectId"] == project]
    if not entries:
        return "preview_download"
    if len(entries) != 1 or not entries[0].get("entryId"):
        return "review_installed_entries"
    return "manual_script_setup" if entries[0].get("needsManualSetup") else "preview_create"


def guide(root, url, status):
    """Recompute after every handoff. No saved progress can attest login or game readiness."""
    result = {"queue_started": False, "login_verified": False, "games": {}}
    if issue := onboarding.controller_issue(status):
        return {**result, "next": issue}
    if status.get("controlAllowed") is not True:
        return {**result, "next": "authorize_control_in_yomori"}
    if status.get("queue", {}).get("isRunning") is not False:
        return {**result, "next": "wait_for_queue_idle"}
    if safe_path(root, "runs", "daily", "pending-scope.json").exists():
        return {**result, "next": "review_pending_recovery_manually"}
    channels = onboarding.public_channels(status)
    if not channels:
        return {**result, "next": "create_private_channel_in_yomori"}
    if not any(map(onboarding.ready, channels.values())):
        return {**result, "next": "review_and_connect_channel"}
    profile = load_profile(root) or UserProfile()
    try:
        scripts = onboarding.inventory(url)
    except (OSError, ValueError, RuntimeError, KeyError):
        scripts = None
    for game, meta in GAME_CATALOG.items():
        entry = profile.games.get(game)
        channel = onboarding.bound_channel(entry, channels)
        row = result["games"][game] = {"script": meta["default_daily_script"]}
        if not channel:
            step = "review_channel_binding" if entry else "verify_game_login_and_bind_channel"
        elif not onboarding.ready(channel):
            step = "review_and_connect_channel"
        elif game == "ww":
            check = routines.check_plan(root, [game], status, {"isRunning": False}, [], url=url)
            row["issues"] = check["games"][game]["issues"]
            step = row["issues"][0] if row["issues"] else "verify_world_and_supervision"
        else:
            step = _script_step(game, entry, channel, scripts)
        row["next"] = step
    if any(row["next"] == "daily_plan" for row in result["games"].values()):
        try:
            client = conditional_queue.reviewed_adapter(url)
            snapshot = client.snapshot() if client else {}
            if snapshot.get("contract") != "conditional-queue-v1":
                result["queue_next"] = "update_yomori_conditional_queue"
            elif snapshot.get("blocker") == "task_ids_unavailable":
                result["queue_next"] = "daily_plan_to_review_task_ids"
            else:
                result["queue_next"] = "daily_plan"  # only a scoped preflight can grant execution
        except conditional_queue.QueueUnavailable as exc:
            result["queue_next"] = str(exc)
        except (ValueError, OSError, RuntimeError, TypeError, AttributeError):
            result["queue_next"] = "conditional_snapshot_unavailable"
    return {**result, "next": "review_game_steps"}


FAILURES = ("craft_equipment_failed", "regional_trade_failed", "task_failure_markers",
            "battle_reward_missing", "execution_aborted", "map_failed")


# These are only script-reported transitions. None can establish game rewards.
_SCRIPT_END = {"hsr": "routine_finished", "zzz": "routine_finished", "ef": "task_executor_finished"}
_REWARD_HINT = {
    "hsr": "training_reward_step_finished", "zzz": "activity_reward_claimed",
    "ef": "reward_step_finished",
}
_SETTINGS_REQUIREMENTS = (
    "verified_adapter_and_script_version", "stable_task_identity",
    "typed_resource_neutral_option", "snapshot_compare_write_readback",
    "conditional_rollback_and_readback", "bounded_no_input_validation",
)


def settings_capability(root, game):
    """Expose the supported contract, not a permission inferred from a local tool listing."""
    if game not in GAME_CATALOG:
        raise ValueError("choose a supported game")
    endpoint, _ = resolve_script_mcp(root, game)
    return {
        "game": game,
        "script": GAME_CATALOG[game]["default_daily_script"],
        "script_mcp_configured": bool(endpoint),
        "adapter_status": "no_reviewed_daily_settings_adapter",
        "settings_write_supported": False,
        "rollback_supported": False,
        "single_subtask_retry_supported": False,
        "required_for_settings": list(_SETTINGS_REQUIREMENTS),
        "required_for_subtask_retry": [
            "unique_script_run_id", "per_subtask_outcome_and_resource_use",
            "independently_addressable_unfinished_subtask",
        ],
    }


def _diagnose(game, state, row, signals, issues):
    queue_or_run_unconfirmed = state not in ("queue_error", "review_required", "unconfirmed_or_failed")
    if queue_or_run_unconfirmed:
        return "await_terminal_or_verify_stop", []
    if game == "ww":
        if row.get("outcome") == "reward_review_required" and state == "review_required":
            return "check_visible_daily_rewards", []
        return "verify_workshop_exit_and_bound_world", []
    # A stale/rotated/truncated shared log cannot prove attribution or absence of consumption.
    if row.get("log") != "new_data" or row.get("partial") is not False:
        return "verify_log_attribution_and_visible_rewards", []
    checks = []
    if row.get("observed_resource_risk") or signals.get("sanity_item_use_events") or signals.get("sanity_spent"):
        checks.append("verify_resources_consumed_do_not_replay")
    if signals.get("battle_reward_missing"):
        checks.append("inspect_battle_settlement_and_unclaimed_rewards")
    if signals.get("map_failed") or signals.get("execution_aborted"):
        checks.append("verify_bound_game_is_back_in_world")
    if signals.get("craft_equipment_failed"):
        checks.append("inspect_equipment_entry_and_ui")
    if signals.get("regional_trade_failed"):
        checks.append("inspect_regional_trade_outcome")
    if signals.get("guide_timeout") or signals.get("bakery_text_not_found"):
        checks.append("inspect_expected_screen_and_script_version")
    if issues or checks or state == "queue_error":
        return "manual_diagnosis_without_replay", checks
    return "check_visible_daily_rewards", []


def advise(report):
    """Classify hints without making them authoritative or granting a retry."""
    for game, row in report["games"].items():
        signals = row.get("signals", {})
        issues = [key for key in FAILURES if signals.get(key)]
        if row.get("observed_resource_risk") or signals.get("sanity_item_use_events") or signals.get("sanity_spent"):
            issues.append("review_resource_use")
        if signals.get("errors_present"):
            issues.append("review_errors")
        next_step, checks = _diagnose(game, report["state"], row, signals, issues)
        bounded = row.get("log") == "new_data" and row.get("partial") is False
        row["review_flags"] = issues
        row["diagnosis"] = {
            "next": next_step,
            "manual_checks": checks,
            "resource_use": ("observed_shared_log_unconfirmed" if "review_resource_use" in issues
                             else "not_observed_not_ruled_out"),
            "settings_action": "unsupported_without_reviewed_adapter",
            "script_end_hint": bool(bounded and signals.get(_SCRIPT_END.get(game))),
            "reward_log_hint": bool(bounded and signals.get(_REWARD_HINT.get(game))),
            "game_reward_verified": False,
        }
    report["retry_allowed"] = False
    return report


def deferral(root, url, games, pid, status, listing, epoch):
    """A prior isolated fault can only suggest temporarily excluding that same game."""
    if len(games) < 2 or "ww" in games or len(set(games)) != len(games):
        raise ValueError("need the full queue with at least one other game")
    path = routines.plan_path(root, pid)
    stored = read_json(path)
    prior = stored["plan"]
    if (stored.get("endpoint") != routines.fingerprint(url) or prior.get("plan_id") != pid
            or prior["phases"] != ["queue"] or len(prior["games"]) != 1):
        raise ValueError("need one isolated game on the same endpoint")
    game, = prior["games"]
    receipt_path = safe_path(path.parent, "receipt.json")
    final_path = safe_path(path.parent, "final.json")
    if not receipt_path.is_file() or not final_path.is_file():
        raise ValueError("need an idle final daily report; do not retry")
    receipt = read_json(receipt_path)
    if (game not in games or receipt.get("state") != "terminal_confirmed" or epoch < 1
            or receipt.get("epoch") != epoch or not 0 <= time.time() - receipt["started_at"] < 86400):
        raise ValueError("stale or interrupted attempt; review manually")
    final = read_json(final_path)
    row = final["games"][game]
    if (final.get("plan_id") != pid or final.get("epoch") != epoch
            or receipt.get("controller_id") != prior.get("approved_scope", {}).get("controller_id")
            or not receipt.get("controller_id") or final.get("controller_id") != receipt["controller_id"]
            or final.get("endpoint") != stored["endpoint"] or receipt.get("endpoint") != stored["endpoint"]
            or final.get("operation_id") != pid or receipt.get("operation_id") != pid
            or not receipt.get("run_id") or final.get("run_id") != receipt["run_id"]
            or final.get("run_state") not in ("completed", "failed")
            or final.get("run_state") != receipt.get("terminal_outcome")
            or final.get("queue_state") != "idle"
            or final.get("state") not in ("queue_error", "review_required")
            or final.get("started_at") != receipt["started_at"] or row.get("partial") is not False
            or row.get("log") != "new_data" or not any(row.get("signals", {}).get(k) for k in FAILURES)):
        raise ValueError("no bounded failure signal; review manually")
    current = routines.check_plan(root, games, status, listing, onboarding.inventory(url)["tasks"])
    if (not current["ready"] or current["games"][game] != prior["games"][game]
            or safe_path(root, "runs", "daily", "pending-scope.json").exists()):
        raise ValueError("scope or task changed; inspect the full queue")
    return {"ready": False, "deferred": [game], "remaining": [g for g in games if g != game],
            "attribution": "shared_log_unverified", "retry_allowed": False,
            "preview": routines.fingerprint([pid, epoch, current, final]),
            "automatic_write_supported": False,
            "next": "review_scope_manually_in_yomori"}, current
