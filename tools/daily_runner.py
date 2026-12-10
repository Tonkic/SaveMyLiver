"""Profile-driven one-click daily orchestrator with live HUD status sync.

Reads enabled games and loopback endpoints from ``local/profile.yaml`` (no
machine-specific channel names, device IDs, or absolute paths are hardcoded):
- Yomori branch: waits for Yomori MCP, connects configured channels without
  hiding viewer windows, resets a stale idle-stuck queue if needed, starts the
  enabled daily task queue, and streams live progress / error alerts to the
  local ``savemyliver-hud`` MCP server.
- Wuthering Waves (``ww``) branch: checks local ``RustDeskMCP.exe`` and remote
  desktop window state in parallel, waits for manual remote connection without
  handling credentials or stealing host foreground, and runs the supervised
  OKWW-DualPC daily entry once the remote window is verified in the background.
"""

from __future__ import annotations

import argparse
import ctypes
import json
import logging
import os
import re
import subprocess
import threading
import time
import urllib.error
import urllib.request
from collections.abc import Callable
from ctypes import wintypes
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any
from urllib.parse import urlparse

from savemyliver.catalog.profile import (
    DEFAULT_RUSTDESK_URL,
    DEFAULT_YOMORI_URL,
    is_placeholder_target,
    load_profile,
    resolve_endpoints,
)

ROOT = Path(__file__).resolve().parents[1]
LOGGER = logging.getLogger("savemyliver.daily_runner")
MCP_CALL_ERRORS = (OSError, RuntimeError, ValueError, TypeError, urllib.error.URLError, json.JSONDecodeError)

DEFAULT_HUD_URL = "http://127.0.0.1:23150/mcp/"
MUTEX_NAME = r"Local\SaveMyLiverDailyRunner"
ERROR_ALREADY_EXISTS = 183
CREATE_NO_WINDOW = 0x08000000

IDLE_BADGES = frozenset({"", "空闲", "idle"})
PENDING_BADGES = frozenset({"等待", "排队", "排队中", "待执行", "queued", "pending", "waiting"})
RUNNING_BADGE_KEYWORDS = ("执行", "运行", "进行", "启动", "running")
ERROR_BADGE_KEYWORDS = ("失败", "异常", "错误", "超时", "中断", "error", "fail", "timeout")
EMPTY_TASK_MARKERS = frozenset({"", "-", "－", "—", "none", "null"})
LOOPBACK_HOSTS = frozenset({"127.0.0.1", "localhost", "::1"})
MAX_MCP_RESPONSE_BYTES = 4 * 1024 * 1024


class _NoRedirectHandler(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        if fp is not None:
            fp.close()
        raise RuntimeError(f"MCP HTTP {code} redirect is disallowed for loopback endpoint")


_LOCAL_MCP_OPENER = urllib.request.build_opener(
    urllib.request.ProxyHandler({}),
    _NoRedirectHandler(),
)


def _ensure_loopback_url(url: str) -> str:
    cleaned = url.strip()
    parsed = urlparse(cleaned)
    host = (parsed.hostname or "").strip().lower()
    if (
        parsed.scheme not in {"http", "https"}
        or host not in LOOPBACK_HOSTS
        or parsed.username
        or parsed.password
        or parsed.query
        or parsed.fragment
    ):
        raise ValueError(f"Refusing non-loopback or unsafe MCP endpoint: {url!r}")
    return cleaned


def _extract_mcp_payload(result: dict[str, Any]) -> dict[str, Any]:
    structured = result.get("structuredContent")
    if isinstance(structured, dict):
        return structured
    for item in result.get("content", []):
        if item.get("type") == "text" and isinstance(item.get("text"), str):
            raw = item["text"].strip()
            if raw.startswith("{") and raw.endswith("}"):
                try:
                    parsed = json.loads(raw)
                    if isinstance(parsed, dict):
                        return parsed
                except json.JSONDecodeError:
                    pass
    return {}


def call_jsonrpc(
    url: str,
    method: str,
    params: dict[str, Any] | None = None,
    *,
    timeout: float = 15.0,
    bearer_token: str = "",
) -> dict[str, Any]:
    """Send one JSON-RPC 2.0 request to a loopback Streamable HTTP MCP server."""
    target_url = _ensure_loopback_url(url)
    payload_obj: dict[str, Any] = {
        "jsonrpc": "2.0",
        "id": 1,
        "method": method,
    }
    if params is not None:
        payload_obj["params"] = params
    body = json.dumps(payload_obj, ensure_ascii=False).encode("utf-8")
    headers = {
        "Content-Type": "application/json; charset=utf-8",
        "Accept": "application/json, text/event-stream",
    }
    if bearer_token:
        headers["Authorization"] = f"Bearer {bearer_token}"
    req = urllib.request.Request(target_url, data=body, headers=headers, method="POST")
    with _LOCAL_MCP_OPENER.open(req, timeout=timeout) as resp:
        raw_bytes = resp.read(MAX_MCP_RESPONSE_BYTES + 1)
    if len(raw_bytes) > MAX_MCP_RESPONSE_BYTES:
        raise RuntimeError(f"MCP response from {target_url} exceeded {MAX_MCP_RESPONSE_BYTES} bytes")
    text = raw_bytes.decode("utf-8", errors="replace").strip()
    if not text:
        return {}
    # Handle SSE-wrapped JSON-RPC payloads (e.g. "data: {...}") if a server emits them.
    if text.startswith(("event:", "data:")):
        data_lines = [
            line[5:].strip()
            for line in text.splitlines()
            if line.startswith("data:") and line[5:].strip()
        ]
        if data_lines:
            text = data_lines[-1]
    data = json.loads(text)
    if not isinstance(data, dict):
        raise TypeError(f"Unexpected JSON-RPC response from {target_url}")
    if "error" in data and data["error"] is not None:
        err = data["error"]
        msg = err.get("message", str(err)) if isinstance(err, dict) else str(err)
        raise RuntimeError(f"MCP error ({method}): {msg}")
    result = data.get("result")
    if not isinstance(result, dict):
        return {}
    if result.get("isError"):
        msg = next(
            (
                str(item.get("text", "")).strip()
                for item in result.get("content", [])
                if item.get("type") == "text" and item.get("text")
            ),
            "unknown tool error",
        )
        raise RuntimeError(f"MCP tool rejected ({method}): {msg}")
    return result


def call_mcp_tool(
    url: str,
    name: str,
    arguments: dict[str, Any] | None = None,
    *,
    timeout: float = 15.0,
    bearer_token: str = "",
) -> dict[str, Any]:
    result = call_jsonrpc(
        url,
        "tools/call",
        {"name": name, "arguments": arguments or {}},
        timeout=timeout,
        bearer_token=bearer_token,
    )
    return _extract_mcp_payload(result)


def list_mcp_tool_names(url: str, *, timeout: float = 5.0, bearer_token: str = "") -> set[str]:
    result = call_jsonrpc(url, "tools/list", {}, timeout=timeout, bearer_token=bearer_token)
    tools = result.get("tools", [])
    if not isinstance(tools, list):
        return set()
    return {
        str(item.get("name", "")).strip()
        for item in tools
        if isinstance(item, dict) and str(item.get("name", "")).strip()
    }


class SingleInstanceLock:
    """Windows named mutex preventing overlapping one-click daily runs."""

    def __init__(self, name: str = MUTEX_NAME) -> None:
        self.name = name
        self._handle: int | None = None

    def acquire(self) -> bool:
        if os.name != "nt":
            return True
        kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)
        kernel32.CreateMutexW.argtypes = [wintypes.LPVOID, wintypes.BOOL, wintypes.LPCWSTR]
        kernel32.CreateMutexW.restype = wintypes.HANDLE
        handle = kernel32.CreateMutexW(None, False, self.name)
        if not handle:
            return True
        last_err = ctypes.get_last_error()
        if last_err == ERROR_ALREADY_EXISTS:
            kernel32.CloseHandle(handle)
            return False
        self._handle = int(handle)
        return True

    def release(self) -> None:
        if self._handle is not None and os.name == "nt":
            kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)
            kernel32.CloseHandle(wintypes.HANDLE(self._handle))
            self._handle = None


class HudReporter:
    """Thread-safe, deduplicating best-effort reporter for savemyliver-hud MCP."""

    def __init__(
        self,
        hud_url: str | None,
        *,
        enabled: bool = True,
        caller: Callable[[str, str, dict[str, Any]], dict[str, Any]] | None = None,
    ) -> None:
        self.hud_url = hud_url.strip() if hud_url else ""
        self.enabled = enabled and bool(self.hud_url)
        self._caller = caller or (lambda u, n, a: call_mcp_tool(u, n, a, timeout=4.0))
        self._lock = threading.Lock()
        self._last_payload: dict[str, tuple[Any, ...]] = {}

    def update(
        self,
        agent: str,
        *,
        title: str,
        thought: str,
        next_action: str = "",
        status: str = "running",
        progress: int | None = None,
    ) -> bool:
        if not self.enabled:
            return False
        sig = (title, thought, next_action, status, progress)
        with self._lock:
            if self._last_payload.get(agent) == sig:
                return True
            args: dict[str, Any] = {
                "agent": agent,
                "title": title,
                "thought": thought,
                "next_action": next_action,
                "status": status,
                "progress": progress,
            }
            try:
                self._caller(self.hud_url, "hud_update", args)
                self._last_payload[agent] = sig
                return True
            except MCP_CALL_ERRORS as exc:
                LOGGER.debug("HUD update ignored (%s): %s", agent, exc)
                return False

    def clear(self, agent: str) -> bool:
        if not self.enabled:
            return False
        with self._lock:
            self._last_payload.pop(agent, None)
            try:
                self._caller(self.hud_url, "hud_clear", {"agent": agent})
                return True
            except MCP_CALL_ERRORS as exc:
                LOGGER.debug("HUD clear ignored (%s): %s", agent, exc)
                return False


@dataclass(frozen=True)
class DailyPlan:
    yomori_url: str
    rustdesk_url: str
    yomori_games: list[str] = field(default_factory=list)
    yomori_channels: list[str] = field(default_factory=list)
    ww_enabled: bool = False
    ww_peer_id: str = ""


def build_daily_plan(root: Path) -> DailyPlan:
    """Resolve enabled daily targets and loopback endpoints from local/profile.yaml."""
    yomori_url, rustdesk_url = resolve_endpoints(root)
    profile = load_profile(root)
    yomori_games: list[str] = []
    yomori_channels: list[str] = []
    seen_channels: set[str] = set()
    ww_enabled = False
    ww_peer_id = ""

    games = profile.games if profile is not None else {}
    for game_id, entry in games.items():
        if not entry.enabled:
            continue
        target = entry.target.strip()
        if not target or is_placeholder_target(target):
            continue
        backend = entry.backend.strip().lower()
        if backend == "yomori" or target.lower().startswith("yomori:"):
            yomori_games.append(str(game_id))
            ch_id = entry.channel_id.strip()
            ch_name = target.split(":", 1)[1].strip() if ":" in target else target
            resolved = ch_id or ch_name
            if resolved and resolved.casefold() not in seen_channels:
                seen_channels.add(resolved.casefold())
                yomori_channels.append(resolved)
        elif backend == "rustdesk" or target.lower().startswith("rustdesk:"):
            peer = target.split(":", 1)[1].strip() if ":" in target else target
            if peer.isascii() and peer.isdecimal():
                ww_enabled = True
                ww_peer_id = peer

    return DailyPlan(
        yomori_url=yomori_url or DEFAULT_YOMORI_URL,
        rustdesk_url=rustdesk_url or DEFAULT_RUSTDESK_URL,
        yomori_games=yomori_games,
        yomori_channels=yomori_channels,
        ww_enabled=ww_enabled,
        ww_peer_id=ww_peer_id,
    )


def parse_progress_fraction(progress_text: str, *, fallback_total: int = 0) -> tuple[int, int]:
    """Parse Yomori progress strings like ``合计 2 / 3`` or ``1 / 3``."""
    match = re.search(r"(\d+)\s*/\s*(\d+)", progress_text or "")
    if match:
        done = int(match.group(1))
        total = int(match.group(2))
        return max(0, done), max(0, total)
    return 0, max(0, fallback_total)


def _norm_badge(task: dict[str, Any]) -> str:
    return str(task.get("badge", "")).strip()


def _is_empty_task_name(name: str | None) -> bool:
    return (name or "").strip().lower() in EMPTY_TASK_MARKERS


def is_task_running(task: dict[str, Any]) -> bool:
    badge = _norm_badge(task).lower()
    return any(kw in badge for kw in RUNNING_BADGE_KEYWORDS)


def is_task_error(task: dict[str, Any]) -> bool:
    badge = _norm_badge(task).lower()
    return any(kw in badge for kw in ERROR_BADGE_KEYWORDS)


def is_stuck_idle_queue(queue: dict[str, Any], tasks: list[dict[str, Any]]) -> bool:
    """Detect Yomori's stale running flag where currentTask is empty and every task is idle."""
    if not queue.get("isRunning"):
        return False
    if not _is_empty_task_name(str(queue.get("currentTask", ""))):
        return False
    if not tasks:
        return True
    return all(_norm_badge(t).lower() in IDLE_BADGES for t in tasks)


def _match_channel_record(channels: list[dict[str, Any]], query: str) -> dict[str, Any] | None:
    needle = query.strip().casefold()
    for ch in channels:
        if not isinstance(ch, dict):
            continue
        for key in ("id", "name", "user"):
            if str(ch.get(key, "")).strip().casefold() == needle:
                return ch
    return None


def _summarize_next_task(enabled_tasks: list[dict[str, Any]], current_task: str) -> str:
    active_names = {
        str(t.get("name", "")).strip()
        for t in enabled_tasks
        if is_task_running(t)
    }
    if not _is_empty_task_name(current_task):
        active_names.add(current_task.strip())
    for task in enabled_tasks:
        name = str(task.get("name", "")).strip()
        badge = _norm_badge(task).lower()
        if not name or name in active_names:
            continue
        if badge in IDLE_BADGES or badge in PENDING_BADGES:
            return f"待执行：{name}"
    return "等待当前队列收尾"


def run_yomori_daily(
    plan: DailyPlan,
    hud: HudReporter,
    *,
    dry_run: bool = False,
    wait_seconds: float = 60.0,
    connect_timeout: float = 45.0,
    poll_interval: float = 3.0,
    stall_timeout: float = 90.0,
    max_run_seconds: float = 4 * 3600.0,
    mcp_call: Callable[[str, str, dict[str, Any]], dict[str, Any]] | None = None,
    sleep_fn: Callable[[float], None] = time.sleep,
    monotonic_fn: Callable[[], float] = time.monotonic,
) -> dict[str, Any]:
    """Run or inspect the Yomori daily queue and sync status to the HUD."""
    if not plan.yomori_games:
        return {"status": "skipped", "reason": "no_enabled_yomori_games"}

    token = os.environ.get("YOMORI_MCP_TOKEN", "").strip()
    call = mcp_call or (
        lambda u, n, a: call_mcp_tool(u, n, a, timeout=20.0, bearer_token=token)
    )
    agent = "yomori"

    # 1. Wait for Yomori MCP to come online.
    deadline = monotonic_fn() + max(1.0, wait_seconds)
    status_data: dict[str, Any] | None = None
    last_err = ""
    while True:
        try:
            status_data = call(plan.yomori_url, "yomori_status", {})
            break
        except MCP_CALL_ERRORS as exc:
            last_err = str(exc)
            hud.update(
                agent,
                title="Yomori · 等待主控就绪",
                thought="正在等待本机 Yomori MCP 上线...",
                next_action="就绪后自动检查通道并启动队列",
                status="waiting",
                progress=5,
            )
            if monotonic_fn() >= deadline:
                msg = f"等待 Yomori MCP 超时：{last_err}"
                hud.update(
                    agent,
                    title="Yomori · 连接主控失败",
                    thought=msg,
                    next_action="请确认 Yomori 已启动并在「设置 → 开发者」开启 MCP",
                    status="error",
                    progress=None,
                )
                return {"status": "error", "error": msg}
            sleep_fn(min(poll_interval, 2.0))

    # 2. Check & connect configured channels without touching viewer visibility.
    channels = status_data.get("channels", []) if isinstance(status_data, dict) else []
    disconnected: list[str] = []
    for ch_query in plan.yomori_channels:
        rec = _match_channel_record(channels, ch_query)
        if rec is None:
            disconnected.append(ch_query)
        elif str(rec.get("state", "")) != "Connected":
            disconnected.append(str(rec.get("id") or rec.get("name") or ch_query))

    if disconnected and not dry_run:
        hud.update(
            agent,
            title="Yomori · 正在连接通道",
            thought=f"正在连接通道：{', '.join(disconnected)}",
            next_action="通道就绪后自动启动日常队列",
            status="running",
            progress=8,
        )
        for ch_id in disconnected:
            try:
                call(plan.yomori_url, "yomori_connect", {"channel": ch_id})
            except MCP_CALL_ERRORS as exc:
                LOGGER.debug("yomori_connect(%s) failed: %s", ch_id, exc)
        conn_deadline = monotonic_fn() + max(5.0, connect_timeout)
        while monotonic_fn() < conn_deadline:
            sleep_fn(min(poll_interval, 2.0))
            try:
                status_data = call(plan.yomori_url, "yomori_status", {})
                channels = status_data.get("channels", [])
            except MCP_CALL_ERRORS as exc:
                LOGGER.debug("yomori_status during connect poll failed: %s", exc)
                continue
            still_down = [
                q
                for q in plan.yomori_channels
                if (rec := _match_channel_record(channels, q)) is None
                or str(rec.get("state", "")) != "Connected"
                or rec.get("agentOnline") is False
            ]
            if not still_down:
                break

    # 3. Inspect task list and queue state.
    try:
        tasks_data = call(plan.yomori_url, "yomori_tasks", {"action": "list"})
    except MCP_CALL_ERRORS as exc:
        msg = f"读取 Yomori 任务队列失败：{exc}"
        hud.update(
            agent,
            title="Yomori · 读取队列失败",
            thought=msg,
            next_action="请确认 Yomori MCP 版本与权限状态",
            status="error",
            progress=None,
        )
        return {"status": "error", "error": msg}

    queue = status_data.get("queue", {}) if isinstance(status_data, dict) else {}
    if not isinstance(queue, dict):
        queue = {}
    if "isRunning" not in queue and "isRunning" in tasks_data:
        queue = {
            "isRunning": tasks_data.get("isRunning", False),
            "currentTask": tasks_data.get("currentTask", "－"),
            "progress": tasks_data.get("progress", ""),
            "statusText": "",
            "elapsed": "00:00",
        }
    tasks = tasks_data.get("tasks", [])
    if not isinstance(tasks, list):
        tasks = []
    enabled_tasks = [t for t in tasks if isinstance(t, dict) and t.get("enabled")]

    if not enabled_tasks:
        msg = "Yomori 当前没有已启用的日常任务"
        hud.update(
            agent,
            title="Yomori · 无已启用任务",
            thought=msg,
            next_action="请在 Yomori 主控勾选至少一项日常任务后重试",
            status="error",
            progress=None,
        )
        return {"status": "error", "error": msg}

    stuck_at_start = is_stuck_idle_queue(queue, tasks)
    if dry_run:
        return {
            "status": "dry_run",
            "channels": [
                {
                    "name": c.get("name"),
                    "id": c.get("id"),
                    "state": c.get("state"),
                    "agentOnline": c.get("agentOnline"),
                }
                for c in channels
                if isinstance(c, dict)
            ],
            "enabled_tasks": [str(t.get("name", "")) for t in enabled_tasks],
            "queue_running": bool(queue.get("isRunning")),
            "stuck_idle_queue": stuck_at_start,
            "control_allowed": bool(status_data.get("controlAllowed", True)),
        }

    # Reset stale stuck queue before starting a fresh daily run.
    if stuck_at_start:
        hud.update(
            agent,
            title="Yomori · 重置残留队列",
            thought="检测到上次运行的挂起队列（所有任务均为空闲），正在自动重置...",
            next_action="重置完成后自动启动今日日常",
            status="waiting",
            progress=10,
        )
        try:
            call(plan.yomori_url, "yomori_tasks", {"action": "stop"})
        except MCP_CALL_ERRORS as exc:
            msg = f"重置挂起队列失败：{exc}"
            hud.update(
                agent,
                title="Yomori · 队列重置失败",
                thought=msg,
                next_action="请打开 Yomori 手动点击停止后重试",
                status="error",
                progress=None,
            )
            return {"status": "error", "error": msg}

        stop_deadline = monotonic_fn() + 12.0
        while monotonic_fn() < stop_deadline:
            sleep_fn(min(poll_interval, 1.0))
            try:
                status_data = call(plan.yomori_url, "yomori_status", {})
                queue = status_data.get("queue", {}) if isinstance(status_data, dict) else {}
                if not queue.get("isRunning"):
                    break
            except MCP_CALL_ERRORS as exc:
                LOGGER.debug("yomori_status during stop wait failed: %s", exc)
                continue

        if queue.get("isRunning"):
            msg = "Yomori 内存队列处于僵尸挂起态（stop 无响应），请先在托盘退出 Yomori 主控后再点一键启动"
            hud.update(
                agent,
                title="Yomori · 需重启主控清空挂起队列",
                thought=msg,
                next_action="退出 Yomori 后再点「一键启动」即可自动拉起并开跑",
                status="error",
                progress=None,
            )
            return {"status": "error", "error": msg}

    # Start queue if not already actively running.
    attached_existing = bool(queue.get("isRunning"))
    if not attached_existing:
        try:
            start_res = call(plan.yomori_url, "yomori_tasks", {"action": "start"})
        except MCP_CALL_ERRORS as exc:
            msg = f"启动 Yomori 日常队列失败：{exc}"
            hud.update(
                agent,
                title="Yomori · 启动失败",
                thought=msg,
                next_action="请检查 Yomori 开发者 MCP 写权限与任务配置",
                status="error",
                progress=None,
            )
            return {"status": "error", "error": msg}

        if not start_res.get("started") and not start_res.get("isRunning"):
            msg = str(start_res.get("message") or "Yomori 未确认队列启动")
            hud.update(
                agent,
                title="Yomori · 启动未生效",
                thought=msg,
                next_action="请查看 Yomori 界面提示",
                status="error",
                progress=None,
            )
            return {"status": "error", "error": msg}

    total_enabled = len(enabled_tasks)
    first_task_name = str(enabled_tasks[0].get("name", "日常任务"))
    hud.update(
        agent,
        title=f"Yomori 日常 (0/{total_enabled})",
        thought=(
            f"已接管运行中的队列（共 {total_enabled} 项）"
            if attached_existing
            else f"已启动今日日常队列（共 {total_enabled} 项）：{first_task_name}"
        ),
        next_action=_summarize_next_task(enabled_tasks, first_task_name),
        status="running",
        progress=12,
    )

    # 4. Monitor live progress until queue stops or abnormal stall.
    run_start = monotonic_fn()
    run_deadline = run_start + max(30.0, max_run_seconds)
    saw_running = attached_existing
    stuck_since: float | None = None
    last_status_text = ""
    last_progress_text = f"0 / {total_enabled}"
    last_elapsed = "00:00"
    last_tasks: list[dict[str, Any]] = enabled_tasks
    consecutive_errors = 0

    while True:
        sleep_fn(poll_interval)
        now = monotonic_fn()
        if now >= run_deadline:
            msg = f"Yomori 队列监控超时（已运行 {last_elapsed}）"
            hud.update(
                agent,
                title="Yomori · 执行超时",
                thought=msg,
                next_action="请打开 Yomori 检查是否卡在弹窗或登录页",
                status="error",
                progress=None,
            )
            return {"status": "error", "error": msg, "progress": last_progress_text}

        try:
            status_data = call(plan.yomori_url, "yomori_status", {})
            tasks_data = call(plan.yomori_url, "yomori_tasks", {"action": "list"})
            consecutive_errors = 0
        except MCP_CALL_ERRORS as exc:
            consecutive_errors += 1
            if consecutive_errors >= 6:
                msg = f"连续 6 次读取 Yomori 状态失败：{exc}"
                hud.update(
                    agent,
                    title="Yomori · 状态同步中断",
                    thought=msg,
                    next_action="请检查 Yomori 主控是否意外退出",
                    status="error",
                    progress=None,
                )
                return {"status": "error", "error": msg}
            continue

        queue = status_data.get("queue", {}) if isinstance(status_data, dict) else {}
        if not isinstance(queue, dict):
            queue = {}
        tasks = tasks_data.get("tasks", [])
        if isinstance(tasks, list) and tasks:
            last_tasks = [t for t in tasks if isinstance(t, dict) and t.get("enabled")]

        is_running = bool(queue.get("isRunning", tasks_data.get("isRunning", False)))
        current_task = str(queue.get("currentTask") or tasks_data.get("currentTask") or "－").strip()
        last_status_text = str(queue.get("statusText", "")).strip()
        last_progress_text = str(queue.get("progress") or tasks_data.get("progress") or last_progress_text).strip()
        last_elapsed = str(queue.get("elapsed", last_elapsed)).strip() or last_elapsed

        done_count, total_count = parse_progress_fraction(
            last_progress_text,
            fallback_total=len(last_tasks) or total_enabled,
        )

        if is_running:
            saw_running = True
            active_tasks = [str(t.get("name", "")).strip() for t in last_tasks if is_task_running(t)]
            if not active_tasks and not _is_empty_task_name(current_task):
                active_tasks = [current_task]

            if is_stuck_idle_queue(queue, tasks if isinstance(tasks, list) else []):
                if now - run_start > 15.0:
                    if stuck_since is None:
                        stuck_since = now
                    elif now - stuck_since >= stall_timeout:
                        msg = f"队列长时间挂起（{last_status_text or '执行中'}，进度 {last_progress_text}，全部任务为空闲）"
                        hud.update(
                            agent,
                            title="Yomori · 队列疑似卡死",
                            thought=msg,
                            next_action="请打开 Yomori 核对通道状态或手动重启队列",
                            status="error",
                            progress=None,
                        )
                        return {"status": "error", "error": msg, "progress": last_progress_text}
            else:
                stuck_since = None

            pct = 15
            if total_count > 0:
                pct = min(98, max(12, round((done_count / total_count) * 100)))
            active_desc = " / ".join(active_tasks) if active_tasks else (last_status_text or "准备任务中")
            hud.update(
                agent,
                title=f"Yomori 日常 ({done_count}/{total_count})",
                thought=f"执行中：{active_desc} · 耗时 {last_elapsed}",
                next_action=_summarize_next_task(last_tasks, current_task),
                status="running",
                progress=pct,
            )
            continue

        # Queue is no longer running. Allow brief startup grace if start just occurred.
        if not saw_running and (now - run_start) < max(6.0, poll_interval * 2):
            continue

        failed_names = [
            str(t.get("name", "")).strip()
            for t in last_tasks
            if is_task_error(t)
        ]
        abnormal_reason = str(queue.get("abnormalReason", "")).strip()
        has_abnormal = (
            bool(failed_names)
            or bool(queue.get("hasAbnormal"))
            or bool(abnormal_reason)
            or any(kw in last_status_text for kw in ("异常", "失败", "错误"))
        )
        was_stopped = "已停止" in last_status_text

        if has_abnormal:
            if failed_names:
                detail = f"异常任务：{'、'.join(failed_names)}"
                if abnormal_reason:
                    detail = f"{detail}（{abnormal_reason}）"
            else:
                detail = abnormal_reason or last_status_text or "存在异常任务"
            hud.update(
                agent,
                title="Yomori 日常有异常",
                thought=f"{detail} · 进度 {last_progress_text} · 耗时 {last_elapsed}",
                next_action="请打开 Yomori 日志确认失败项",
                status="error",
                progress=None,
            )
            return {
                "status": "error",
                "error": detail,
                "status_text": last_status_text,
                "progress": last_progress_text,
                "elapsed": last_elapsed,
            }

        if was_stopped:
            hud.update(
                agent,
                title="Yomori 日常已停止",
                thought=f"队列已手动或异常停止 · 进度 {last_progress_text} · 耗时 {last_elapsed}",
                next_action="如需继续请再次点击一键启动",
                status="error",
                progress=None,
            )
            return {
                "status": "stopped",
                "status_text": last_status_text,
                "progress": last_progress_text,
                "elapsed": last_elapsed,
            }

        hud.update(
            agent,
            title="Yomori 日常已完成",
            thought=f"{last_status_text or '已完成'} · {last_progress_text} · 耗时 {last_elapsed}",
            next_action="",
            status="done",
            progress=100,
        )
        return {
            "status": "done",
            "status_text": last_status_text or "已完成",
            "progress": last_progress_text,
            "elapsed": last_elapsed,
        }


def find_rustdesk_mcp_pid(port: int = 59940) -> int | None:
    """Return the PID of RustDeskMCP.exe listening on loopback ``port``."""
    try:
        import psutil
    except ImportError:
        return None
    for proc in psutil.process_iter(["pid", "name"]):
        try:
            if (proc.info.get("name") or "").lower() != "rustdeskmcp.exe":
                continue
            for conn in proc.net_connections(kind="tcp"):
                if (
                    conn.status == psutil.CONN_LISTEN
                    and conn.laddr
                    and conn.laddr.port == port
                    and conn.laddr.ip in {"127.0.0.1", "::1"}
                ):
                    return int(proc.info["pid"])
        except (psutil.Error, OSError) as exc:
            LOGGER.debug("Skipping process while scanning RustDeskMCP: %s", exc)
            continue
    return None


def find_rustdesk_peer_window(pid: int, peer_id: str) -> tuple[int, str, bool] | None:
    """Find the RustDeskMCP remote desktop window for ``peer_id`` owned by ``pid``."""
    if os.name != "nt":
        return None
    user32 = ctypes.windll.user32
    user32.GetForegroundWindow.restype = wintypes.HWND
    foreground = int(user32.GetForegroundWindow() or 0)

    prefix = f"{peer_id}@"
    suffix = " - Remote Desktop - RustDeskMCP"
    matched: list[tuple[int, str, bool]] = []

    enum_proc_type = ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)

    def _callback(hwnd: int, _lparam: int) -> bool:
        owner = wintypes.DWORD()
        user32.GetWindowThreadProcessId(wintypes.HWND(hwnd), ctypes.byref(owner))
        if owner.value != pid:
            return True
        length = user32.GetWindowTextLengthW(wintypes.HWND(hwnd))
        if length <= 0:
            return True
        buf = ctypes.create_unicode_buffer(length + 1)
        user32.GetWindowTextW(wintypes.HWND(hwnd), buf, length + 1)
        title = buf.value
        if title.startswith(prefix) and title.endswith(suffix):
            matched.append((int(hwnd), title, int(hwnd) == foreground))
            return False
        return True

    user32.EnumWindows(enum_proc_type(_callback), 0)
    return matched[0] if matched else None


def resolve_okww_engine_dir(root: Path, explicit: Path | None = None) -> Path | None:
    candidates: list[Path] = []
    if explicit is not None:
        candidates.append(explicit)
    env_engine = os.environ.get("SAVEMYLIVER_OKWW_ENGINE", "").strip()
    if env_engine:
        candidates.append(Path(env_engine))
    candidates.extend(
        [
            root / "third_party" / "OKWW-DualPC-beta127" / "workshop-engine",
            root / "runs" / "services" / "okww-dualpc-beta127" / "installed" / "workshop-engine",
        ]
    )
    for candidate in candidates:
        if (candidate / "runtime" / "python.exe").is_file():
            return candidate.resolve()
    return None


def _parse_last_json_object(stdout_text: str) -> dict[str, Any]:
    for line in reversed(stdout_text.splitlines()):
        stripped = line.strip()
        if stripped.startswith("{") and stripped.endswith("}"):
            try:
                parsed = json.loads(stripped)
                if isinstance(parsed, dict):
                    return parsed
            except json.JSONDecodeError:
                continue
    return {}


def run_ww_daily(
    plan: DailyPlan,
    hud: HudReporter,
    *,
    root: Path = ROOT,
    ww_mode: str = "observe",
    dry_run: bool = False,
    engine_dir: Path | None = None,
    wait_seconds: float = 180.0,
    post_yomori_grace: float = 15.0,
    poll_interval: float = 4.0,
    yomori_done_event: threading.Event | None = None,
    pid_finder: Callable[[int], int | None] = find_rustdesk_mcp_pid,
    window_finder: Callable[[int, str], tuple[int, str, bool] | None] = find_rustdesk_peer_window,
    tools_lister: Callable[[str], set[str]] | None = None,
    subprocess_runner: Callable[..., subprocess.CompletedProcess[str]] = subprocess.run,
    sleep_fn: Callable[[float], None] = time.sleep,
    monotonic_fn: Callable[[], float] = time.monotonic,
) -> dict[str, Any]:
    """Wait for supervised RustDeskMCP remote connection and run OKWW daily."""
    if not plan.ww_enabled or not plan.ww_peer_id or ww_mode == "off":
        return {"status": "skipped", "reason": "ww_disabled_or_off"}

    agent = "ww"
    parsed_url = urlparse(plan.rustdesk_url)
    port = parsed_url.port or 59940
    resolved_engine = resolve_okww_engine_dir(root, engine_dir)
    list_tools = tools_lister or (lambda u: list_mcp_tool_names(u, timeout=4.0))

    if dry_run:
        pid = pid_finder(port)
        win = window_finder(pid, plan.ww_peer_id) if pid else None
        tools = set()
        if pid:
            try:
                tools = list_tools(plan.rustdesk_url)
            except MCP_CALL_ERRORS as exc:
                LOGGER.debug("RustDeskMCP tools/list unavailable during dry-run: %s", exc)
                tools = set()
        return {
            "status": "dry_run",
            "ww_mode": ww_mode,
            "peer_id": plan.ww_peer_id,
            "rustdesk_port": port,
            "rustdesk_pid": pid,
            "desktop_input_ready": "desktop_input" in tools,
            "remote_window": win[1] if win else None,
            "remote_window_foreground": win[2] if win else None,
            "okww_engine": str(resolved_engine) if resolved_engine else None,
        }

    if resolved_engine is None:
        msg = "未找到 OKWW-DualPC beta.127 运行时（workshop-engine/runtime/python.exe）"
        hud.update(
            agent,
            title="鸣潮 · 缺少 OKWW 运行时",
            thought=msg,
            next_action="请按 adapters/okww-dualpc/README.md 准备 beta.127 运行包",
            status="error",
            progress=None,
        )
        return {"status": "error", "error": msg}

    # Wait until RustDeskMCP is listening and remote window is open in background.
    standalone_deadline = monotonic_fn() + max(5.0, wait_seconds)
    grace_deadline: float | None = None
    ready_pid: int | None = None
    ready_title = ""

    while True:
        pid = pid_finder(port)
        if pid is None:
            hud.update(
                agent,
                title="鸣潮 · 等待 RustDeskMCP",
                thought=f"等待本机 RustDeskMCP（端口 {port}）启动...",
                next_action="若本次不刷鸣潮可忽略，Yomori 完成后自动跳过",
                status="waiting",
                progress=5,
            )
        else:
            win = window_finder(pid, plan.ww_peer_id)
            if win is None:
                hud.update(
                    agent,
                    title="鸣潮 · 等待手动连接远端",
                    thought=f"请在 RustDeskMCP 中连接远端设备 {plan.ww_peer_id}（远端游戏保持在开放世界）",
                    next_action="连接后点击其他窗口让远程窗退到后台即自动继续",
                    status="waiting",
                    progress=10,
                )
            else:
                _hwnd, title, is_fg = win
                if is_fg:
                    hud.update(
                        agent,
                        title="鸣潮 · 请将远程窗切到后台",
                        thought="已检测到远端连接；请点击桌面或其他窗口，保持远程窗在后台运行",
                        next_action="远程窗离开前台后自动启动鸣潮日常",
                        status="waiting",
                        progress=15,
                    )
                else:
                    ready_pid = pid
                    ready_title = title
                    break

        now = monotonic_fn()
        if yomori_done_event is not None:
            if yomori_done_event.is_set():
                if grace_deadline is None:
                    grace_deadline = now + max(0.0, post_yomori_grace)
                if now >= grace_deadline:
                    hud.update(
                        agent,
                        title="鸣潮 · 未连接已跳过",
                        thought="本次未检测到后台远端连接，已跳过鸣潮每日",
                        next_action="",
                        status="idle",
                        progress=None,
                    )
                    return {"status": "skipped", "reason": "remote_not_connected"}
        elif now >= standalone_deadline:
            hud.update(
                agent,
                title="鸣潮 · 等待远端超时",
                thought="在设定时间内未检测到后台远端连接，已跳过鸣潮每日",
                next_action="",
                status="idle",
                progress=None,
            )
            return {"status": "skipped", "reason": "wait_timeout"}

        sleep_fn(poll_interval)

    assert ready_pid is not None
    # Verify desktop_input capability before launching OKWW execute mode.
    try:
        tools = list_tools(plan.rustdesk_url)
    except MCP_CALL_ERRORS as exc:
        msg = f"无法读取 RustDeskMCP 工具列表：{exc}"
        hud.update(
            agent,
            title="鸣潮 · MCP 检查失败",
            thought=msg,
            next_action="请确认 RustDeskMCP 处于正常监听状态",
            status="error",
            progress=None,
        )
        return {"status": "error", "error": msg}

    if ww_mode == "execute" and "desktop_input" not in tools:
        msg = "当前 RustDeskMCP 未公开 desktop_input，无法安全执行远端每日"
        hud.update(
            agent,
            title="鸣潮 · 客户端不支持后台输入",
            thought=msg,
            next_action="请切换至支持 desktop_input 的本机 RustDeskMCP 构建",
            status="error",
            progress=None,
        )
        return {"status": "error", "error": msg}

    runtime_python = resolved_engine / "runtime" / "python.exe"
    script_path = root / "tools" / "okww_rustdesk_combat.py"
    mode_flag = "--execute-daily" if ww_mode == "execute" else "--daily"
    cmd = [
        str(runtime_python),
        str(script_path),
        "--engine-dir",
        str(resolved_engine),
        "--mcp-pid",
        str(ready_pid),
        "--peer-id",
        plan.ww_peer_id,
        "--window-title",
        ready_title,
        mode_flag,
    ]
    env = os.environ.copy()
    existing_pp = env.get("PYTHONPATH", "").strip()
    prefix_pp = f"{root / 'src'}{os.pathsep}{root / 'tools'}"
    env["PYTHONPATH"] = f"{prefix_pp}{os.pathsep}{existing_pp}" if existing_pp else prefix_pp
    env["PYTHONUTF8"] = "1"

    hud.update(
        agent,
        title="鸣潮 · OKWW 日常执行中" if ww_mode == "execute" else "鸣潮 · 只读预检中",
        thought=(
            "正在后台执行鸣潮每日（期间请勿切换前台窗口或点击远程窗）"
            if ww_mode == "execute"
            else "正在通过 RustDeskMCP 只读核对鸣潮画面与每日入口"
        ),
        next_action="完成后请复核 daily-verification.png",
        status="running",
        progress=30,
    )

    run_kwargs: dict[str, Any] = {
        "cwd": str(root),
        "env": env,
        "capture_output": True,
        "text": True,
        "encoding": "utf-8",
        "errors": "replace",
        "timeout": 2100 if ww_mode == "execute" else 180,
    }
    if os.name == "nt":
        run_kwargs["creationflags"] = CREATE_NO_WINDOW

    try:
        completed = subprocess_runner(cmd, **run_kwargs)
    except subprocess.TimeoutExpired:
        msg = "OKWW 鸣潮每日执行超时"
        hud.update(
            agent,
            title="鸣潮 · 执行超时",
            thought=msg,
            next_action="请查看远端游戏画面确认当前状态",
            status="error",
            progress=None,
        )
        return {"status": "error", "error": msg}
    except (OSError, subprocess.SubprocessError) as exc:
        msg = f"拉起 OKWW 鸣潮脚本失败：{exc}"
        hud.update(
            agent,
            title="鸣潮 · 启动异常",
            thought=msg,
            next_action="请检查 OKWW-DualPC 运行时路径",
            status="error",
            progress=None,
        )
        return {"status": "error", "error": msg}

    report = _parse_last_json_object(completed.stdout or "")
    outcome = str(report.get("outcome", "")).strip()
    err_detail = str(report.get("error", "")).strip()
    phase = str(report.get("phase", "")).strip()
    attempts = report.get("input_attempts", 0)

    if completed.returncode == 0 and outcome != "stopped" and not err_detail:
        summary = (
            f"OKWW 每日已结束（输入 {attempts} 次），请目视复核 daily-verification.png"
            if ww_mode == "execute"
            else f"只读预检通过（outcome={outcome or 'ok'}）"
        )
        hud.update(
            agent,
            title="鸣潮 · 每日已完成" if ww_mode == "execute" else "鸣潮 · 只读预检完成",
            thought=summary,
            next_action="",
            status="done",
            progress=100,
        )
        return {"status": "done", "report": report}

    if not err_detail:
        stderr_tail = (completed.stderr or "").strip().splitlines()
        err_detail = stderr_tail[-1] if stderr_tail else f"exit code {completed.returncode}"
    friendly = f"{phase}: {err_detail}" if phase else err_detail
    hud.update(
        agent,
        title="鸣潮 · 每日异常中止",
        thought=friendly,
        next_action="确认游戏在开放世界且执行期间未切换前台窗口后可重试",
        status="error",
        progress=None,
    )
    return {
        "status": "error",
        "error": friendly,
        "returncode": completed.returncode,
        "report": report,
    }


def run_daily(
    *,
    root: Path = ROOT,
    hud_url: str = DEFAULT_HUD_URL,
    no_hud: bool = False,
    yomori_only: bool = False,
    ww_only: bool = False,
    ww_mode: str = "observe",
    dry_run: bool = False,
    engine_dir: Path | None = None,
    yomori_wait_seconds: float = 60.0,
    ww_wait_seconds: float = 180.0,
    poll_interval: float = 3.0,
) -> dict[str, Any]:
    plan = build_daily_plan(root)
    hud = HudReporter(hud_url, enabled=(not no_hud and not dry_run))

    # Give savemyliver-hud's launcher thread a brief beat to finish posting its
    # transient "启动器" card, then clear it so real game cards take focus.
    if not dry_run and hud.enabled:
        time.sleep(0.8)
        hud.clear("启动器")

    run_yomori = (not ww_only) and bool(plan.yomori_games)
    run_ww = (not yomori_only) and plan.ww_enabled and ww_mode != "off"

    results: dict[str, Any] = {
        "dry_run": dry_run,
        "plan": {
            "yomori_games": plan.yomori_games,
            "yomori_channels": plan.yomori_channels,
            "ww_enabled": plan.ww_enabled,
            "ww_mode": ww_mode,
        },
    }

    if not run_yomori and not run_ww:
        msg = "local/profile.yaml 中未启用任何已配置的日常游戏目标"
        hud.update(
            "daily",
            title="一键日常 · 未配置游戏",
            thought=msg,
            next_action="请先运行 uv run savemyliver setup 配置通道或设备",
            status="error",
            progress=None,
        )
        results["status"] = "error"
        results["error"] = msg
        return results

    if dry_run:
        if run_yomori:
            results["yomori"] = run_yomori_daily(plan, hud, dry_run=True, wait_seconds=5.0)
        if run_ww:
            results["ww"] = run_ww_daily(
                plan, hud, root=root, ww_mode=ww_mode, dry_run=True, engine_dir=engine_dir
            )
        results["status"] = "dry_run"
        return results

    yomori_done = threading.Event()
    ww_box: dict[str, Any] = {}
    ww_thread: threading.Thread | None = None

    if run_ww:
        def _ww_worker() -> None:
            ww_box["result"] = run_ww_daily(
                plan,
                hud,
                root=root,
                ww_mode=ww_mode,
                dry_run=False,
                engine_dir=engine_dir,
                wait_seconds=ww_wait_seconds,
                poll_interval=max(2.0, poll_interval),
                yomori_done_event=yomori_done if run_yomori else None,
            )

        ww_thread = threading.Thread(target=_ww_worker, name="ww-daily", daemon=False)
        ww_thread.start()

    if run_yomori:
        try:
            results["yomori"] = run_yomori_daily(
                plan,
                hud,
                dry_run=False,
                wait_seconds=yomori_wait_seconds,
                poll_interval=poll_interval,
            )
        finally:
            yomori_done.set()

    if ww_thread is not None:
        ww_thread.join()
        results["ww"] = ww_box.get("result", {"status": "error", "error": "ww worker exited without result"})

    statuses = [
        branch.get("status")
        for key in ("yomori", "ww")
        if isinstance((branch := results.get(key)), dict)
    ]
    results["status"] = "error" if any(s in {"error", "stopped"} for s in statuses) else "done"
    return results


def parse_args(argv: list[str] | None = None) -> argparse.Namespace:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path, default=ROOT, help="SaveMyLiver repository root")
    parser.add_argument("--hud-url", default=DEFAULT_HUD_URL, help="Loopback savemyliver-hud MCP URL")
    parser.add_argument("--no-hud", action="store_true", help="Disable HUD status updates")
    parser.add_argument("--yomori-only", action="store_true", help="Only run Yomori daily queue")
    parser.add_argument("--ww-only", action="store_true", help="Only run Wuthering Waves branch")
    parser.add_argument(
        "--ww-mode",
        choices=("observe", "execute", "off"),
        default="observe",
        help="How to run the Wuthering Waves branch once remote desktop is ready (default: observe)",
    )
    parser.add_argument("--okww-engine", type=Path, default=None, help="Override OKWW-DualPC workshop-engine directory")
    parser.add_argument("--yomori-wait-seconds", type=float, default=60.0, help="Seconds to wait for Yomori MCP")
    parser.add_argument("--ww-wait-seconds", type=float, default=180.0, help="Seconds to wait for RustDeskMCP when running WW alone")
    parser.add_argument("--poll-interval", type=float, default=3.0, help="Polling interval in seconds")
    parser.add_argument("--dry-run", action="store_true", help="Inspect readiness without starting tasks")
    return parser.parse_args(argv)


def main(argv: list[str] | None = None) -> int:
    args = parse_args(argv)
    if args.yomori_only and args.ww_only:
        print(json.dumps({"status": "error", "error": "--yomori-only and --ww-only cannot be combined"}, ensure_ascii=False))
        return 2

    lock = SingleInstanceLock()
    if not args.dry_run and not lock.acquire():
        # Another daily runner is already active; clear transient launcher card so live cards remain visible.
        if not args.no_hud:
            HudReporter(args.hud_url, enabled=True).clear("启动器")
        print(json.dumps({"status": "already_running"}, ensure_ascii=False))
        return 0

    try:
        result = run_daily(
            root=args.root.resolve(),
            hud_url=args.hud_url,
            no_hud=args.no_hud,
            yomori_only=args.yomori_only,
            ww_only=args.ww_only,
            ww_mode=args.ww_mode,
            dry_run=args.dry_run,
            engine_dir=args.okww_engine,
            yomori_wait_seconds=args.yomori_wait_seconds,
            ww_wait_seconds=args.ww_wait_seconds,
            poll_interval=args.poll_interval,
        )
        print(json.dumps(result, ensure_ascii=False, indent=2))
        return 0 if result.get("status") in {"done", "dry_run"} else 1
    finally:
        lock.release()


if __name__ == "__main__":
    raise SystemExit(main())
