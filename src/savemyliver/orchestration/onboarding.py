"""Discover only Yomori's public script metadata; never load controller credentials."""

from __future__ import annotations

import re
from pathlib import Path

from savemyliver.backends.yomori.observe import call_mcp, connect_channel, extract_structured
from savemyliver.catalog.profile import (
    GAME_CATALOG,
    GameProfileEntry,
    UserProfile,
    channel_name,
    is_placeholder_target,
    load_profile,
    save_profile,
)
from savemyliver.execution.window_lease import WindowLease, window_lock_dir
from savemyliver.knowledge.storage import safe_path


def rpc(url, tool, **args):
    return extract_structured(call_mcp(tool, args, url=url, timeout=10))


def public_channels(status):
    channels = status.get("channels")
    if not isinstance(channels, list):
        raise ValueError("Yomori did not report channels")
    result = {}
    for item in channels:
        if not isinstance(item, dict):
            raise ValueError("invalid Yomori channel entry")
        cid = item.get("id")
        if not isinstance(cid, str) or not cid.strip() or cid.casefold() in result:
            raise ValueError("missing or duplicate channel ID")
        result[cid.casefold()] = {k: item.get(k) for k in (
            "id", "name", "state", "agentOnline", "mcpReady", "width", "height", "clientMode"
        )}
    return result


def controller_issue(status):
    """Return a stable, public reason without echoing a controller payload."""
    if status is None or status == {}:
        return "check_install_start_or_enable_yomori_mcp"
    if not isinstance(status, dict):
        return "check_yomori_response"
    queue = status.get("queue")
    if not isinstance(queue, dict) or type(queue.get("isRunning")) is not bool:
        return "check_yomori_queue_status"
    if type(status.get("controlAllowed")) is not bool:
        return "check_yomori_control_status"
    try:
        public_channels(status)
    except ValueError:
        return "check_yomori_channels"
    return None



def ready(channel):
    return (channel.get("state") == "Connected" and channel.get("agentOnline") is True
            and channel.get("mcpReady") is True)


def bound_channel(entry, channels):
    if not entry or not entry.enabled or not entry.channel_id:
        return None
    channel = channels.get(entry.channel_id.casefold())
    if not channel or is_placeholder_target(entry.target):
        return None
    needle = channel_name(entry.target).casefold()
    hits = [c for c in channels.values() if needle in (c["id"].casefold(), str(c["name"]).casefold())]
    return channel if hits == [channel] else None


def inventory(url):
    installed = rpc(url, "yomori_scripts", action="installed")
    tasks = installed.get("tasks") if isinstance(installed, dict) else None
    if not isinstance(tasks, list) or any(
        not isinstance(task, dict)
        or not all(isinstance(task.get(k), str) and task[k].strip() for k in ("name", "channelId"))
        or not valid_ref(task.get("taskRef"))
        or type(task.get("enabled")) is not bool
        or (task.get("projectId") is not None and not isinstance(task["projectId"], str))
        for task in tasks
    ):
        raise ValueError("Yomori script inventory unavailable or malformed")
    visible = [{k: task.get(k) for k in (
        "name", "channelId", "enabled", "taskRef", "projectId", "presetId", "type"
    )} for task in tasks]
    entries, invalid_projects = [], set()
    raw_entries = installed.get("entries")
    known = isinstance(raw_entries, list)
    projects = {v["yomori_script_id"] for v in GAME_CATALOG.values()} - {None, ""}
    for item in raw_entries if known else ():
        project = item.get("projectId") if isinstance(item, dict) else None
        if not isinstance(project, str) or not project.strip():
            known = False
            continue
        if project not in projects:
            continue
        entry = item.get("entry")
        if (not isinstance(entry, dict) or not isinstance(entry.get("entryId"), str)
                or not entry["entryId"].strip()
                or type(entry.get("needsManualSetup")) is not bool):
            invalid_projects.add(project)
            continue
        entries.append({"projectId": project, **{k: entry.get(k) for k in (
            "entryId", "version", "managed", "presets", "needsManualSetup"
        )}})
    return {"tasks": visible, "entries": entries, "entries_known": known,
            "invalid_entry_projects": sorted(invalid_projects)}


def valid_ref(ref):
    return isinstance(ref, str) and re.fullmatch(r"[a-fA-F0-9]{64}", ref) is not None


def task_kind(task, game, cid):
    """A wrapper without a project may be selected manually, never inferred."""
    project = GAME_CATALOG[game]["yomori_script_id"]
    if (not project or task.get("channelId") != cid or not task.get("name")
            or not valid_ref(task.get("taskRef"))):
        return None
    if task.get("projectId") == project:
        return "project"
    if task.get("projectId") in (None, "") and task.get("type") == "wrapper":
        return "manual_wrapper"
    return None


def pinned(tasks, game, cid, ref):
    if not valid_ref(ref):
        raise ValueError("select one reviewed taskRef from onboarding")
    matches = [t for t in tasks if t.get("taskRef") == ref]
    if len(matches) != 1 or matches[0].get("channelId") != cid:
        raise ValueError("task reference changed or channel mismatch")
    task = matches[0]
    if not task_kind(task, game, cid):
        raise ValueError("wrong script project or unsupported entry")
    return task


def bind(root, url, status, tasks, bindings, task_refs):
    if status.get("controlAllowed") is not True:
        raise ValueError("Yomori authorization required before binding")
    if not bindings or set(bindings) - GAME_CATALOG.keys() or set(task_refs) - bindings.keys():
        raise ValueError("supply game -> channel ID, and optional game -> reviewed taskRef")
    channels = public_channels(status)
    safe_path(root, "local", "profile.yaml")
    safe_path(root, "local", "scripts")
    profile = load_profile(root) or UserProfile()
    if not profile.games:
        profile.endpoints.yomori_url = url
    for game, cid in bindings.items():
        channel = channels.get(cid.casefold())
        if not channel or not ready(channel) or cid != channel["id"]:
            raise ValueError(f"{game}: exact connected channel ID required")
        entry = profile.games.get(game) or GameProfileEntry(backend="yomori", target=cid)
        if entry.channel_id != cid:
            entry.daily_task_ref = ""
        entry.target, entry.channel_id, entry.enabled = f"yomori:{cid}", cid, True
        if game in task_refs:
            pinned(tasks, game, cid, task_refs[game])
            entry.daily_task_ref = task_refs[game]
        if game in task_refs or game == "ww":
            entry.daily_script = GAME_CATALOG[game]["default_daily_script"]
        if not bound_channel(entry, channels):
            raise ValueError("ambiguous channel")
        profile.games[game] = entry
    refs = [e.daily_task_ref for e in profile.games.values() if e.daily_task_ref]
    if len(set(refs)) != len(refs):
        raise ValueError("one task cannot be bound to multiple games")
    save_profile(root, profile)
    return {"bound": sorted(bindings), "queue_started": False}


def onboard(root: Path, url, action, bindings, task_refs, game, channel_id, entry_id,
            preset_id, confirmation, operation_id):
    if action == "inspect":
        if not operation_id:
            raise ValueError("operation_id required")
        return rpc(url, "yomori_scripts", action="inspect", operationId=operation_id)
    if action == "scan":
        try:
            status = rpc(url, "yomori_status", log_lines=0)
        except (OSError, ValueError, RuntimeError, TypeError):
            status = None
        if issue := controller_issue(status):
            return {"status": "unavailable", "next": issue, "channels": [], "games": {}}
        channels = public_channels(status)
        profile = load_profile(root) or UserProfile()
        result = {"channels": list(channels.values()), "control_allowed": status.get("controlAllowed") is True,
                  "queue_running": status.get("queue", {}).get("isRunning"), "games": {}}
        for gid, meta in GAME_CATALOG.items():
            entry = profile.games.get(gid)
            channel = bound_channel(entry, channels)
            result["games"][gid] = {"script": meta["default_daily_script"],
                "channel_id": channel["id"] if channel else None, "connected": bool(channel and ready(channel)),
                "task_bound": bool(entry and entry.daily_task_ref),
                "exe_configured": bool(entry and entry.game_exe)}
        try:
            result.update(inventory(url))
            result["projects"] = [p for p in rpc(url, "yomori_scripts", action="catalog")["projects"]
                                  if p["projectId"] in {"sra", "zzz", "okef"}]
        except (OSError, ValueError, RuntimeError, KeyError):
            result["script_catalog_unavailable"] = True
        return result
    with WindowLease(window_lock_dir(root), "yomori:daily-queue"):
        status = rpc(url, "yomori_status", log_lines=0)
        if issue := controller_issue(status):
            raise ValueError(issue)
        if status["queue"]["isRunning"] is not False:
            raise ValueError("queue busy or unknown")
        if action == "bind":
            return bind(root, url, status, inventory(url)["tasks"] if task_refs else [], bindings, task_refs)
        if status.get("controlAllowed") is not True:
            raise ValueError("Yomori authorization required")
        channel = public_channels(status).get(channel_id.casefold())
        if action == "connect" and channel and channel["id"] == channel_id:
            if channel["state"] == "Disconnected":
                with WindowLease(window_lock_dir(root), "yomori:" + channel_id):
                    connect_channel(channel_id, url=url)
            return {"next": "scan", "requested_channel": channel_id}
        project = GAME_CATALOG.get(game, {}).get("yomori_script_id")
        if not project or action not in ("download", "create"):
            raise ValueError("expected scan, bind, connect, download, inspect or create; WW uses local OKWW")
        args = {"action": action, "projectId": project}
        if confirmation:
            args["confirmation"] = confirmation
        if action == "download":
            return rpc(url, "yomori_script_package", **args)
        if not channel or not ready(channel) or channel["id"] != channel_id or not entry_id:
            raise ValueError("create requires a connected channel and an installed entry")
        args.update(channelId=channel_id, entryId=entry_id)
        if preset_id:
            args["presetId"] = preset_id
        return rpc(url, "yomori_script_task", **args)
