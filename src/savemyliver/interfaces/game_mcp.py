"""Unified SaveMyLiver MCP interface: observe, act, fast graph/skill execution, templates, and memory."""

from __future__ import annotations

import argparse
import asyncio
import base64
import contextlib
import io
import json
import math
import subprocess
import time
import uuid
from pathlib import Path
from typing import Any

from mcp.server.fastmcp import Context, FastMCP
from mcp.types import ImageContent, TextContent

from savemyliver.backends.script_mcp import (
    format_script_mcp_error,
    inspect_and_call_script_tool,
    list_script_tools,
)
from savemyliver.backends.yomori import conditional_queue
from savemyliver.backends.yomori.observe import (
    DEFAULT_YOMORI_MCP_URL,
    call_mcp,
    extract_structured,
    manage_tasks,
    observe_channel,
    stop_control,
)
from savemyliver.backends.yomori.region import RegionFrame, observe_pixels, verify_channel_identity
from savemyliver.catalog.discovery import discover_events
from savemyliver.catalog.distribution import runtime_pack_lease
from savemyliver.catalog.layout import pack_for_event, resolve_root
from savemyliver.catalog.profile import (
    channel_name,
    configured_targets_summary,
    resolve_game_channel_id,
    resolve_game_target,
    resolve_launch_tasks,
    resolve_script_mcp,
    resolve_yomori_url,
    validate_launch_task_name,
)
from savemyliver.execution.frame_session import FrameSession, ObservedFrame
from savemyliver.execution.live_guard import binding, check_preview
from savemyliver.execution.window_lease import WindowLease, window_lock_dir
from savemyliver.knowledge.evidence import EvidenceStore, atomic_write, identifier
from savemyliver.knowledge.preview import (
    DEFAULT_PREVIEW_JPEG_QUALITY,
    decode_frame,
    encode_model_preview,
    frame_to_pil,
    thumbnail,
)
from savemyliver.knowledge.reflections import (
    record_reflection,
    retrieve_reflections,
    validate_reflection_write,
)
from savemyliver.knowledge.storage import safe_path
from savemyliver.knowledge.ui_templates import (
    compute_frame_diff,
    crop,
    find_template,
    mask_uid,
    save_candidate,
)
from savemyliver.orchestration import daily_guidance, journey, routines
from savemyliver.orchestration.event_context import MAX_GAME_INDEX_BYTES as MAX_GAME_INDEX_BYTES
from savemyliver.orchestration.event_context import event_details, inspect_event
from savemyliver.orchestration.live_events import TaskStopped, run_live
from savemyliver.orchestration.onboarding import controller_issue, onboard
from savemyliver.orchestration.task_status import (
    TaskRun,
    get_task,
    request_stop,
    scan_tasks,
)

VALID_MOUSE_BUTTONS = frozenset({"left", "right", "middle"})
DEFAULT_FRAME_TTL_SECONDS = 15.0
YOMORI_START_HANDOFF_TIMEOUT_SECONDS = 2.0
YOMORI_START_HANDOFF_POLL_SECONDS = 0.05
NO_EFFECT_ADVISORY_THRESHOLD = 2
MANUAL_ACT_ADVISORY_THRESHOLD = 8
MANUAL_ACT_ADVISORY_INTERVAL = 4
FULL_FRAME_ADVISORY_THRESHOLD = 4
FULL_FRAME_ADVISORY_INTERVAL = 3
HANDOFF_REFLECTIONS_MAX_CHARS = 2400


def _check_point(x: int | None, y: int | None, size: tuple[int, int], label: str = "point") -> tuple[int, int]:
    if type(x) is not int or type(y) is not int:
        raise ValueError(f"{label} requires integer x and y")
    if not (0 <= x < size[0] and 0 <= y < size[1]):
        raise ValueError(f"{label} ({x}, {y}) is outside {size[0]}x{size[1]}")
    return x, y


def _run_scheduled_task(task_name: str) -> dict[str, Any]:
    """Trigger a pre-registered interactive Windows Scheduled Task by name (no shell, no arbitrary paths)."""
    safe_name = validate_launch_task_name(task_name)
    if not safe_name:
        raise ValueError("scheduled task name must be non-empty")
    proc = subprocess.run(
        ["schtasks.exe", "/Run", "/TN", safe_name],
        capture_output=True,
        text=True,
        check=False,
        timeout=15,
    )
    return {
        "task_name": safe_name,
        "returncode": proc.returncode,
        "stdout": (proc.stdout or "").strip(),
        "stderr": (proc.stderr or "").strip(),
    }


def create_server(
    root: Path,
    *,
    yomori_url: str = DEFAULT_YOMORI_MCP_URL,
    frame_ttl_seconds: float = DEFAULT_FRAME_TTL_SECONDS,
    preview_jpeg_quality: int = DEFAULT_PREVIEW_JPEG_QUALITY,
) -> FastMCP:
    if type(preview_jpeg_quality) is not int or not (60 <= preview_jpeg_quality <= 98):
        raise ValueError("preview_jpeg_quality must be an integer in [60, 98]")
    server = FastMCP("savemyliver")
    session = FrameSession()
    daily_tasks_lock = asyncio.Lock()
    session_stats_by_window: dict[str, dict[str, int]] = {}

    def _stats_for(window_id: str) -> dict[str, int]:
        stats = session_stats_by_window.get(window_id)
        if stats is None:
            stats = {"manual_acts": 0, "no_effect_streak": 0, "full_frame_observes": 0}
            session_stats_by_window[window_id] = stats
        return stats

    def _reset_exploration_stats(window_id: str | None = None, *, reset_no_effect: bool = True) -> None:
        if window_id is None:
            if reset_no_effect:
                session_stats_by_window.clear()
            else:
                for stats in session_stats_by_window.values():
                    stats["manual_acts"] = 0
                    stats["full_frame_observes"] = 0
            return
        stats = session_stats_by_window.get(window_id)
        if stats is None:
            return
        stats["manual_acts"] = 0
        stats["full_frame_observes"] = 0
        if reset_no_effect:
            stats["no_effect_streak"] = 0

    async def _capture_live(target_id: str, xywh: list[int] | None) -> tuple[Any, bytes, dict[str, Any], tuple[int, int, int, int], tuple[int, int], str]:
        if xywh is not None and (len(xywh) != 4 or any(type(n) is not int for n in xywh)):
            raise ValueError("xywh must contain four integers")

        if xywh is not None:
            region_frame, preview_png, meta = await asyncio.to_thread(
                observe_pixels, target_id, xywh, url=yomori_url,
            )
            resolved = str(meta.get("channelId") or target_id or "default")
            source = {"backend": "yomori", "channel_id": resolved, "channel_name": meta.get("channelName"), "captured_at": meta.get("capturedAt"), "frame_seq": meta.get("frameSeq")}
            source.update(binding(meta))
            return region_frame, preview_png, source, tuple(xywh), region_frame.size, f"yomori:{resolved}"

        raw, meta = await asyncio.to_thread(observe_channel, target_id, url=yomori_url)
        verify_channel_identity(target_id, meta)
        rgb = await asyncio.to_thread(decode_frame, raw, meta)
        full_size = rgb.size
        resolved = str(meta.get("channelId") or target_id or "default")
        source = {"backend": "yomori", "channel_id": resolved, "channel_name": meta.get("channelName"), "captured_at": meta.get("capturedAt"), "frame_seq": meta.get("frameSeq")}
        source.update(binding(meta))
        return rgb, raw, source, (0, 0, full_size[0], full_size[1]), full_size, f"yomori:{resolved}"

    async def _dispatch_backend_action(
        target_id: str,
        full_size: tuple[int, int],
        act: str,
        *,
        x: int | None = None,
        y: int | None = None,
        end_x: int | None = None,
        end_y: int | None = None,
        delta: int | None = None,
        key: str = "",
        button: str = "left",
        hold_ms: int = 0,
        before_input=None,
    ) -> dict[str, Any]:
        btn = button.strip().lower()
        if act in {"click", "double_click", "drag"} and btn not in VALID_MOUSE_BUTTONS:
            raise ValueError(f"unsupported mouse button: {button!r} (choose left, right, or middle)")
        params: dict[str, Any] = {"hold_ms": hold_ms or None}
        if act in {"click", "double_click", "drag"}:
            params["button"] = btn
        if act in {"click", "double_click", "wheel"}:
            px, py = _check_point(x, y, full_size)
            params.update(x=px, y=py)
        elif act == "drag":
            px, py = _check_point(x, y, full_size, "start")
            ex, ey = _check_point(end_x, end_y, full_size, "end")
            params.update(x=px, y=py, end_x=ex, end_y=ey)
        if act == "wheel":
            if type(delta) is not int or delta == 0 or abs(delta) > 24:
                raise ValueError("wheel delta must be a nonzero integer in [-24, 24]")
            params["delta"] = delta
        if act == "key":
            if not key.strip():
                raise ValueError("key name is required (e.g. 'Esc', 'Enter', 'F8')")
            params["key"] = key.strip()
        def send():
            if before_input is not None:
                before_input()
            return extract_structured(
                call_mcp(
                    "yomori_input",
                    {"channel": target_id, "action": act, **{k: v for k, v in params.items() if v is not None}},
                    url=yomori_url,
                )
            )

        return await session.dispatch(send)

    async def _probe_yomori(timeout: float = 3.0) -> dict[str, Any]:
        if not yomori_url.strip():
            return {"online": False, "status": "not_enabled", "error": "yomori endpoint not configured"}
        budget = float(timeout)
        if budget <= 0.0:
            return {"online": False, "error": "yomori probe skipped (no budget remaining)"}
        sock_timeout = max(0.01, budget)
        try:
            yomori = await asyncio.wait_for(
                asyncio.to_thread(
                    lambda: extract_structured(call_mcp("yomori_status", {}, url=yomori_url, timeout=sock_timeout))
                ),
                timeout=budget,
            )
            return {"online": True, **yomori}
        except TimeoutError:
            return {"online": False, "timed_out": True, "error": f"yomori probe timed out after {budget:.2f}s"}
        except Exception as exc:  # noqa: BLE001
            return {"online": False, "error": str(exc)}

    def _fetch_yomori_status_sync() -> dict[str, Any]:
        if not yomori_url.strip():
            return {}
        try:
            res = extract_structured(call_mcp("yomori_status", {}, url=yomori_url, timeout=3.0))
            return res if isinstance(res, dict) else {"invalid_controller_response": True}
        except Exception:  # noqa: BLE001
            return {}

    def _match_yomori_channel_id(ident: str, status: dict[str, Any]) -> tuple[str, bool]:
        cleaned = ident.strip()
        if not cleaned:
            return "", False
        channels = status.get("channels") if isinstance(status, dict) else None
        if not isinstance(channels, list):
            return cleaned, False
        needle = cleaned.casefold()
        matched = next(
            (
                item for item in channels
                if isinstance(item, dict)
                and needle in {
                    str(item.get("id", "")).strip().casefold(),
                    str(item.get("channelId", "")).strip().casefold(),
                    str(item.get("name", "")).strip().casefold(),
                    str(item.get("channelName", "")).strip().casefold(),
                    str(item.get("user", "")).strip().casefold(),
                    str(item.get("channelUser", "")).strip().casefold(),
                }
            ),
            None,
        )
        canonical = (matched.get("id") or matched.get("channelId")) if matched is not None else None
        if canonical and str(canonical).strip():
            return str(canonical).strip(), True
        return cleaned, False

    async def _resolve_yomori_channel_id(ident: str) -> tuple[str, bool]:
        """Resolve a Yomori alias/user/id to (canonical_id, resolved) via yomori_status."""
        cleaned = ident.strip()
        if not cleaned or not yomori_url.strip():
            return cleaned, False
        status = await asyncio.to_thread(_fetch_yomori_status_sync)
        return _match_yomori_channel_id(cleaned, status)

    handoff_marker_path = window_lock_dir(root) / "yomori_queue_handoff.json"
    queue_epoch_path = window_lock_dir(root) / "yomori_queue_epoch.json"

    def _read_yomori_queue_epoch() -> int:
        if not queue_epoch_path.exists():
            return 0
        try:
            raw = json.loads(queue_epoch_path.read_text(encoding="utf-8"))
            val = raw.get("epoch", 0) if isinstance(raw, dict) else 0
            return val if type(val) is int and val >= 0 else -1
        except (OSError, ValueError, TypeError):
            return -1

    def _bump_yomori_queue_epoch(expected=None) -> int:
        # Serialize generation changes only; never hold this lock across controller I/O.
        for _attempt in range(50):
            lease = WindowLease(window_lock_dir(root), "yomori:epoch")
            try:
                lease.__enter__()
            except RuntimeError:
                time.sleep(0.002)
                continue
            try:
                cur = _read_yomori_queue_epoch()
                if expected is not None and cur != expected:
                    raise ValueError("stop raced the launch; review a fresh plan")
                nxt = cur + 1 if cur >= 0 else int(time.time() * 1000)
                atomic_write(queue_epoch_path, json.dumps({"epoch": nxt}).encode("utf-8"))
                return nxt
            finally:
                lease.__exit__(None, None, None)
        raise OSError("queue epoch unavailable")

    def _clear_yomori_start_handoff() -> None:
        handoff_marker_path.unlink(missing_ok=True)

    def _write_yomori_start_handoff(operation_id: str, controller_id: str) -> None:
        atomic_write(handoff_marker_path, json.dumps({
            "operation_id": operation_id, "controller_id": controller_id,
            "endpoint": routines.fingerprint(yomori_url),
        }).encode())

    def _check_yomori_start_handoff_pending(caller: str) -> None:
        if not handoff_marker_path.exists():
            return
        try:
            raw = json.loads(handoff_marker_path.read_text(encoding="utf-8"))
            if not isinstance(raw, dict):
                raise ValueError("invalid handoff marker")
            operation_pending = "operation_id" in raw
            if not operation_pending and ("pending_until" not in raw or not math.isfinite(float(raw["pending_until"]))):
                raise ValueError("missing or invalid handoff identity")
            pending_until = float(raw.get("pending_until", 0.0))
        except (OSError, ValueError, TypeError):
            raise RuntimeError(
                f"cannot verify Yomori daily task queue start handoff before {caller}; "
                "call daily_tasks(action='stop') to reset"
            ) from None
        if operation_pending or pending_until > time.time():
            raise RuntimeError(
                f"Yomori daily task queue start handoff is still pending; "
                f"query the original daily_report or confirm stopped via daily_tasks(action='stop') before {caller}"
            )
        _clear_yomori_start_handoff()

    def _snapshot_yomori_queue_state_sync() -> tuple[int, bool]:
        """Snapshot cross-process queue epoch and whether Yomori's queue was confirmed idle at capture."""
        if not yomori_url.strip():
            return 0, True
        epoch = _read_yomori_queue_epoch()
        if epoch < 0:
            return epoch, False
        try:
            status = extract_structured(call_mcp("yomori_status", {}, url=yomori_url, timeout=1.0))
        except Exception:  # noqa: BLE001
            return epoch, False
        q = status.get("queue") if isinstance(status, dict) else None
        running = q.get("isRunning") if isinstance(q, dict) else None
        if running is True:
            return epoch, False
        if running is not False:
            return epoch, False
        try:
            _check_yomori_start_handoff_pending("game_observe")
        except RuntimeError:
            return epoch, False
        return epoch, True

    def _assert_yomori_queue_idle_sync(caller: str) -> None:
        """Fail closed unless yomori_status explicitly reports queue.isRunning == False and no start handoff is pending."""
        if not yomori_url.strip():
            return
        try:
            status = extract_structured(call_mcp("yomori_status", {}, url=yomori_url, timeout=3.0))
        except Exception as exc:  # noqa: BLE001
            raise RuntimeError(
                f"cannot confirm Yomori daily task queue is idle before {caller}: yomori_status unavailable ({exc})"
            ) from exc
        queue_info = status.get("queue") if isinstance(status, dict) else None
        running = queue_info.get("isRunning") if isinstance(queue_info, dict) else None
        if running is True:
            _bump_yomori_queue_epoch()
            cur_task = str(queue_info.get("currentTask") or queue_info.get("statusText") or "active")
            raise RuntimeError(
                f"Yomori daily task queue is currently running ({cur_task}); "
                f"stop it via daily_tasks(action='stop') or wait for idle before {caller}"
            )
        if running is not False:
            raise RuntimeError(
                f"cannot confirm Yomori daily task queue is idle before {caller}: "
                "yomori_status did not report boolean queue.isRunning"
            )
        _check_yomori_start_handoff_pending(caller)

    async def _assert_yomori_queue_idle(caller: str) -> None:
        """Verify Yomori's background daily queue is explicitly idle while holding the canonical WindowLease."""
        if not yomori_url.strip():
            return
        await asyncio.to_thread(_assert_yomori_queue_idle_sync, caller)

    @server.tool()
    async def game_targets() -> dict[str, Any]:
        """List Yomori channels, local game mappings and script MCP readiness."""
        tasks = resolve_launch_tasks(root)
        yomori_status = await _probe_yomori()
        yomori_status["launch_task_configured"] = bool(tasks["yomori"])
        configured = configured_targets_summary(root)

        async def _probe_one_script_mcp(gid: str, info: dict[str, Any]) -> tuple[str, dict[str, Any]]:
            url = str(info.get("script_mcp_url", "")).strip()
            allow_raw = bool(info.get("script_mcp_allow_raw_input", False))
            if not url:
                return gid, {"configured": False, "online": False}
            try:
                res = await list_script_tools(url, allow_raw_input=allow_raw, timeout=2.0)
                return gid, {
                    "configured": True,
                    "online": True,
                    "endpoint": url,
                    "tool_count": len(res["tools"]),
                    "filtered_count": len(res["filtered_tools"]),
                }
            except Exception as exc:  # noqa: BLE001
                return gid, {
                    "configured": True,
                    "online": False,
                    "endpoint": url,
                    "error": format_script_mcp_error(exc),
                }

        probe_pairs = await asyncio.gather(
            *(_probe_one_script_mcp(gid, info) for gid, info in configured.items())
        )
        script_mcps = dict(probe_pairs)
        return {
            "yomori": yomori_status,
            "configured_targets": configured,
            "script_mcps": script_mcps,
        }

    @server.tool()
    async def game_launch(carrier: str = "yomori", wait_seconds: float = 15.0) -> dict[str, Any]:
        """Launch Yomori via a configured local scheduled task, with a bounded readiness wait."""
        kind = carrier.strip().lower()
        if kind not in {"yomori", "all"}:
            raise ValueError("carrier must be 'yomori' or 'all'")
        if isinstance(wait_seconds, bool) or not (0.0 <= float(wait_seconds) <= 60.0):
            raise ValueError("wait_seconds must be between 0 and 60")

        tasks = resolve_launch_tasks(root)

        async def _launch_one(name: str) -> dict[str, Any]:
            probe_fn = _probe_yomori
            current = await probe_fn()
            if current.get("online"):
                return {"carrier": name, "status": "already_online", "online": True}

            task_name = tasks.get(name, "")
            if not task_name:
                flag = "--yomori-launch-task"
                return {
                    "carrier": name,
                    "status": "not_configured",
                    "online": False,
                    "hint": f"Register an interactive Windows Scheduled Task and configure {flag} in local/profile.yaml.",
                }

            try:
                run_res = await asyncio.to_thread(_run_scheduled_task, task_name)
            except Exception as exc:  # noqa: BLE001
                return {"carrier": name, "status": "launch_failed", "online": False, "task_name": task_name, "error": str(exc)}

            if run_res["returncode"] != 0:
                return {
                    "carrier": name,
                    "status": "launch_failed",
                    "online": False,
                    "task_name": task_name,
                    "returncode": run_res["returncode"],
                    "stderr": run_res["stderr"],
                }

            budget = float(wait_seconds)
            started = time.monotonic()
            deadline = started + budget
            last_probe: dict[str, Any] = {"online": False, "error": "readiness wait skipped (wait_seconds=0)"}

            if budget > 0.0:
                while True:
                    remaining = min(budget, deadline - time.monotonic())
                    if remaining < 0.01:
                        break
                    probe_budget = min(3.0, remaining)
                    last_probe = await probe_fn(timeout=probe_budget)
                    if last_probe.get("online"):
                        if time.monotonic() <= deadline:
                            return {
                                "carrier": name,
                                "status": "started",
                                "online": True,
                                "task_name": task_name,
                                "elapsed_seconds": round(time.monotonic() - started, 2),
                            }
                        last_probe = {"online": False, "error": "probe finished after wait_seconds deadline"}
                        break
                    if last_probe.get("timed_out") and probe_budget == remaining:
                        break
                    remaining = min(budget, deadline - time.monotonic())
                    if remaining < 0.01:
                        break
                    await asyncio.sleep(min(0.5, remaining))

            return {
                "carrier": name,
                "status": "launched_not_ready",
                "online": False,
                "task_name": task_name,
                "elapsed_seconds": round(time.monotonic() - started, 2),
                "last_error": last_probe.get("error", ""),
            }

        result = await _launch_one("yomori")
        return {"carriers": {"yomori": result}} if kind == "all" else result

    @server.tool()
    async def game_observe(
        target: str = "",
        evidence_ref: str = "",
        xywh: list[int] | None = None,
        lossless: bool = False,
        max_side: int | None = None,
    ):
        """Observe a Yomori channel or evidence_ref. max_side returns a read-only thumbnail without frame_id.

        Full-frame previews sent to the model default to native-resolution high-quality 4:4:4 JPEG
        while keeping the exact lossless RGB frame in memory for template extraction; pass
        ``lossless=True`` or an ``xywh`` ROI for lossless PNG.
        """
        if bool(target.strip()) == bool(evidence_ref.strip()):
            raise ValueError("choose exactly one target or evidence_ref")
        if max_side is not None and (not 1 <= max_side <= 2048 or xywh is not None or lossless):
            raise ValueError("max_side requires 1..2048 without xywh or lossless")
        generation = session.invalidate()
        if evidence_ref.strip():
            ref = evidence_ref.strip()
            record, image, _ = await asyncio.to_thread(EvidenceStore(root).frame, ref)
            full_size = image.size
            box = tuple(xywh) if xywh is not None else (0, 0, full_size[0], full_size[1])
            patch = crop(image, xywh) if xywh is not None else image
            buf = io.BytesIO()
            patch.save(buf, format="PNG")
            preview_png = buf.getvalue()
            obs_image: Any = RegionFrame(patch, (box[0], box[1]), full_size) if xywh is not None else image
            obs = ObservedFrame(
                image=obs_image,
                source={"backend": "evidence", "evidence_ref": ref, "context": record["context"]},
                preview_xywh=box,
                full_size=full_size,
                captured_monotonic=time.monotonic(),
                backend="evidence",
                target_id=ref,
                window_id=f"evidence:{ref}",
                requested_xywh=list(xywh) if xywh is not None else None,
            )
            preview_obj: Any = patch
        else:
            ident = channel_name(target)
            q_epoch_before = _read_yomori_queue_epoch()
            img_obj, preview_png, source, box, full_size, win_id = await _capture_live(ident, xywh)
            q_epoch_after, q_idle = await asyncio.to_thread(_snapshot_yomori_queue_state_sync)
            q_idle = q_idle and (q_epoch_before >= 0) and (q_epoch_before == q_epoch_after)
            obs = ObservedFrame(
                image=img_obj,
                source=source,
                preview_xywh=box,
                full_size=full_size,
                captured_monotonic=time.monotonic(),
                backend="yomori",
                target_id=source.get("channel_id", ident),
                window_id=win_id,
                requested_xywh=list(xywh) if xywh is not None else None,
                yomori_queue_epoch=q_epoch_after,
                yomori_queue_idle_at_capture=q_idle,
            )
            preview_obj = img_obj

        if max_side is not None:
            data, mime, size = await asyncio.to_thread(thumbnail, preview_obj, max_side, preview_jpeg_quality)
            session.check_current(generation)
            receipt = {"action_authorized": False, "frame_size": list(full_size), "preview_size": list(size),
                       "window_id": obs.window_id, "source": obs.source, "preview_bytes": len(data), "preview_mime": mime}
            return [TextContent(type="text", text=json.dumps(receipt, ensure_ascii=False)),
                    ImageContent(type="image", mimeType=mime, data=base64.b64encode(data).decode("ascii"))]
        preview_bytes, preview_mime = await asyncio.to_thread(
            encode_model_preview,
            preview_obj,
            preview_png,
            is_roi=xywh is not None,
            lossless=lossless,
            jpeg_quality=preview_jpeg_quality,
        )
        _, receipt = session.publish(generation, obs, preview_bytes, preview_mime)
        if not evidence_ref.strip():
            stats = _stats_for(obs.window_id)
            if xywh is None:
                stats["full_frame_observes"] += 1
                count = stats["full_frame_observes"]
                if count >= FULL_FRAME_ADVISORY_THRESHOLD and (
                    (count - FULL_FRAME_ADVISORY_THRESHOLD) % FULL_FRAME_ADVISORY_INTERVAL == 0
                ):
                    receipt["advisory"] = [
                        "Multiple consecutive full-frame captures; pass xywh ROI when inspecting local buttons or panels to keep context compact."
                    ]
            else:
                stats["full_frame_observes"] = 0
        return [
            TextContent(type="text", text=json.dumps(receipt, ensure_ascii=False)),
            ImageContent(type="image", mimeType=preview_mime, data=base64.b64encode(preview_bytes).decode("ascii")),
        ]

    @server.tool()
    async def game_act(
        frame_id: str,
        action: str,
        x: int | None = None,
        y: int | None = None,
        end_x: int | None = None,
        end_y: int | None = None,
        delta: int | None = None,
        key: str = "",
        button: str = "left",
        hold_ms: int = 0,
        observe_after_ms: int = 300,
    ):
        """Execute one guarded input bound to the latest live frame_id, then re-observe by default."""
        obs = session.frames.pop(frame_id, None)
        generation = session.generation
        epoch = session.stop_epoch
        if obs is None:
            raise ValueError("unknown or already-consumed frame_id; call game_observe first")
        if obs.backend == "evidence":
            raise ValueError("archived evidence cannot authorize live input")
        if time.monotonic() - obs.captured_monotonic > frame_ttl_seconds:
            raise ValueError("observation expired; call game_observe again before acting")

        act = action.strip().lower()
        if act not in {"click", "double_click", "drag", "wheel", "key"}:
            raise ValueError(f"unsupported action: {action}")
        if hold_ms < 0 or hold_ms > 6000:
            raise ValueError("hold_ms must be between 0 and 6000")

        if obs.requested_xywh is not None:
            check_preview(obs.preview_xywh, act, x, y, end_x, end_y)
        with WindowLease(window_lock_dir(root), obs.window_id):
            if yomori_url.strip():
                await _assert_yomori_queue_idle("game_act")
                if not obs.yomori_queue_idle_at_capture:
                    raise ValueError(
                        "observation was captured while Yomori daily task queue was active or unverified; "
                        "call game_observe again before acting"
                    )
                cur_epoch = _read_yomori_queue_epoch()
                if cur_epoch < 0 or cur_epoch != obs.yomori_queue_epoch:
                    raise ValueError(
                        "observation invalidated by a Yomori daily queue cycle; call game_observe again before acting"
                    )
            if "binding_digest" in obs.source:
                _, _, latest, _, size, window = await _capture_live(obs.target_id, obs.requested_xywh)
                if (window != obs.window_id or size != obs.full_size
                        or latest.get("binding_digest") != obs.source["binding_digest"]):
                    raise RuntimeError("window or connection changed; observe again")
                if yomori_url.strip():
                    # A fresh capture can block while an external queue starts.
                    # Its status is not necessarily reflected in our local epoch.
                    await _assert_yomori_queue_idle("game_act")
                    if _read_yomori_queue_epoch() != obs.yomori_queue_epoch:
                        raise ValueError("queue changed; observe again")
            session.check_current(generation)
            if time.monotonic() - obs.captured_monotonic > frame_ttl_seconds:
                raise ValueError("observation expired; call game_observe again before acting")
            dispatch = await _dispatch_backend_action(
                obs.target_id, obs.full_size, act,
                x=x, y=y, end_x=end_x, end_y=end_y, delta=delta, key=key, button=button, hold_ms=hold_ms,
                before_input=lambda: session.check_stop(epoch),
            )

        session.check_stop(epoch)
        generation = session.generation
        stats = _stats_for(obs.window_id)
        stats["manual_acts"] += 1
        stats["full_frame_observes"] = 0
        advisories: list[str] = []
        manual_count = stats["manual_acts"]
        if manual_count >= MANUAL_ACT_ADVISORY_THRESHOLD and (
            (manual_count - MANUAL_ACT_ADVISORY_THRESHOLD) % MANUAL_ACT_ADVISORY_INTERVAL == 0
        ):
            advisories.append(
                "High manual step count without crystallizing templates/graph; save static anchors with "
                "template_save(..., in_pack=True, verify_static_ms=350) and move repeated steps into graph.yaml + event_run."
            )

        summary: dict[str, Any] = {
            "window_id": obs.window_id,
            "consumed_frame_id": frame_id,
            "action": act,
            "dispatch": dispatch,
            "game_response_verified": False,
        }
        if observe_after_ms <= 0:
            stats["no_effect_streak"] = 0
            if advisories:
                summary["advisory"] = advisories
            return [TextContent(type="text", text=json.dumps(summary, ensure_ascii=False))]

        await asyncio.sleep(min(observe_after_ms, 3000) / 1000)
        q_epoch_before = _read_yomori_queue_epoch()
        img_obj, after_png, source, box, full_size, win_id = await _capture_live(obs.target_id, obs.requested_xywh)
        q_epoch_after, q_idle = await asyncio.to_thread(_snapshot_yomori_queue_state_sync)
        q_idle = q_idle and (q_epoch_before >= 0) and (q_epoch_before == q_epoch_after)
        if (win_id != obs.window_id or full_size != obs.full_size
                or source.get("binding_digest") != obs.source.get("binding_digest")):
            raise RuntimeError("window identity or resolution changed after input; observe again")
        after_obs = ObservedFrame(
            image=img_obj,
            source=source,
            preview_xywh=box,
            full_size=full_size,
            captured_monotonic=time.monotonic(),
            backend=obs.backend,
            target_id=obs.target_id,
            window_id=win_id,
            requested_xywh=obs.requested_xywh,
            yomori_queue_epoch=q_epoch_after,
            yomori_queue_idle_at_capture=q_idle,
        )
        focus_points: list[tuple[int, int]] | None = None
        if act in {"click", "double_click", "wheel"} and x is not None and y is not None:
            focus_points = [(x, y)]
        elif act == "drag" and x is not None and y is not None and end_x is not None and end_y is not None:
            focus_points = [(x, y), (end_x, end_y)]
        frame_diff = await asyncio.to_thread(
            compute_frame_diff,
            obs.image,
            after_obs.image,
            before_xywh=obs.preview_xywh,
            after_xywh=after_obs.preview_xywh,
            focus_points=focus_points,
        )
        summary["frame_diff"] = frame_diff
        after_stats = _stats_for(win_id)
        if frame_diff.get("comparable") and frame_diff.get("likely_no_effect"):
            after_stats["no_effect_streak"] += 1
            if after_stats["no_effect_streak"] >= NO_EFFECT_ADVISORY_THRESHOLD:
                advisories.insert(
                    0,
                    "Consecutive actions produced near-zero pixel change; stop blind retries, verify window focus, "
                    "hold_ms, or coordinates, or call game_stop.",
                )
        else:
            after_stats["no_effect_streak"] = 0
        if advisories:
            summary["advisory"] = advisories

        after_bytes, after_mime = await asyncio.to_thread(
            encode_model_preview,
            img_obj,
            after_png,
            is_roi=obs.requested_xywh is not None,
            jpeg_quality=preview_jpeg_quality,
        )
        after_id, after_receipt = session.publish(generation, after_obs, after_bytes, after_mime)
        summary["after_frame_id"] = after_id
        summary["after_frame"] = after_receipt
        return [
            TextContent(type="text", text=json.dumps(summary, ensure_ascii=False)),
            ImageContent(type="image", mimeType=after_mime, data=base64.b64encode(after_bytes).decode("ascii")),
        ]

    @server.tool()
    async def game_stop(target: str = "") -> dict[str, Any]:
        """Stop Yomori input and invalidate outstanding observations."""
        session.stop()
        if not target.strip():
            _reset_exploration_stats()
            errors: dict[str, str] = {}
            yomori_res: dict[str, Any]
            if not yomori_url.strip():
                yomori_res = {"status": "not_enabled", "stopped": False}
            else:
                try:
                    raw_yomori = await asyncio.to_thread(
                        lambda: extract_structured(call_mcp("yomori_stop", {}, url=yomori_url))
                    )
                except Exception as exc:  # noqa: BLE001
                    yomori_res = {"status": "failed", "stopped": False, "error": str(exc)}
                    errors["yomori"] = str(exc)
                else:
                    if raw_yomori.get("stopped") is False:
                        err = str(raw_yomori.get("error") or "yomori_stop reported stopped=false")
                        yomori_res = {**raw_yomori, "status": "failed", "stopped": False}
                        errors["yomori"] = err
                    else:
                        yomori_res = {**raw_yomori, "status": "stopped", "stopped": True}

            return {
                "status": yomori_res["status"],
                "stopped": yomori_res["stopped"],
                "yomori": yomori_res,
                **({"errors": errors} if errors else {}),
            }

        ident = channel_name(target)
        _reset_exploration_stats(f"yomori:{ident}")
        if not yomori_url.strip():
            return {"status": "not_enabled", "stopped": False, "target": f"yomori:{ident}"}
        res = await asyncio.to_thread(lambda: stop_control(ident, url=yomori_url))
        canonical_id = str(res.get("channelId") or res.get("id") or "").strip() if isinstance(res, dict) else ""
        if canonical_id:
            _reset_exploration_stats(f"yomori:{canonical_id}")
        ok = res.get("stopped") is not False
        return {
            "status": "stopped" if ok else "failed",
            "stopped": ok,
            "target": f"yomori:{ident}",
            "receipt": res,
        }

    @server.tool()
    async def template_save(
        frame_id: str,
        event: str,
        name: str,
        xywh: list[int],
        in_pack: bool = False,
        verify_static_ms: int = 0,
    ) -> dict[str, Any]:
        """Save a candidate UI template from a reviewed frame_id; set in_pack=True to bundle in event_packs/."""
        obs = session.reviewed(frame_id, event, xywh)
        second_patch = None
        if verify_static_ms > 0 and obs.backend != "evidence":
            await asyncio.sleep(min(verify_static_ms, 2000) / 1000)
            second_obj, _, _, _, _, _ = await _capture_live(obs.target_id, xywh)
            second_patch = frame_to_pil(second_obj)
        saved_meta = save_candidate(root, event, name, obs.image, xywh, {**obs.source, "frame_id": frame_id}, in_pack=in_pack, second_patch=second_patch)
        _reset_exploration_stats(obs.window_id, reset_no_effect=False)
        return saved_meta

    @server.tool()
    async def template_check(
        event: str,
        name: str,
        search_xywh: list[int],
        frame_id: str = "",
        target: str = "",
        evidence_ref: str = "",
        threshold: float = 0.95,
    ) -> dict[str, Any]:
        """Match a named UI template on a reviewed frame_id, live target, or archived evidence_ref."""
        chosen = sum(bool(v.strip()) for v in (frame_id, target, evidence_ref))
        if chosen != 1:
            raise ValueError("choose exactly one frame_id, target, or evidence_ref")
        if frame_id.strip():
            obs = session.reviewed(frame_id.strip(), event, search_xywh)
            result = await asyncio.to_thread(find_template, root, event, name, obs.image, search_xywh, threshold)
            return {"frame_id": frame_id.strip(), **result}
        if evidence_ref.strip():
            record, image, _ = await asyncio.to_thread(EvidenceStore(root).frame, evidence_ref.strip())
            if record["context"].get("event_id") not in (None, event):
                raise ValueError("evidence belongs to another event")
        else:
            ident = channel_name(target)
            image, _, _, _, _, _ = await _capture_live(ident, search_xywh)
        session.invalidate()
        return await asyncio.to_thread(find_template, root, event, name, image, search_xywh, threshold)

    async def _event_run_inner(task, event_id, target, start_node, max_steps, include_final_frame, epoch):
        manifest, _, plan, readiness = await asyncio.to_thread(inspect_event, root, event_id)
        session.check_stop(epoch)
        if task.stop_requested():
            raise TaskStopped()
        if plan is None:
            with contextlib.suppress(OSError):
                task.update("waiting_user", reason="Event package is not ready; inspect event_context.")
            result = {"status": "not_ready", "event_id": event_id, "run_id": task.run_id, "readiness": readiness}
            return [TextContent(type="text", text=json.dumps(result, ensure_ascii=False))]
        if start_node and start_node not in plan.graph.nodes:
            raise ValueError(f"unknown start_node '{start_node}'")
        effective_target = target.strip()
        if not effective_target:
            configured = resolve_game_target(root, manifest.game)
            if not configured:
                raise ValueError(
                    f"target is required for {event_id}: verify the active game via "
                    f"game_targets + game_observe and pass target explicitly, or bind "
                    f"{manifest.game} in local/profile.yaml via `uv run savemyliver setup "
                    f"--games {manifest.game} --target {manifest.game}=<channel>`"
                )
            effective_target = configured

        ident = channel_name(effective_target)
        resolved_target, _ = await _resolve_yomori_channel_id(ident)
        result, final_img, final_png, final_target, final_win_id, generation, queue_epoch, identity = await run_live(
            root, manifest, plan, resolved_target, start_node=start_node, max_steps=max_steps,
            session=session, epoch=epoch, capture=_capture_live, dispatch=_dispatch_backend_action,
            check_idle=_assert_yomori_queue_idle, read_epoch=_read_yomori_queue_epoch,
            task=task, release_input=lambda channel: asyncio.to_thread(stop_control, channel, url=yomori_url),
        )
        result["run_id"] = task.run_id
        result["goal_scope"] = "graph_only"
        result["rewards_verified"] = False
        final_epoch, final_idle = await asyncio.to_thread(_snapshot_yomori_queue_state_sync)
        session.check_stop(epoch)
        final_idle = final_idle and queue_epoch >= 0 and queue_epoch == final_epoch
        _reset_exploration_stats(final_win_id)
        if not include_final_frame and result["status"] == "completed":
            with contextlib.suppress(OSError):
                task.update("succeeded", step=str(result.get("terminal_node") or "Finished"))
            return [TextContent(type="text", text=json.dumps(result, ensure_ascii=False))]
        final_obs = ObservedFrame(
            image=final_img,
            source={"backend": "yomori", "target": final_target, "event_id": event_id,
                    **({"binding_digest": identity} if identity else {})},
            preview_xywh=(0, 0, final_img.width, final_img.height),
            full_size=final_img.size,
            captured_monotonic=time.monotonic(),
            backend="yomori",
            target_id=final_target,
            window_id=final_win_id,
            requested_xywh=None,
            yomori_queue_epoch=final_epoch,
            yomori_queue_idle_at_capture=final_idle,
        )
        final_bytes, final_mime = await asyncio.to_thread(
            encode_model_preview,
            final_img,
            final_png,
            is_roi=False,
            jpeg_quality=preview_jpeg_quality,
        )
        fid, frame_receipt = session.publish(generation, final_obs, final_bytes, final_mime)
        result["frame_id"] = fid
        result["frame"] = frame_receipt
        if result["status"] == "handoff":
            stuck = str(result.get("stuck_after_node") or "")
            reason = str(result.get("reason", ""))
            checked = " ".join(str(c) for c in (result.get("candidates_checked") or []))
            query_parts = [p for p in (stuck, checked, "" if reason == "no_candidate_matched" else reason) if p]
            result["relevant_reflections"] = retrieve_reflections(
                root,
                event_id,
                query=" ".join(query_parts),
                node=stuck,
                limit=5,
                max_chars=HANDOFF_REFLECTIONS_MAX_CHARS,
            )
        with contextlib.suppress(OSError):
            if result["status"] == "handoff":
                task.update("waiting_user", reason="Automatic execution stopped here; verify the new observation.")
            else:
                task.update("succeeded", step=str(result.get("terminal_node") or "Finished"))
        return [
            TextContent(type="text", text=json.dumps(result, ensure_ascii=False)),
            ImageContent(type="image", mimeType=final_mime, data=base64.b64encode(final_bytes).decode("ascii")),
        ]

    @server.tool()
    async def event_run(
        event_id: str,
        ctx: Context,
        target: str = "",
        start_node: str = "",
        max_steps: int = 0,
        include_final_frame: bool = True,
    ):
        """Run an activity graph. Query task_status for progress or to request a run-specific stop."""
        if type(max_steps) is not int or max_steps < 0 or max_steps > 500:
            raise ValueError("max_steps must be an integer in [0, 500]")
        task = TaskRun(root, event_id)
        epoch = session.stop_epoch

        async def _heartbeat():
            seconds = 0
            while True:
                await asyncio.sleep(1)
                seconds += 1
                with contextlib.suppress(OSError):
                    task.heartbeat()
                if seconds % 10 == 0:
                    # Transport keepalive with no total, not claimed game completion.
                    with contextlib.suppress(Exception):
                        await ctx.report_progress(seconds, message="Activity still running")

        pulse = asyncio.create_task(_heartbeat())
        try:
            with runtime_pack_lease(root, event_id):
                return await _event_run_inner(task, event_id, target, start_node, max_steps, include_final_frame, epoch)
        except TaskStopped as exc:
            state = "failed" if exc.release_failed else "cancelled"
            reason = "Input release could not be confirmed; check the game window." if exc.release_failed else "Stopped by user."
            with contextlib.suppress(OSError):
                task.update(state, reason=reason)
            result = {"event_id": event_id, "run_id": task.run_id, "status": state, "reason": reason}
            return [TextContent(type="text", text=json.dumps(result, ensure_ascii=False))]
        except asyncio.CancelledError:
            with contextlib.suppress(OSError):
                task.update("cancelled", reason="The requesting host ended the run.")
            raise
        except Exception:
            was_stopped = epoch != session.stop_epoch
            with contextlib.suppress(OSError):
                task.update("cancelled" if was_stopped else "failed", reason=(
                    "Emergency stop was requested; verify the game again." if was_stopped else
                    "Execution stopped; check the MCP response and game window."
                ))
            raise
        finally:
            pulse.cancel()
            with contextlib.suppress(asyncio.CancelledError):
                await pulse

    @server.tool()
    async def task_status(
        action: str = "list", run_id: str = "", limit: int = 20, active_only: bool = False,
    ) -> dict[str, Any]:
        """List local activity runs (optionally only active), read an exact run_id, or request stop."""
        if action == "list" and not run_id:
            result = await asyncio.to_thread(scan_tasks, root, limit=limit, active_only=active_only)
            if active_only or result["scan_truncated"]:
                return result
            return {"tasks": result["tasks"]}
        if active_only:
            raise ValueError("active_only is only valid for list without a run_id")
        if action == "get" and run_id:
            task = await asyncio.to_thread(get_task, root, run_id)
            return {"status": "found" if task else "not_found", "task": task}
        if action == "stop" and run_id:
            return await asyncio.to_thread(request_stop, root, run_id)
        raise ValueError("use list without a run_id, or get/stop with the exact run_id")

    @server.tool()
    async def event_journey(
        action: str = "plan", game: str = "", query: str = "", event_id: str = "",
        version: str = "", after: str = "", name: str = "", frame_id: str = "",
        step: str = "", note: str = "",
    ) -> dict[str, Any]:
        """Plan by name/ID, draft an observed new activity, resume, or checkpoint a reviewed frame.

        No automatic input. Review game, version and entry before event_run. For checkpoint use
        entry/stage/settlement/rewards/blocked with fresh full frame_id. Notes never grant replay.
        """
        if action == "plan":
            return await asyncio.to_thread(journey.plan_activity, root, game, query, event_id, version, after)
        gid, _ = journey.split_event(event_id)
        if game and game != gid:
            raise ValueError("event and game mismatch")
        if action == "draft":
            return await asyncio.to_thread(journey.create_draft, root, event_id, name)
        if action == "resume":
            return await asyncio.to_thread(journey.progress, root, event_id, version)
        if action != "checkpoint":
            raise ValueError("expected plan, draft, resume or checkpoint")
        obs = session.frames.get(frame_id)
        if not obs or obs.backend != "yomori":
            raise ValueError("observe the live activity again")
        with WindowLease(window_lock_dir(root), obs.window_id):
            await _assert_yomori_queue_idle("event_journey")
            if session.frames.get(frame_id) is not obs:
                raise ValueError("observation superseded")
            session.invalidate()
            return await asyncio.to_thread(journey.checkpoint, root, event_id, version, step,
                                           note, obs, _read_yomori_queue_epoch(), frame_ttl_seconds)

    @server.tool()
    def event_context(
        event_id: str = "", query: str = "", node: str = "", detail: str = "full",
        game: str = "", limit: int = 10, after: str = "",
    ) -> dict[str, Any]:
        """Discover activities (catalog), or inspect one event (summary, normal, full)."""
        if detail == "catalog":
            if event_id or node:
                raise ValueError("omit event_id and node for catalog")
            return discover_events(root, game=game, query=query, limit=limit, after=after)
        if not event_id or game or after or limit != 10:
            raise ValueError("pass event_id for one activity; game, limit and after are catalog-only")
        return event_details(root, event_id, query, node, detail)


    @server.tool()
    def event_reflect(
        event_id: str,
        title: str,
        reflection: str,
        kind: str = "edge_case",
        node: str = "",
        snapshot_frame_id: str = "",
        fixture_name: str = "",
        supersedes_id: str = "",
    ) -> dict[str, Any]:
        """Save or distill a reusable reflection entry (and optional UID-masked fixture PNG) into the event pack.

        Pass ``supersedes_id`` (a reflection ``id`` or comma-separated IDs) to replace and compact
        prior fragmented entries into one concise invariant instead of appending redundant logs.
        Existing fixture files are never overwritten; pass a distinct ``fixture_name`` for new captures.
        """
        validate_reflection_write(
            root,
            event_id,
            title,
            reflection,
            kind=kind,
            supersedes_id=supersedes_id,
        )
        saved_fixture = ""
        out_path: Path | None = None
        created_fixture = False
        if snapshot_frame_id.strip():
            obs = session.frames.get(snapshot_frame_id.strip())
            if obs is None:
                raise ValueError("unknown or expired snapshot_frame_id")
            pkg = pack_for_event(root, event_id, writable=True)
            slug_name = identifier(fixture_name.strip() or f"{node or 'scene'}_{uuid.uuid4().hex[:6]}")
            rel = f"fixtures/{slug_name}.png"
            out_path = safe_path(pkg, rel)
            if safe_path(pack_for_event(root, event_id), rel).exists():
                raise FileExistsError(f"fixture already exists: {rel}; choose a new fixture_name")
            out_path.parent.mkdir(parents=True, exist_ok=True)
            masked = mask_uid(obs.image)
            buf = io.BytesIO()
            masked.save(buf, format="PNG")
            png_bytes = buf.getvalue()
            try:
                with out_path.open("xb") as fh:
                    created_fixture = True
                    fh.write(png_bytes)
            except FileExistsError as exc:
                raise FileExistsError(f"fixture already exists: {rel}; choose a new fixture_name") from exc
            except Exception:
                if created_fixture:
                    out_path.unlink(missing_ok=True)
                raise
            saved_fixture = rel
        try:
            return record_reflection(
                root,
                event_id,
                title,
                reflection,
                kind=kind,
                node=node,
                fixture=saved_fixture,
                supersedes_id=supersedes_id,
            )
        except Exception:
            if created_fixture and out_path is not None:
                out_path.unlink(missing_ok=True)
            raise

    @server.tool()
    async def game_setup(
        action: str = "scan", bindings: dict[str, str] | None = None,
        task_refs: dict[str, str] | None = None, game: str = "", channel_id: str = "",
        entry_id: str = "", preset_id: str = "", confirmation: str = "", operation_id: str = "",
    ) -> dict[str, Any]:
        """Scan public channels and scripts. After review, bind game -> channel ID and task_refs.

        connect needs an exact channel_id. download/create use Yomori previews; only resend
        confirmation after the user approves the exact preview. inspect polls operation_id.
        prepare_queue saves stable script IDs only after user approval; pass the exact
        prepare_confirmation from daily_plan as confirmation. Replan after preparation.
        guide returns read-only first-use steps. capabilities checks the reviewed settings contract
        for a game without calling its script. No action starts a task. WW uses the local engine.
        """
        if action == "capabilities":
            return daily_guidance.settings_capability(root, game)
        if action == "guide":
            _check_yomori_start_handoff_pending("game_setup")
            return await asyncio.to_thread(lambda: daily_guidance.guide(root, yomori_url, _fetch_yomori_status_sync()))
        if action not in ("scan", "inspect"):
            _check_yomori_start_handoff_pending("game_setup")
        if action == "prepare_queue":
            def prepare_queue():
                with WindowLease(window_lock_dir(root), "yomori:daily-queue"):
                    _check_yomori_start_handoff_pending("game_setup")
                    status = _fetch_yomori_status_sync()
                    if (controller_issue(status) or status["controlAllowed"] is not True or status["queue"]["isRunning"]
                            or safe_path(root, "runs", "daily", "pending-scope.json").exists()):
                        raise ValueError("check Yomori control, idle queue and pending recovery")
                    return conditional_queue.ConditionalMcp(yomori_url).prepare(confirmation)

            return await asyncio.to_thread(prepare_queue)
        return await asyncio.to_thread(onboard, root, yomori_url, action, bindings or {},
                                       task_refs or {}, game, channel_id, entry_id, preset_id,
                                       confirmation, operation_id)

    @server.tool()
    async def daily_scope(games: list[str] | None = None, restore: bool = False,
                          confirm: bool = False, defer_from: str = "", preview: str = "") -> dict[str, Any]:
        """Preview queue exclusions or inspect the presence of a pending recovery journal.

        Automatic toggles and recovery are blocked until Yomori provides conditional writes.
        Use daily_plan(defer_from=...) to preview a previously failed game's exclusion.
        """
        if confirm or defer_from or preview:
            raise ValueError(routines.SCOPE_WRITE_BLOCKED)
        if restore:
            if games:
                raise ValueError("restore does not take games")
            return routines.scope_preview(root, yomori_url, [], True, {}, {})
        return await asyncio.to_thread(lambda: routines.scope_preview(
            root, yomori_url, games or [], False, _fetch_yomori_status_sync(),
            manage_tasks("list", url=yomori_url)))

    @server.tool()
    async def daily_plan(games: list[str], defer_from: str = "", scope_channel: str = "") -> dict[str, Any]:
        """Preflight games; optionally approve one explicit channel. Never dispatches."""
        def plan():
            if scope_channel and (defer_from or "ww" in games or not conditional_queue.token(scope_channel)):
                raise ValueError("scope_channel requires a valid channel for Yomori queue games only")
            _check_yomori_start_handoff_pending("daily_plan")
            status = _fetch_yomori_status_sync()
            if issue := controller_issue(status):
                return {"ready": False, "preflight_ready": False, "execution_supported": False,
                        "blockers": [issue], "next": issue}
            try:
                listing = (manage_tasks("list", url=yomori_url) if games != ["ww"]
                           else {"isRunning": status["queue"]["isRunning"]})
                if (not isinstance(listing, dict) or type(listing.get("isRunning")) is not bool
                        or (games != ["ww"] and (not isinstance(listing.get("tasks"), list)
                            or any(not isinstance(t, dict) or type(t.get("enabled")) is not bool
                                   for t in listing["tasks"])))):
                    raise ValueError("queue listing malformed")
            except (ValueError, OSError, RuntimeError, TypeError):
                return {"ready": False, "preflight_ready": False, "execution_supported": False,
                        "blockers": ["check_yomori_task_list"], "next": "check_yomori_task_list"}
            if defer_from:
                return daily_guidance.deferral(root, yomori_url, games, defer_from, status, listing,
                                               _read_yomori_queue_epoch())[0]
            try:
                return routines.create_plan(root, yomori_url, games, status, listing,
                                            conditional_queue.reviewed_adapter(yomori_url),
                                            scope_channel=scope_channel or None)
            except (OSError, RuntimeError, TypeError, routines.InventoryUnavailable):
                return {"ready": False, "preflight_ready": False, "execution_supported": False,
                        "blockers": ["check_script_inventory"], "next": "check_script_inventory"}

        return await asyncio.to_thread(plan)

    @server.tool()
    async def daily_run(plan_id: str, *, confirm_scope: bool = False,
                        supervised: bool = False, confirm_finish: bool = False) -> dict[str, Any]:
        """Dispatch one approved conditional phase, or supervised WW. Never starts a legacy queue."""
        if not confirm_scope:
            raise ValueError("review plan and confirm scope before dispatch")
        plan = routines.read_json(routines.plan_path(root, plan_id))["plan"]
        if plan["phases"] == ["ww"]:
            if not supervised:
                raise ValueError("WW needs explicit supervision and no other client")
            async with daily_tasks_lock:
                return await session.dispatch(lambda: routines.launch_ww(
                    root, yomori_url, plan_id, _fetch_yomori_status_sync,
                    _assert_yomori_queue_idle_sync, _bump_yomori_queue_epoch,
                ))
        if not confirm_finish:
            raise ValueError("confirm hidden Finish actions for all listed channels in Yomori first")
        adapter = conditional_queue.reviewed_adapter(yomori_url)
        if adapter is None or plan.get("execution_supported") is not True or plan["phases"] != ["queue"]:
            raise ValueError("conditional start required; use daily_plan to preview and review/start in Yomori")
        async with daily_tasks_lock:
            session.invalidate()
            try:
                return await asyncio.to_thread(_conditional_start, plan_id, adapter)
            finally:
                session.invalidate()

    @server.tool()
    async def daily_report(plan_id: str, request_ww_stop: bool = False) -> dict[str, Any]:
        """Inspect one plan. Idle/exit 0 is not reward evidence. Queue stop uses daily_tasks."""
        path = routines.plan_path(root, plan_id)
        if request_ww_stop:
            stored = routines.read_json(path)
            if (stored.get("endpoint") != routines.fingerprint(yomori_url)
                    or stored["plan"]["phases"] != ["ww"]):
                raise ValueError("not an OKWW plan on this endpoint")
            atomic_write(safe_path(path.parent, "STOP"), b"stop")

        def report_with_receipt():
            adapter = conditional_queue.reviewed_adapter(yomori_url)
            outcome = _reconcile_dispatch(plan_id, adapter) if adapter is not None else None
            def current_controller():
                return conditional_queue.controller_identity(adapter) if adapter is not None else None

            return daily_guidance.advise(routines.report(
                root, plan_id, yomori_url, _fetch_yomori_status_sync, _read_yomori_queue_epoch,
                outcome, current_controller))

        return await asyncio.to_thread(report_with_receipt)

    def _pending_guard():
        try:
            return routines.read_json(handoff_marker_path)
        except FileNotFoundError:
            return None
        except (ValueError, TypeError, OSError):
            return {}  # ambiguous, not absent

    def _clear_own_handoff(operation_id, controller_id):
        guard = _pending_guard() or {}
        if (guard.get("operation_id") == operation_id and guard.get("controller_id") == controller_id
                and guard.get("endpoint") == routines.fingerprint(yomori_url)):
            _clear_yomori_start_handoff()

    def _apply_dispatch_proof(plan_id, info, reply):
        controller = info["controller_id"]
        state, run_id = conditional_queue.outcome(reply, controller, plan_id, info.get("run_id"))
        if state in conditional_queue.TERMINAL:
            prior = info.get("terminal_outcome")
            if prior is not None and (prior != state or info.get("never_dispatched") != reply["never_dispatched"]):
                return "dispatch_unknown", info.get("run_id")
            details = {"terminal_outcome": state, "never_dispatched": reply["never_dispatched"],
                       "dispatch_stage": "not_dispatched" if reply["never_dispatched"] else "agent_terminal"}
            if run_id is not None:
                details["run_id"] = run_id
            routines.record(root, plan_id, "refused" if state in ("conflict", "rejected")
                            else "terminal_confirmed", **details)
            _clear_own_handoff(plan_id, controller)
        elif state in ("running", "accepted_pending") and not info.get("terminal_outcome"):
            # A later poll cannot roll a known running receipt back to accepted.
            local_state = "running" if info["state"] == "running" else state
            stages = ("reserved", "send_unconfirmed", "sent", "agent_accepted")
            stage = reply.get("dispatch_stage", "agent_accepted" if state == "running" else "send_unconfirmed")
            prior = info.get("dispatch_stage")
            if prior in stages and stages.index(prior) > stages.index(stage):
                stage = prior
            routines.record(root, plan_id, local_state, run_id=run_id, dispatch_stage=stage)
        return state, run_id

    def _reconcile_dispatch(plan_id, adapter):
        path = routines.plan_path(root, plan_id)
        stored = routines.read_json(path)
        endpoint = routines.fingerprint(yomori_url)
        controller = stored["plan"].get("approved_scope", {}).get("controller_id")
        if stored.get("endpoint") != endpoint or not conditional_queue.token(controller):
            return None
        receipt = safe_path(path.parent, "receipt.json")
        if not receipt.is_file():
            return None
        try:
            with WindowLease(window_lock_dir(root), "yomori:daily-queue"):
                info = routines.read_json(receipt)
                if (info.get("operation_id") != plan_id or info.get("controller_id") != controller
                        or info.get("endpoint") != endpoint):
                    return None
                cancel = safe_path(path.parent, "cancel-proof.json")
                if cancel.is_file():
                    state, _ = _apply_dispatch_proof(plan_id, info, routines.read_json(cancel))
                    if state in conditional_queue.TERMINAL:
                        return state
                if info.get("terminal_outcome") in conditional_queue.TERMINAL:
                    return info["terminal_outcome"]  # already validated, never reclassify
                # Read the originating receipt even after successful handoff. Global idle isn't a terminal.
                state, _ = _apply_dispatch_proof(plan_id, info, conditional_queue.read_receipt(adapter, controller, plan_id))
                return state
        except (RuntimeError, OSError, ValueError, TypeError):
            return None

    def _conditional_start(plan_id, adapter):
        lock_dir = window_lock_dir(root)
        with contextlib.ExitStack() as stack:
            stack.enter_context(WindowLease(lock_dir, "yomori:daily-queue"))
            _check_yomori_start_handoff_pending("daily_run")
            observed_epoch = _read_yomori_queue_epoch()
            status = _fetch_yomori_status_sync()
            if controller_issue(status):
                raise ValueError("Yomori controller state unknown; inspect a fresh plan")
            channels = routines.public_channels(status)
            for cid in sorted(channels):
                stack.enter_context(WindowLease(lock_dir, f"yomori:{cid}"))

            def begin_epoch():
                return _bump_yomori_queue_epoch(expected=observed_epoch)

            listing = manage_tasks("list", url=yomori_url)
            actual = routines.reserve(root, yomori_url, plan_id, "queue", status, listing,
                                      adapter=adapter, begin_epoch=begin_epoch)
            request = {**actual["approved_scope"], "operation_id": plan_id}
            controller = request["controller_id"]
            _write_yomori_start_handoff(plan_id, controller)
            path = routines.plan_path(root, plan_id).with_name("receipt.json")
            info = routines.read_json(path)
            if info["epoch"] != _read_yomori_queue_epoch():
                routines.record(root, plan_id, "refused")
                _clear_own_handoff(plan_id, controller)
                raise ValueError("stop raced the launch; nothing dispatched")
            try:
                reply = adapter.start(request)  # no legacy RPC or retry
            except (OSError, RuntimeError, ValueError, TypeError):
                reply = None
            cancel = path.with_name("cancel-proof.json")
            if cancel.is_file():
                reply = routines.read_json(cancel)
            state, run_id = _apply_dispatch_proof(plan_id, info, reply)
            deadline = time.monotonic() + YOMORI_START_HANDOFF_TIMEOUT_SECONDS
            while state == "accepted_pending" and time.monotonic() < deadline:
                try:
                    poll = conditional_queue.read_receipt(adapter, controller, plan_id)
                except (OSError, RuntimeError, ValueError, TypeError):
                    break
                next_state, _ = _apply_dispatch_proof(plan_id, routines.read_json(path), poll)
                if next_state != "dispatch_unknown":
                    state = next_state
                if state == "accepted_pending":
                    time.sleep(min(YOMORI_START_HANDOFF_POLL_SECONDS, max(0, deadline - time.monotonic())))
            confirmed = (state == "running" or (state in ("completed", "failed", "cancelled")
                         and routines.read_json(path).get("never_dispatched") is False))
            return {"action": "start", "plan_id": plan_id,
                    "state": "refused" if state in ("conflict", "rejected") else state, "run_id": run_id,
                    "async_queue_started": confirmed,
                    "handoff_confirmed": confirmed,
                    "checked_window_leases": [f"yomori:{cid}" for cid in sorted(channels)], "goal": "unverified"}

    def _stop_queue(channel, task):
        # Stop is never queued behind dispatch, polling, or evidence collection.
        epoch_saved = True
        try:
            _bump_yomori_queue_epoch()
        except OSError:
            epoch_saved = False  # still send stop
        guard = _pending_guard()
        operation_id = (guard or {}).get("operation_id")
        controller = (guard or {}).get("controller_id")
        endpoint = routines.fingerprint(yomori_url)
        adapter = conditional_queue.reviewed_adapter(yomori_url)
        if (guard and guard.get("endpoint") == endpoint and conditional_queue.token(controller)
                and conditional_queue.token(operation_id) and adapter is not None):
            try:
                directory = routines.plan_path(root, operation_id).parent
                info = routines.read_json(safe_path(directory, "receipt.json"))
                if (info.get("operation_id") == operation_id and info.get("controller_id") == controller
                        and info.get("endpoint") == endpoint):
                    requested = {"controller_id": controller, "operation_id": operation_id, "run_id": info.get("run_id")}
                    reply = adapter.cancel(requested)
                    state, _ = conditional_queue.outcome(reply, controller, operation_id, info.get("run_id"))
                    if state in ("cancelled", "completed", "failed"):
                        # Do not race edits to receipt.json or the guard against an in-flight start.
                        proof = {key: reply[key] for key in ("controller_id", "operation_id", "run_id", "status",
                                                             "terminal", "is_running", "never_dispatched", "dispatch_stage") if key in reply}
                        routines.publish_once(safe_path(directory, "cancel-proof.json"), proof)
                        _reconcile_dispatch(operation_id, adapter)  # non-blocking lease; report can reconcile later
                    return {"stopped": state == "cancelled", "stop_requested": True,
                            "operation_id": operation_id, "operation_outcome": state,
                            "pending_operation": _pending_guard() is not None, "epoch_saved": epoch_saved}
            except (OSError, ValueError, RuntimeError, TypeError, AttributeError):
                pass  # best-effort legacy emergency stop cannot clear the unresolved operation
        out = manage_tasks("stop", channel=channel, task=task, url=yomori_url)
        current = _pending_guard()
        if (current and "operation_id" not in current and "pending_until" in current
                and out.get("stopped") is True and out.get("isRunning") is False):
            try:
                with WindowLease(window_lock_dir(root), "yomori:daily-queue"):
                    if _pending_guard() == current:
                        _clear_yomori_start_handoff()
            except RuntimeError:
                pass
        return {**out, "pending_operation": _pending_guard() is not None, "epoch_saved": epoch_saved}

    @server.tool()
    async def daily_tasks(action: str = "list", channel: str = "", task: str = "") -> dict[str, Any]:
        """List or stop the Yomori queue. Do not use this tool to start or edit tasks."""
        act = action.strip().lower()
        if act == "start":
            raise ValueError("daily_tasks cannot start a global queue; use daily_plan and daily_run")
        if act in {"enable", "disable"}:
            raise ValueError(routines.SCOPE_WRITE_BLOCKED)
        if act not in {"list", "stop"}:
            raise ValueError("unsupported daily_tasks action; choose list or stop")
        if not yomori_url.strip():
            return {"status": "not_enabled", "action": act, "error": "yomori endpoint not configured"}

        if act == "stop":
            session.invalidate()
            try:
                res = await asyncio.to_thread(_stop_queue, channel, task)
            finally:
                session.invalidate()
            return {"action": act, **res}

        res = await asyncio.to_thread(
            lambda: manage_tasks(act, channel=channel, task=task, url=yomori_url)
        )
        return {"action": act, **res}

    @server.tool()
    async def script_mcp_tools(game: str) -> dict[str, Any]:
        """Discover high-level MCP tools exposed by a game's configured script (returns empty tools list if none configured).

        Low-level screenshot/click/key primitives are filtered out by default to avoid conflicting with
        SaveMyLiver's guarded game_observe / game_act / event_run controls.
        """
        gid = game.strip().lower()
        url, allow_raw = resolve_script_mcp(root, gid)
        if not url:
            return {
                "game": gid,
                "configured": False,
                "online": False,
                "allow_raw_input": False,
                "tools": [],
                "filtered_tools": [],
            }
        try:
            res = await list_script_tools(url, allow_raw_input=allow_raw, timeout=5.0)
            return {"game": gid, **res}
        except Exception as exc:  # noqa: BLE001
            return {
                "game": gid,
                "configured": True,
                "online": False,
                "endpoint": url,
                "allow_raw_input": allow_raw,
                "tools": [],
                "filtered_tools": [],
                "error": format_script_mcp_error(exc),
            }

    @server.tool()
    async def script_mcp_call(
        game: str,
        tool: str,
        arguments: dict[str, Any] | None = None,
        timeout_seconds: float = 30.0,
    ) -> dict[str, Any]:
        """Invoke a high-level tool on a game's configured loopback script MCP server (blocks raw input/capture by default)."""
        if isinstance(timeout_seconds, bool) or not math.isfinite(float(timeout_seconds)) or not (1.0 <= float(timeout_seconds) <= 120.0):
            raise ValueError("timeout_seconds must be a finite number in [1, 120]")
        gid = game.strip().lower()
        url, allow_raw = resolve_script_mcp(root, gid)
        if not url:
            raise ValueError(
                f"no script MCP configured for game {gid!r}; configure games.{gid}.script_mcp_url in local/profile.yaml"
            )

        lease_state: dict[str, str | None] = {"window_id": None}

        @contextlib.asynccontextmanager
        async def _mutating_guard():
            target = resolve_game_target(root, gid)
            lease_wid: str | None = None
            if target:
                cid, resolved = await _resolve_yomori_channel_id(channel_name(target))
                if resolved:
                    lease_wid = f"yomori:{cid}"
            if not lease_wid:
                fallback_cid = resolve_game_channel_id(root, gid)
                if fallback_cid:
                    lease_wid = f"yomori:{fallback_cid}"

            if not lease_wid:
                raise ValueError(
                    f"mutating script MCP tool {tool!r} for {gid!r} requires a verifiable canonical "
                    "target (resolved via yomori_status, configured channel_id) "
                    "so SaveMyLiver can bind a real WindowLease"
                )
            lease_state["window_id"] = lease_wid
            session.invalidate()
            try:
                with WindowLease(window_lock_dir(root), lease_wid):
                    if yomori_url.strip():
                        await _assert_yomori_queue_idle(f"script_mcp_call({tool})")
                    yield
            finally:
                session.invalidate()

        result = await inspect_and_call_script_tool(
            url,
            tool,
            arguments,
            allow_raw_input=allow_raw,
            timeout=float(timeout_seconds),
            on_before_mutating_call=_mutating_guard,
        )
        return {
            "game": gid,
            "endpoint": url,
            "lease_window_id": None if result["read_only"] else lease_state["window_id"],
            "frame_cache_cleared": not result["read_only"],
            **(
                {
                    "async_note": (
                        "If this tool started an asynchronous background script task, confirm it has finished "
                        "or stopped before calling SaveMyLiver game_act or event_run."
                    )
                }
                if not result["read_only"]
                else {}
            ),
            **result,
        }

    return server


def main(argv: list[str] | None = None) -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path)
    parser.add_argument("--yomori-url", default="")
    args = parser.parse_args(argv)

    resolved_root = resolve_root(args.root)
    yomori_url = resolve_yomori_url(resolved_root, yomori_url=args.yomori_url or None)
    create_server(resolved_root, yomori_url=yomori_url).run(transport="stdio")


if __name__ == "__main__":
    main()
