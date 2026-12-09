"""Unified SaveMyLiver MCP interface: observe, act, fast graph/skill execution, templates, and memory."""

from __future__ import annotations

import argparse
import asyncio
import base64
import contextlib
import io
import json
import subprocess
import time
import uuid
from dataclasses import dataclass
from pathlib import Path
from typing import Any

from mcp.server.fastmcp import FastMCP
from mcp.types import ImageContent, TextContent
from PIL import Image

from savemyliver.backends.rustdesk.client import RustDeskMcpAdapter
from savemyliver.backends.yomori.observe import (
    DEFAULT_YOMORI_MCP_URL,
    call_mcp,
    extract_structured,
    observe_channel,
    stop_control,
)
from savemyliver.backends.yomori.region import RegionFrame, observe_pixels, verify_channel_identity
from savemyliver.catalog.manifest import is_redirect, load_package
from savemyliver.catalog.profile import (
    configured_targets_summary,
    resolve_endpoints,
    resolve_game_target,
    resolve_launch_tasks,
    validate_launch_task_name,
)
from savemyliver.execution.window_lease import WindowLease, window_lock_dir
from savemyliver.knowledge.evidence import EvidenceStore, atomic_write, identifier
from savemyliver.knowledge.reflections import (
    record_reflection,
    retrieve_reflections,
    validate_reflection_write,
)
from savemyliver.knowledge.ui_templates import (
    CropRegion,
    compute_frame_diff,
    crop,
    find_template,
    mask_uid,
    save_candidate,
)
from savemyliver.orchestration.graph_runner import event_package_dir, load_graph, run_event_graph

MAX_ROI_BASE64_BYTES = 256 * 1024
MAX_FULL_PNG_BYTES = 8 * 1024 * 1024
MAX_OBSERVATION_PIXELS = 16_000_000
MAX_GAME_INDEX_BYTES = 4096
VALID_MOUSE_BUTTONS = frozenset({"left", "right", "middle"})
DEFAULT_FRAME_TTL_SECONDS = 15.0
DEFAULT_PREVIEW_JPEG_QUALITY = 88
HANDOFF_REFLECTIONS_MAX_CHARS = 2400
CONTEXT_REFLECTIONS_MAX_CHARS = 3600
NO_EFFECT_ADVISORY_THRESHOLD = 2
MANUAL_ACT_ADVISORY_THRESHOLD = 8
MANUAL_ACT_ADVISORY_INTERVAL = 4
FULL_FRAME_ADVISORY_THRESHOLD = 4
FULL_FRAME_ADVISORY_INTERVAL = 3


@dataclass(frozen=True)
class ObservedFrame:
    image: Any  # PIL.Image.Image or RegionFrame
    source: dict[str, Any]
    preview_xywh: tuple[int, int, int, int]
    full_size: tuple[int, int]
    captured_monotonic: float
    backend: str  # "yomori" | "rustdesk" | "evidence"
    target_id: str
    window_id: str
    requested_xywh: list[int] | None


def parse_target(target: str) -> tuple[str, str]:
    raw = target.strip()
    if not raw:
        raise ValueError("target is required")
    if ":" in raw:
        prefix, rest = raw.split(":", 1)
        kind = prefix.strip().lower()
        ident = rest.strip()
        if kind == "rustdesk":
            if not ident:
                raise ValueError("rustdesk:<peer_id> requires a peer ID")
            return "rustdesk", ident
        if kind == "yomori":
            return "yomori", ident
    return "yomori", raw


def _check_point(x: int | None, y: int | None, size: tuple[int, int], label: str = "point") -> tuple[int, int]:
    if type(x) is not int or type(y) is not int:
        raise ValueError(f"{label} requires integer x and y")
    if not (0 <= x < size[0] and 0 <= y < size[1]):
        raise ValueError(f"{label} ({x}, {y}) is outside {size[0]}x{size[1]}")
    return x, y


def _frame_to_pil(image_obj: Any) -> Image.Image:
    return image_obj.image if isinstance(image_obj, RegionFrame) else image_obj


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


def encode_model_preview(
    image_obj: Any,
    raw_png: bytes,
    *,
    is_roi: bool,
    lossless: bool = False,
    jpeg_quality: int = DEFAULT_PREVIEW_JPEG_QUALITY,
) -> tuple[bytes, str]:
    """Encode an AI-facing preview without degrading local lossless frames.

    Small ROI crops and explicit ``lossless=True`` requests remain pixel-exact PNG.
    Full-frame previews use native-resolution 4:4:4 JPEG (``subsampling=0``) so UI
    text stays crisp while shrinking payloads ~6-10x.
    """
    if is_roi or lossless:
        return raw_png, "image/png"
    buf = io.BytesIO()
    _frame_to_pil(image_obj).convert("RGB").save(
        buf,
        format="JPEG",
        quality=jpeg_quality,
        subsampling=0,
    )
    jpeg_bytes = buf.getvalue()
    if raw_png and len(raw_png) <= len(jpeg_bytes):
        return raw_png, "image/png"
    return jpeg_bytes, "image/jpeg"


def create_server(
    root: Path,
    *,
    yomori_url: str = DEFAULT_YOMORI_MCP_URL,
    rustdesk_url: str = "http://127.0.0.1:59940/mcp",
    frame_ttl_seconds: float = DEFAULT_FRAME_TTL_SECONDS,
    preview_jpeg_quality: int = DEFAULT_PREVIEW_JPEG_QUALITY,
) -> FastMCP:
    if type(preview_jpeg_quality) is not int or not (60 <= preview_jpeg_quality <= 98):
        raise ValueError("preview_jpeg_quality must be an integer in [60, 98]")
    server = FastMCP("savemyliver")
    frames: dict[str, ObservedFrame] = {}
    rustdesk_sessions: dict[str, RustDeskMcpAdapter] = {}
    session_stats: dict[str, int] = {
        "manual_acts": 0,
        "no_effect_streak": 0,
        "full_frame_observes": 0,
    }

    def _reset_exploration_stats(*, reset_no_effect: bool = True) -> None:
        session_stats["manual_acts"] = 0
        session_stats["full_frame_observes"] = 0
        if reset_no_effect:
            session_stats["no_effect_streak"] = 0

    def _read_game_index(game: str) -> tuple[str | None, str | None]:
        game_packs_dir = root / "game_packs"
        game_dir = game_packs_dir / identifier(game)
        idx_path = game_dir / "index.md"
        if (
            not idx_path.is_file()
            or is_redirect(game_packs_dir)
            or is_redirect(game_dir)
            or is_redirect(idx_path)
        ):
            return None, None
        resolved = idx_path.resolve()
        if not resolved.is_relative_to(root.resolve()):
            return None, None
        raw = resolved.read_bytes()
        if len(raw) > MAX_GAME_INDEX_BYTES:
            text = raw[:MAX_GAME_INDEX_BYTES].decode("utf-8", errors="ignore").rstrip() + "\n... [truncated]"
        else:
            text = raw.decode("utf-8", errors="replace").strip()
        return f"game_packs/{game}/index.md", text

    async def _get_rustdesk(peer_id: str) -> RustDeskMcpAdapter:
        adapter = rustdesk_sessions.get(peer_id)
        if adapter is None or adapter.stopped or adapter.session is None:
            adapter = RustDeskMcpAdapter(url=rustdesk_url)
            await adapter.connect(peer_id)
            rustdesk_sessions[peer_id] = adapter
        return adapter

    async def _capture_live(backend: str, target_id: str, xywh: list[int] | None) -> tuple[Any, bytes, dict[str, Any], tuple[int, int, int, int], tuple[int, int], str]:
        if xywh is not None and (len(xywh) != 4 or any(type(n) is not int for n in xywh)):
            raise ValueError("xywh must contain four integers")

        if backend == "yomori":
            if xywh is not None:
                region_frame, preview_png, meta = await asyncio.to_thread(
                    observe_pixels, target_id, xywh, url=yomori_url,
                )
                resolved = str(meta.get("channelId") or target_id or "default")
                source = {"backend": "yomori", "channel_id": resolved, "channel_name": meta.get("channelName"), "captured_at": meta.get("capturedAt"), "frame_seq": meta.get("frameSeq")}
                return region_frame, preview_png, source, tuple(xywh), region_frame.size, f"yomori:{resolved}"

            raw, meta = await asyncio.to_thread(observe_channel, target_id, url=yomori_url)
            verify_channel_identity(target_id, meta)
            if len(raw) > MAX_FULL_PNG_BYTES:
                raise ValueError("frame exceeds 8 MiB; request an xywh ROI")
            with Image.open(io.BytesIO(raw)) as opened:
                if opened.format != "PNG":
                    raise ValueError("invalid observation PNG")
                if opened.width * opened.height > MAX_OBSERVATION_PIXELS:
                    raise ValueError("observation image pixel limit exceeded")
                meta_w, meta_h = meta.get("width"), meta.get("height")
                if (meta_w is not None or meta_h is not None) and opened.size != (meta_w, meta_h):
                    raise ValueError("observation PNG dimensions disagree with metadata")
                rgb = opened.convert("RGB")
            full_size = rgb.size
            resolved = str(meta.get("channelId") or target_id or "default")
            source = {"backend": "yomori", "channel_id": resolved, "channel_name": meta.get("channelName"), "captured_at": meta.get("capturedAt"), "frame_seq": meta.get("frameSeq")}
            return rgb, raw, source, (0, 0, full_size[0], full_size[1]), full_size, f"yomori:{resolved}"

        adapter = await _get_rustdesk(target_id)
        await adapter.observe()
        rd_frame = adapter.last_frame
        if rd_frame is None:
            raise RuntimeError("RustDesk observation returned no frame")
        full_img = rd_frame.copy_image()
        full_size = (rd_frame.width, rd_frame.height)
        source = {"backend": "rustdesk", "peer_id": target_id, "captured_at_ms": rd_frame.capture_unix_ms}
        if xywh is not None:
            roi = CropRegion(*xywh)
            roi.validate(full_size)
            patch = full_img.crop(roi.box)
            buf = io.BytesIO()
            patch.save(buf, format="PNG")
            return RegionFrame(patch, (roi.x, roi.y), full_size), buf.getvalue(), source, tuple(xywh), full_size, f"rustdesk:{target_id}"
        return full_img, rd_frame.png, source, (0, 0, full_size[0], full_size[1]), full_size, f"rustdesk:{target_id}"

    async def _dispatch_backend_action(
        backend: str,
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
    ) -> dict[str, Any]:
        btn = button.strip().lower()
        if act in {"click", "double_click", "drag"} and btn not in VALID_MOUSE_BUTTONS:
            raise ValueError(f"unsupported mouse button: {button!r} (choose left, right, or middle)")
        if backend == "yomori":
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
            return await asyncio.to_thread(
                lambda: extract_structured(
                    call_mcp(
                        "yomori_input",
                        {"channel": target_id, "action": act, **{k: v for k, v in params.items() if v is not None}},
                        url=yomori_url,
                    )
                )
            )

        adapter = await _get_rustdesk(target_id)
        if act in {"click", "double_click"}:
            if hold_ms > 0:
                raise ValueError("RustDesk MCP click/double_click does not support hold_ms > 0; use supervised combat/dualpc controller")
            px, py = _check_point(x, y, full_size)
            return await adapter.act({"type": "mouse_click", "x": px, "y": py, "button": btn, "clicks": 2 if act == "double_click" else 1})
        if act == "wheel":
            px, py = _check_point(x, y, full_size)
            if type(delta) is not int or delta == 0 or abs(delta) > 24:
                raise ValueError("wheel delta must be a nonzero integer in [-24, 24]")
            await adapter.scroll(px, py, delta)
            return {"dispatched": True, "action": "wheel"}
        if act == "key":
            keys = [part.strip().lower() for part in key.split("+") if part.strip()]
            if not keys:
                raise ValueError("key name is required")
            if hold_ms > 0:
                if len(keys) != 1:
                    raise ValueError("RustDesk MCP hold_ms > 0 is only supported for a single key, not multi-key chords")
                await adapter.press_key(keys[0], hold_ms)
                try:
                    await asyncio.sleep(hold_ms / 1000)
                finally:
                    await adapter.release_key(keys[0])
                return {"dispatched": True, "action": "key", "hold_ms": hold_ms}
            return await adapter.act({"type": "keyboard_hotkey", "keys": keys})
        raise ValueError("RustDesk drag via MCP requires supervised combat/dualpc controller")

    def _store_frame(
        obs: ObservedFrame,
        preview_bytes: bytes,
        preview_mime: str = "image/png",
    ) -> tuple[str, dict[str, Any]]:
        if obs.requested_xywh is not None and 4 * ((len(preview_bytes) + 2) // 3) > MAX_ROI_BASE64_BYTES:
            frames.clear()
            raise ValueError("preview exceeds 256 KiB in base64; request a smaller ROI")
        if len(preview_bytes) > MAX_FULL_PNG_BYTES:
            frames.clear()
            raise ValueError("frame exceeds 8 MiB; request an xywh ROI")
        frame_id = uuid.uuid4().hex
        frames.clear()
        frames[frame_id] = obs
        receipt = {
            "frame_id": frame_id,
            "xywh": list(obs.preview_xywh),
            "frame_size": list(obs.full_size),
            "window_id": obs.window_id,
            "action_authorized": obs.backend != "evidence",
            "preview_mime": preview_mime,
            "preview_bytes": len(preview_bytes),
            "source": obs.source,
        }
        return frame_id, receipt

    def _reviewed(ref: str, event: str, xywh: list[int]) -> ObservedFrame:
        obs = frames.get(ref)
        if obs is None:
            raise ValueError("unknown or expired observation; observe again")
        if obs.source.get("context", {}).get("event_id") not in (None, event):
            raise ValueError("evidence belongs to another event")
        if len(xywh) != 4:
            raise ValueError("expected x,y,width,height")
        x, y, w, h = xywh
        px, py, pw, ph = obs.preview_xywh
        if not (px <= x < x + w <= px + pw and py <= y < y + h <= py + ph):
            raise ValueError("region outside the preview; observe that region first")
        return obs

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

    async def _probe_rustdesk(timeout: float = 3.0) -> dict[str, Any]:
        if not rustdesk_url.strip():
            return {"online": False, "status": "not_enabled", "endpoint": rustdesk_url, "error": "rustdesk endpoint not configured"}
        budget = float(timeout)
        if budget <= 0.0:
            return {"online": False, "endpoint": rustdesk_url, "error": "rustdesk probe skipped (no budget remaining)"}
        rd_probe = RustDeskMcpAdapter(url=rustdesk_url, read_only=True, timeout=max(0.01, budget))
        try:
            await asyncio.wait_for(rd_probe.ping(), timeout=budget)
            return {
                "online": True,
                "endpoint": rustdesk_url,
                "active_peers": [peer for peer, s in rustdesk_sessions.items() if s.session and not s.stopped],
            }
        except TimeoutError:
            return {
                "online": False,
                "timed_out": True,
                "endpoint": rustdesk_url,
                "error": f"rustdesk probe timed out after {budget:.2f}s",
            }
        except Exception as exc:  # noqa: BLE001
            return {"online": False, "endpoint": rustdesk_url, "error": str(exc)}

    @server.tool()
    async def game_targets() -> dict[str, Any]:
        """List available Yomori channels (HSR/ZZZ/EF) and RustDesk sessions (WW)."""
        tasks = resolve_launch_tasks(root)
        yomori_status = await _probe_yomori()
        yomori_status["launch_task_configured"] = bool(tasks["yomori"])
        rd_status = await _probe_rustdesk()
        rd_status["launch_task_configured"] = bool(tasks["rustdesk"])
        return {
            "yomori": yomori_status,
            "rustdesk": rd_status,
            "configured_targets": configured_targets_summary(root),
        }

    @server.tool()
    async def game_launch(carrier: str = "yomori", wait_seconds: float = 15.0) -> dict[str, Any]:
        """Launch Yomori and/or RustDeskMCP on the interactive desktop via pre-registered Scheduled Tasks in local/profile.yaml.

        When ``carrier="all"``, Yomori and RustDeskMCP are handled sequentially and ``wait_seconds`` applies as a
        per-carrier readiness wait budget (pass ``0`` to trigger the task without waiting for readiness).
        """
        kind = carrier.strip().lower()
        if kind not in {"yomori", "rustdesk", "all"}:
            raise ValueError("carrier must be 'yomori', 'rustdesk', or 'all'")
        if isinstance(wait_seconds, bool) or not (0.0 <= float(wait_seconds) <= 60.0):
            raise ValueError("wait_seconds must be between 0 and 60")

        tasks = resolve_launch_tasks(root)
        selected = ["yomori", "rustdesk"] if kind == "all" else [kind]

        async def _launch_one(name: str) -> dict[str, Any]:
            probe_fn = _probe_yomori if name == "yomori" else _probe_rustdesk
            current = await probe_fn()
            if current.get("online"):
                return {"carrier": name, "status": "already_online", "online": True}

            task_name = tasks.get(name, "")
            if not task_name:
                flag = "--yomori-launch-task" if name == "yomori" else "--rustdesk-launch-task"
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

        results = {name: await _launch_one(name) for name in selected}
        return results[selected[0]] if len(selected) == 1 else {"carriers": results}

    @server.tool()
    async def game_observe(
        target: str = "",
        evidence_ref: str = "",
        xywh: list[int] | None = None,
        lossless: bool = False,
    ):
        """Observe a game target (e.g. '<channel>', 'yomori:<channel>', 'rustdesk:<device_id>') or archived evidence_ref.

        Full-frame previews sent to the model default to native-resolution high-quality 4:4:4 JPEG
        while keeping the exact lossless RGB frame in memory for template extraction; pass
        ``lossless=True`` or an ``xywh`` ROI for lossless PNG.
        """
        if bool(target.strip()) == bool(evidence_ref.strip()):
            raise ValueError("choose exactly one target or evidence_ref")
        if evidence_ref.strip():
            ref = evidence_ref.strip()
            record, image, _ = EvidenceStore(root).frame(ref)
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
            backend, ident = parse_target(target)
            img_obj, preview_png, source, box, full_size, win_id = await _capture_live(backend, ident, xywh)
            obs = ObservedFrame(
                image=img_obj,
                source=source,
                preview_xywh=box,
                full_size=full_size,
                captured_monotonic=time.monotonic(),
                backend=backend,
                target_id=source.get("channel_id", ident) if backend == "yomori" else ident,
                window_id=win_id,
                requested_xywh=list(xywh) if xywh is not None else None,
            )
            preview_obj = img_obj

        preview_bytes, preview_mime = encode_model_preview(
            preview_obj,
            preview_png,
            is_roi=xywh is not None,
            lossless=lossless,
            jpeg_quality=preview_jpeg_quality,
        )
        _, receipt = _store_frame(obs, preview_bytes, preview_mime)
        if not evidence_ref.strip():
            if xywh is None:
                session_stats["full_frame_observes"] += 1
                count = session_stats["full_frame_observes"]
                if count >= FULL_FRAME_ADVISORY_THRESHOLD and (
                    (count - FULL_FRAME_ADVISORY_THRESHOLD) % FULL_FRAME_ADVISORY_INTERVAL == 0
                ):
                    receipt["advisory"] = [
                        "Multiple consecutive full-frame captures; pass xywh ROI when inspecting local buttons or panels to keep context compact."
                    ]
            else:
                session_stats["full_frame_observes"] = 0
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
        obs = frames.pop(frame_id, None)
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

        with WindowLease(window_lock_dir(root), obs.window_id):
            dispatch = await _dispatch_backend_action(
                obs.backend, obs.target_id, obs.full_size, act,
                x=x, y=y, end_x=end_x, end_y=end_y, delta=delta, key=key, button=button, hold_ms=hold_ms,
            )

        session_stats["manual_acts"] += 1
        session_stats["full_frame_observes"] = 0
        advisories: list[str] = []
        manual_count = session_stats["manual_acts"]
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
            if advisories:
                summary["advisory"] = advisories
            return [TextContent(type="text", text=json.dumps(summary, ensure_ascii=False))]

        await asyncio.sleep(min(observe_after_ms, 3000) / 1000)
        img_obj, after_png, source, box, full_size, win_id = await _capture_live(obs.backend, obs.target_id, obs.requested_xywh)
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
        if frame_diff.get("comparable") and frame_diff.get("likely_no_effect"):
            session_stats["no_effect_streak"] += 1
            if session_stats["no_effect_streak"] >= NO_EFFECT_ADVISORY_THRESHOLD:
                advisories.insert(
                    0,
                    "Consecutive actions produced near-zero pixel change; stop blind retries, verify window focus, "
                    "hold_ms, or coordinates, or call game_stop.",
                )
        else:
            session_stats["no_effect_streak"] = 0
        if advisories:
            summary["advisory"] = advisories

        after_bytes, after_mime = encode_model_preview(
            img_obj,
            after_png,
            is_roi=obs.requested_xywh is not None,
            jpeg_quality=preview_jpeg_quality,
        )
        after_id, after_receipt = _store_frame(after_obs, after_bytes, after_mime)
        summary["after_frame_id"] = after_id
        summary["after_frame"] = after_receipt
        return [
            TextContent(type="text", text=json.dumps(summary, ensure_ascii=False)),
            ImageContent(type="image", mimeType=after_mime, data=base64.b64encode(after_bytes).decode("ascii")),
        ]

    @server.tool()
    async def game_stop(target: str = "") -> dict[str, Any]:
        """Emergency-stop in-flight input and release held keys on Yomori or RustDesk."""
        frames.clear()
        _reset_exploration_stats()
        if not target.strip():
            rd_results: dict[str, Any] = {}
            errors: dict[str, str] = {}
            for peer_id in list(rustdesk_sessions):
                adapter = rustdesk_sessions.pop(peer_id, None)
                if adapter is None:
                    continue
                try:
                    await adapter.stop()
                    rd_results[peer_id] = {"status": "stopped", "stopped": True}
                except Exception as exc:  # noqa: BLE001
                    rd_results[peer_id] = {"status": "failed", "stopped": False, "error": str(exc)}
                    errors[f"rustdesk:{peer_id}"] = str(exc)

            rd_confirmed = any(item["status"] == "stopped" for item in rd_results.values())
            if not rd_results:
                rd_summary: dict[str, Any] = {
                    "status": "not_active" if rustdesk_url.strip() else "not_enabled",
                    "stopped": False,
                    "sessions": {},
                }
            elif all(item["status"] == "stopped" for item in rd_results.values()):
                rd_summary = {"status": "stopped", "stopped": True, "sessions": rd_results}
            elif rd_confirmed:
                rd_summary = {"status": "partial", "stopped": False, "sessions": rd_results}
            else:
                rd_summary = {"status": "failed", "stopped": False, "sessions": rd_results}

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

            yomori_confirmed = yomori_res["status"] == "stopped"
            any_attempted = bool(rd_results) or yomori_res["status"] != "not_enabled"
            any_confirmed = rd_confirmed or yomori_confirmed
            if not any_attempted:
                overall_status = "not_enabled"
                overall_stopped = False
            elif errors:
                overall_status = "partial" if any_confirmed else "failed"
                overall_stopped = False
            else:
                overall_status = "stopped"
                overall_stopped = True
            return {
                "status": overall_status,
                "stopped": overall_stopped,
                "yomori": yomori_res,
                "rustdesk": rd_summary,
                **({"errors": errors} if errors else {}),
            }

        backend, ident = parse_target(target)
        if backend == "yomori":
            if not yomori_url.strip():
                return {"status": "not_enabled", "stopped": False, "target": f"yomori:{ident}"}
            res = await asyncio.to_thread(lambda: stop_control(ident, url=yomori_url))
            ok = res.get("stopped") is not False
            return {
                "status": "stopped" if ok else "failed",
                "stopped": ok,
                "target": f"yomori:{ident}",
                "receipt": res,
            }
        adapter = rustdesk_sessions.pop(ident, None)
        if adapter is None:
            return {
                "status": "not_active" if rustdesk_url.strip() else "not_enabled",
                "stopped": False,
                "target": f"rustdesk:{ident}",
                "active_session_found": False,
            }
        await adapter.stop()
        return {
            "status": "stopped",
            "stopped": True,
            "target": f"rustdesk:{ident}",
            "active_session_found": True,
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
        obs = _reviewed(frame_id, event, xywh)
        second_patch = None
        if verify_static_ms > 0 and obs.backend != "evidence":
            await asyncio.sleep(min(verify_static_ms, 2000) / 1000)
            second_obj, _, _, _, _, _ = await _capture_live(obs.backend, obs.target_id, xywh)
            second_patch = _frame_to_pil(second_obj)
        saved_meta = save_candidate(root, event, name, obs.image, xywh, {**obs.source, "frame_id": frame_id}, in_pack=in_pack, second_patch=second_patch)
        _reset_exploration_stats(reset_no_effect=False)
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
            obs = _reviewed(frame_id.strip(), event, search_xywh)
            result = find_template(root, event, name, obs.image, search_xywh, threshold)
            return {"frame_id": frame_id.strip(), **result}
        if evidence_ref.strip():
            record, image, _ = EvidenceStore(root).frame(evidence_ref.strip())
            if record["context"].get("event_id") not in (None, event):
                raise ValueError("evidence belongs to another event")
        else:
            backend, ident = parse_target(target)
            image, _, _, _, _, _ = await _capture_live(backend, ident, search_xywh)
        frames.clear()
        return find_template(root, event, name, image, search_xywh, threshold)

    @server.tool()
    async def event_run(
        event_id: str,
        target: str = "",
        start_node: str = "",
        max_steps: int = 0,
    ):
        """Run an event pack's fast local graph.yaml + skills/*.py; resolves target from local/profile.yaml when omitted."""
        if type(max_steps) is not int or max_steps < 0 or max_steps > 500:
            raise ValueError("max_steps must be an integer in [0, 500]")
        pkg = event_package_dir(root, event_id)
        manifest, _ = load_package(pkg)
        effective_target = target.strip()
        if not effective_target:
            configured = resolve_game_target(root, manifest.game)
            if not configured:
                raise ValueError(
                    f"target is required for {event_id}: pass target explicitly or configure "
                    f"local/profile.yaml via `uv run savemyliver setup --games {manifest.game} "
                    f"--target {manifest.game}=<channel_or_rustdesk_id>`"
                )
            effective_target = configured

        backend, ident = parse_target(effective_target)
        frames.clear()
        _reset_exploration_stats()

        resolved_target = ident
        lease_window_id = f"{backend}:{ident}"
        if backend == "yomori":
            # Fast-path: resolve canonical channelId via lightweight status query before locking,
            # so no pre-lock screenshot is ever reused for live input.
            try:
                status = await asyncio.to_thread(
                    lambda: extract_structured(call_mcp("yomori_status", {}, url=yomori_url, timeout=3.0))
                )
            except Exception:  # noqa: BLE001
                status = {}
            channels = status.get("channels") if isinstance(status, dict) else None
            if isinstance(channels, list):
                needle = ident.strip().casefold()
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
                if canonical:
                    resolved_target = str(canonical)
                    lease_window_id = f"yomori:{resolved_target}"

        lock_dir = window_lock_dir(root)
        run_state: dict[str, Any] = {
            "size": None,
            "win_id": None,
            "target": resolved_target,
            "lease_win_id": lease_window_id,
        }
        expected_res = tuple(manifest.compatibility.resolution)

        with contextlib.ExitStack() as lease_stack:
            lease_stack.enter_context(WindowLease(lock_dir, lease_window_id))

            async def _capture_full():
                img_obj, png_bytes, src, _, cur_size, cur_win_id = await _capture_live(
                    backend, run_state["target"], None,
                )
                if run_state["size"] is None:
                    if cur_win_id != run_state["lease_win_id"]:
                        # Status query did not resolve the canonical window/channel ID before locking
                        # (e.g., alias fallback). Release the alias lease, acquire the canonical lease
                        # BEFORE any input can be dispatched, and capture a fresh frame inside it.
                        lease_stack.close()
                        lease_stack.enter_context(WindowLease(lock_dir, cur_win_id))
                        run_state["lease_win_id"] = cur_win_id
                        if backend == "yomori" and src.get("channel_id"):
                            run_state["target"] = str(src["channel_id"])
                        img_obj, png_bytes, src, _, cur_size, cur_win_id = await _capture_live(
                            backend, run_state["target"], None,
                        )
                        if cur_win_id != run_state["lease_win_id"]:
                            raise RuntimeError(
                                f"canonical window identity unstable during lease acquisition "
                                f"({run_state['lease_win_id']} -> {cur_win_id})"
                            )
                    if manifest.status != "draft" and cur_size != expected_res:
                        raise RuntimeError(
                            f"target resolution {cur_size} does not match manifest compatibility {expected_res}"
                        )
                    run_state["size"] = cur_size
                    run_state["win_id"] = cur_win_id
                    if backend == "yomori" and src.get("channel_id"):
                        run_state["target"] = str(src["channel_id"])
                else:
                    if cur_size != run_state["size"] or cur_win_id != run_state["win_id"]:
                        raise RuntimeError(
                            f"target window identity or resolution changed mid-run "
                            f"({run_state['win_id']} {run_state['size']} -> {cur_win_id} {cur_size})"
                        )
                return _frame_to_pil(img_obj), png_bytes

            async def _act_fast(act: str, **kwargs):
                if run_state["size"] is None or run_state["win_id"] != run_state["lease_win_id"]:
                    raise RuntimeError("cannot dispatch action without a verified canonical window lease")
                return await _dispatch_backend_action(
                    backend, run_state["target"], run_state["size"], act, **kwargs,
                )

            result, final_img, final_png = await run_event_graph(
                root,
                event_id,
                _capture_full,
                _act_fast,
                start_node=start_node,
                max_steps=max_steps,
                max_actions=manifest.limits.max_actions,
                timeout_seconds=float(manifest.limits.timeout_seconds),
            )

        final_target = run_state["target"]
        final_win_id = run_state["win_id"] or lease_window_id
        final_obs = ObservedFrame(
            image=final_img,
            source={"backend": backend, "target": final_target, "event_id": event_id},
            preview_xywh=(0, 0, final_img.width, final_img.height),
            full_size=final_img.size,
            captured_monotonic=time.monotonic(),
            backend=backend,
            target_id=final_target,
            window_id=final_win_id,
            requested_xywh=None,
        )
        final_bytes, final_mime = encode_model_preview(
            final_img,
            final_png,
            is_roi=False,
            jpeg_quality=preview_jpeg_quality,
        )
        fid, frame_receipt = _store_frame(final_obs, final_bytes, final_mime)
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
        return [
            TextContent(type="text", text=json.dumps(result, ensure_ascii=False)),
            ImageContent(type="image", mimeType=final_mime, data=base64.b64encode(final_bytes).decode("ascii")),
        ]

    @server.tool()
    def event_context(event_id: str, query: str = "", node: str = "") -> dict[str, Any]:
        """Load an event pack's manifest, state-graph summary, templates, L1 game index, and relevant reflections."""
        pkg = event_package_dir(root, event_id)
        manifest, digest = load_package(pkg)
        graph_summary: dict[str, Any] | None = None
        if (pkg / "graph.yaml").is_file():
            _, graph = load_graph(root, event_id)
            graph_summary = {
                "entry": graph.entry,
                "candidates_always": graph.candidates_always,
                **({"max_unchanged_actions": graph.max_unchanged_actions} if graph.max_unchanged_actions > 0 else {}),
                "nodes": {
                    k: {"template": v.match.template, "action": v.action.kind, "next": v.next, "terminal": v.terminal}
                    for k, v in graph.nodes.items()
                },
            }
        tpl_dir = pkg / "templates"
        pack_templates = sorted(p.stem for p in tpl_dir.glob("*.png")) if tpl_dir.is_dir() else []
        game_index_path, game_index = _read_game_index(manifest.game)
        response: dict[str, Any] = {
            "event_id": event_id,
            "digest": digest,
            "manifest": manifest.model_dump(),
            "graph": graph_summary,
            "pack_templates": pack_templates,
            "reflections": retrieve_reflections(
                root,
                event_id,
                query=query,
                node=node,
                limit=8,
                max_chars=CONTEXT_REFLECTIONS_MAX_CHARS,
            ),
        }
        if game_index_path and game_index:
            response["game_index_path"] = game_index_path
            response["game_index"] = game_index
        return response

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
        existed_before = False
        if snapshot_frame_id.strip():
            obs = frames.get(snapshot_frame_id.strip())
            if obs is None:
                raise ValueError("unknown or expired snapshot_frame_id")
            pkg = event_package_dir(root, event_id)
            slug_name = identifier(fixture_name.strip() or f"{node or 'scene'}_{uuid.uuid4().hex[:6]}")
            rel = f"fixtures/{slug_name}.png"
            out_path = pkg / rel
            existed_before = out_path.exists()
            out_path.parent.mkdir(parents=True, exist_ok=True)
            masked = mask_uid(obs.image)
            buf = io.BytesIO()
            masked.save(buf, format="PNG")
            atomic_write(out_path, buf.getvalue())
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
            if out_path is not None and not existed_before:
                out_path.unlink(missing_ok=True)
            raise

    return server


def main(argv: list[str] | None = None) -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", required=True, type=Path)
    parser.add_argument("--yomori-url", default="")
    parser.add_argument("--rustdesk-url", default="")
    args = parser.parse_args(argv)
    import cv2  # noqa: F401

    resolved_root = args.root.resolve()
    yomori_url, rustdesk_url = resolve_endpoints(
        resolved_root,
        yomori_url=args.yomori_url or None,
        rustdesk_url=args.rustdesk_url or None,
    )
    create_server(resolved_root, yomori_url=yomori_url, rustdesk_url=rustdesk_url).run(transport="stdio")


if __name__ == "__main__":
    main()
