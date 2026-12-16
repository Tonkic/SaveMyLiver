"""Yomori conditional queue: pin the controller and require a complete approved scope."""

import re
from urllib.parse import urlsplit

from savemyliver.backends.yomori import observe


class QueueUnavailable(RuntimeError):
    """A public diagnostic; never propagate a server response or token to a plan."""


def reviewed_adapter(url: str):
    return ConditionalMcp(url) if url.strip() else None


class ConditionalMcp:
    """One short-lived client per operation. Do not probe or retry during emergency stop."""

    def __init__(self, url: str):
        self.url = observe.validate_yomori_url(url)
        endpoint = urlsplit(self.url)
        if not endpoint.port or endpoint.username is not None or endpoint.path not in ("/mcp", "/mcp/"):
            raise ValueError("expected a local Yomori MCP port and /mcp/ path")
        self.expected_controller = None

    def _call(self, action, fields=None):
        fields = fields or {}
        expected = fields.get("controller_id", self.expected_controller)
        if action != "identity" and (not token(expected) or self.expected_controller not in (None, expected)):
            raise ValueError("conditional request identity mismatch")
        try:
            result = observe.extract_structured(observe.call_mcp(
                "yomori_conditional_queue", {**fields, "action": action}, url=self.url, timeout=5))
        except RuntimeError as exc:
            error = str(exc)
            if any(marker in error for marker in ("Bearer", "令牌", "HTTP 401", "HTTP 403")):
                raise QueueUnavailable("check_yomori_mcp_token") from None
            if "CONTROL_DISABLED" in error:
                raise QueueUnavailable("control_permission_required") from None
            if any(marker in error for marker in ("未知工具", "unknown tool", "CONDITIONAL_QUEUE_DISABLED")):
                raise QueueUnavailable("update_yomori_conditional_queue") from None
            raise QueueUnavailable("conditional_snapshot_unavailable") from None
        controller = result.get("controller_id")
        if not token(controller) or (expected is not None and controller != expected):
            raise ValueError("conditional controller identity mismatch")
        self.expected_controller = controller
        return result

    def identity(self):
        return self._call("identity")["controller_id"]

    def snapshot(self):
        return self.snapshot_for(None)

    def snapshot_for(self, scope_channel):
        if scope_channel is not None and not token(scope_channel):
            raise ValueError("invalid scoped channel")
        if self.expected_controller is None:
            self.identity()
        return self._call("snapshot", {"scope_channel": scope_channel} if scope_channel else {})

    def prepare(self, controller):
        if not token(controller) or self.identity() != controller:
            raise ValueError("review the current controller before preparing task IDs")
        before = self.snapshot()
        if (before.get("contract") != "conditional-queue-v1" or before.get("blocker") != "task_ids_unavailable"
                or before.get("executable") is not False or not before.get("tasks")):
            raise ValueError("task ID preparation is not required; inspect a fresh plan")
        self._call("prepare", {"controller_id": controller})
        after = self.snapshot()
        rows = after.get("tasks")
        ids = [row.get("task_id") for row in rows if isinstance(row, dict)] if isinstance(rows, list) else []
        if (after.get("contract") != "conditional-queue-v1" or not ids or len(ids) != len(rows)
                or not all(map(token, ids)) or len(set(ids)) != len(ids) or after.get("blocker") == "task_ids_unavailable"):
            raise ValueError("could not verify prepared task IDs; inspect Yomori")
        return {"queue_started": False, "task_ids_ready": True, "next": "daily_plan"}

    def start(self, request):
        if self.expected_controller is None or request.get("controller_id") != self.expected_controller:
            raise ValueError("conditional start identity mismatch")
        return self._call("start", request)

    def receipt_for(self, controller, operation):
        return self._call("receipt", {"controller_id": controller, "operation_id": operation})

    def cancel(self, request):
        return self._call("cancel", request)


def token(value):
    return isinstance(value, str) and re.fullmatch(r"[A-Za-z0-9._-]{1,128}", value) is not None


def digest(value):
    return isinstance(value, str) and re.fullmatch(r"[0-9a-f]{64}", value) is not None


def fetch_snapshot(adapter, scope_channel=None):
    if scope_channel is None:
        return adapter.snapshot()
    scoped = getattr(adapter, "snapshot_for", None)
    if not token(scope_channel) or not callable(scoped):
        raise ValueError("controller does not support explicit channel scope")
    return scoped(scope_channel)


def approved_scope(snapshot, plan, listing):
    """Normalize only the complete, ordered set of reviewed tasks and implicit Finish."""
    if not isinstance(snapshot, dict) or snapshot.get("contract") != "conditional-queue-v1":
        raise ValueError("unsupported conditional startup contract")
    controller = snapshot.get("controller_id")
    revision, finish = snapshot.get("revision"), snapshot.get("finish_digest")
    tasks = snapshot.get("tasks")
    if (snapshot.get("executable") is not True or "blocker" not in snapshot or snapshot["blocker"] is not None
            or type(snapshot.get("max_channels")) is not int or snapshot["max_channels"] != 1
            or snapshot.get("finish_policy") != "keep"):
        raise ValueError("conditional snapshot is not executable for one Keep channel")
    if not token(controller) or not digest(revision) or not digest(finish) or not isinstance(tasks, list):
        raise ValueError("incomplete conditional startup snapshot")
    scope_channel = plan.get("scope_channel")
    if snapshot.get("scope_channel") != scope_channel or (scope_channel is not None and not token(scope_channel)):
        raise ValueError("conditional snapshot scope does not match the approved channel")
    approved = {(g["channel_id"], g["task"]): g["task_ref"] for g in plan["games"].values()}
    enabled = [t for t in listing["tasks"] if t["enabled"]]
    if scope_channel is not None:
        if any(not token(t.get("channelId")) for t in enabled):
            raise ValueError("cannot prove ownership of every enabled task")
        enabled = [t for t in enabled if t["channelId"] == scope_channel]
    if len(tasks) != len(enabled) or len(tasks) != len(approved):
        raise ValueError("conditional startup scope changed")
    result, ids = [], set()
    for item, old in zip(tasks, enabled, strict=True):
        channel = old["channelId"]
        if not isinstance(item, dict):
            raise ValueError("invalid conditional task")
        task_id, binding = item.get("task_id"), item.get("binding_digest")
        if (not token(task_id) or task_id in ids or not digest(binding)
                or item.get("channel_id") != channel
                or item.get("task_ref") != approved.get((channel, old["name"]))):
            raise ValueError("conditional startup task binding changed or is invalid")
        ids.add(task_id)
        result.append({"task_id": task_id, "channel_id": channel, "binding_digest": binding})
    if not result or len(result) > 128 or len({t["channel_id"] for t in result}) != 1:
        raise ValueError("conditional scope requires one channel")

    return {"contract": "conditional-queue-v1", "controller_id": controller, "revision": revision,
            "finish_digest": finish, "tasks": result,
            **({"scope_channel": scope_channel} if scope_channel is not None else {})}


TERMINAL = frozenset({"completed", "failed", "cancelled", "rejected", "conflict"})


def outcome(response, controller_id, operation_id, known_run=None):
    """Interpret only a receipt from the approved controller, operation and run."""
    if (not isinstance(response, dict) or not token(controller_id)
            or response.get("controller_id") != controller_id or response.get("operation_id") != operation_id):
        return "dispatch_unknown", None
    if ("run_id" not in response or any(type(response.get(k)) is not bool
                                        for k in ("terminal", "is_running", "never_dispatched"))):
        return "dispatch_unknown", None
    run_id = response["run_id"]
    if (run_id is not None and not token(run_id)) or (known_run is not None and run_id != known_run):
        return "dispatch_unknown", None
    state = response.get("status")
    terminal, running, not_sent = (response[k] for k in ("terminal", "is_running", "never_dispatched"))
    stages = ("not_dispatched",) if not_sent else ("agent_terminal",) if terminal else (
        ("agent_accepted",) if running else ("reserved", "send_unconfirmed", "sent")
    )
    if "dispatch_stage" in response and response["dispatch_stage"] not in stages:
        return "dispatch_unknown", None
    if state == "accepted" and run_id and not terminal and not not_sent:
        return ("running" if running else "accepted_pending"), run_id
    if terminal and not running:
        if state == "completed" and run_id and not not_sent:
            return state, run_id
        if state in ("failed", "cancelled") and (run_id or (not_sent and state == "cancelled")):
            return state, run_id
        if state in ("conflict", "rejected") and run_id is None and not_sent:
            return state, None
    return "dispatch_unknown", None


def read_receipt(adapter, controller, operation):
    # Older injected fixtures have no network transport. Wire adapters must send the original identity.
    bound = getattr(adapter, "receipt_for", None)
    return bound(controller, operation) if callable(bound) else adapter.receipt(operation)


def controller_identity(adapter):
    query = getattr(adapter, "identity", None)
    if callable(query):
        return query()
    # Offline protocol fixtures implement side-effect-free snapshots.
    data = adapter.snapshot()
    return data.get("controller_id") if isinstance(data, dict) else None
