from __future__ import annotations

import argparse
import base64
import io
import json
import os
import urllib.error
import urllib.request
from dataclasses import asdict
from pathlib import Path
from typing import Any
from urllib.parse import urlsplit

from PIL import Image

from savemyliver.knowledge.ui_templates import CropRegion

DEFAULT_YOMORI_MCP_URL = "http://127.0.0.1:23100/mcp/"
_LOOPBACK_HOSTS = {"127.0.0.1", "localhost", "::1"}
MAX_ERROR_BODY_BYTES = 1600
MAX_MCP_RESPONSE_BYTES = 32 * 1024 * 1024
VALID_YOMORI_TASK_ACTIONS = frozenset({"list", "start", "stop", "enable", "disable"})


class _NoRedirectHandler(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        if fp is not None:
            fp.close()
        raise RuntimeError(f"MCP HTTP {code} redirect is disallowed for loopback endpoint")


_LOCAL_MCP_OPENER = urllib.request.build_opener(
    urllib.request.ProxyHandler({}),
    _NoRedirectHandler(),
)


def validate_yomori_url(url: str) -> str:
    """Validate that a Yomori MCP endpoint stays on a loopback HTTP(S) host without credentials."""
    cleaned = url.strip()
    parts = urlsplit(cleaned)
    if (
        parts.scheme not in {"http", "https"}
        or parts.hostname not in _LOOPBACK_HOSTS
        or parts.username
        or parts.password
        or parts.query
        or parts.fragment
    ):
        raise ValueError("Yomori MCP endpoint must be a loopback HTTP(S) URL without credentials/query")
    return cleaned


def build_focus_images(source: Image.Image, region: CropRegion, scale: int = 2) -> tuple[Image.Image, Image.Image]:
    region.validate(source.size)
    if scale < 1 or scale > 3:
        raise ValueError("scale must be between 1 and 3")

    native = source.crop(region.box).convert("RGB")
    scaled = native.resize((native.width * scale, native.height * scale), Image.Resampling.LANCZOS)
    return native, scaled


def call_mcp(
    name: str,
    arguments: dict[str, Any],
    *,
    url: str = DEFAULT_YOMORI_MCP_URL,
    timeout: float = 20.0,
) -> dict[str, Any]:
    return _mcp_rpc("tools/call", {"name": name, "arguments": arguments}, url=url, timeout=timeout, label=name)


def describe_endpoint(url: str, *, timeout: float = 2.0) -> dict[str, Any]:
    """Negotiate and list advertised tools, without sending any control inputs."""
    info = _mcp_rpc("initialize", {
        "protocolVersion": "2025-06-18", "capabilities": {},
        "clientInfo": {"name": "SaveMyLiver-Doctor", "version": "1"},
    }, url=url, timeout=timeout, label="initialize")
    listing = _mcp_rpc("tools/list", {}, url=url, timeout=timeout, label="tools/list")
    server = info.get("serverInfo", {})
    tools = listing.get("tools", [])
    version = server.get("version") if isinstance(server, dict) else None
    return {"version": version[:64] if isinstance(version, str) else None,
            "tools": sorted({tool["name"] for tool in tools
                             if isinstance(tool, dict) and isinstance(tool.get("name"), str)})}


def _mcp_rpc(method: str, params: dict[str, Any], *, url: str, timeout: float, label: str) -> dict[str, Any]:
    validated_url = validate_yomori_url(url)
    token = os.environ.get("YOMORI_MCP_TOKEN", "").strip()
    body = json.dumps({
        "jsonrpc": "2.0",
        "id": 1,
        "method": method,
        "params": params,
    }).encode("utf-8")
    headers = {"Content-Type": "application/json"}
    request = urllib.request.Request(validated_url, body, headers)
    if token:
        request.add_unredirected_header("Authorization", f"Bearer {token}")
    try:
        with _LOCAL_MCP_OPENER.open(request, timeout=max(0.01, float(timeout))) as response:
            raw = response.read(MAX_MCP_RESPONSE_BYTES + 1)
            if len(raw) > MAX_MCP_RESPONSE_BYTES:
                raise RuntimeError(f"MCP response exceeded {MAX_MCP_RESPONSE_BYTES} bytes for {label}")
            payload = json.loads(raw.decode("utf-8"))
    except urllib.error.HTTPError as exc:
        try:
            detail = exc.read(MAX_ERROR_BODY_BYTES).decode("utf-8", errors="replace")
        finally:
            exc.close()
        raise RuntimeError(f"MCP HTTP {exc.code} for {label}: {detail[:400]}") from exc
    except json.JSONDecodeError as exc:
        raise RuntimeError(f"MCP returned invalid JSON for {label}") from exc
    if not isinstance(payload, dict):
        raise RuntimeError(f"MCP returned non-object response for {label}")
    if "error" in payload:
        err = payload["error"]
        msg = err.get("message", "unknown error") if isinstance(err, dict) else str(err)
        raise RuntimeError(f"MCP rejected {label}: {msg}")
    result = payload.get("result")
    if not isinstance(result, dict):
        raise RuntimeError(f"MCP response has no result object for {label}")
    if result.get("isError"):
        message = next((item.get("text") for item in result.get("content", []) if isinstance(item, dict) and item.get("type") == "text"), "unknown error")
        raise RuntimeError(f"MCP rejected {label}: {message}")
    return result


def extract_structured(result: dict[str, Any]) -> dict[str, Any]:
    value = result.get("structuredContent")
    if not isinstance(value, dict):
        raise TypeError("MCP response has no structuredContent")
    return value


def connect_channel(
    channel: str = "",
    *,
    disconnect: bool = False,
    url: str = DEFAULT_YOMORI_MCP_URL,
) -> dict[str, Any]:
    payload: dict[str, Any] = {}
    if channel:
        payload["channel"] = channel
    if disconnect:
        payload["disconnect"] = True
    return extract_structured(call_mcp("yomori_connect", payload, url=url))


def disconnect_channel(channel: str = "", *, url: str = DEFAULT_YOMORI_MCP_URL) -> dict[str, Any]:
    return connect_channel(channel, disconnect=True, url=url)


def send_input(
    channel: str,
    action: str,
    *,
    url: str = DEFAULT_YOMORI_MCP_URL,
    **params: Any,
) -> dict[str, Any]:
    if not action:
        raise ValueError("action is required")
    payload: dict[str, Any] = {"action": action}
    if channel:
        payload["channel"] = channel
    for key, value in params.items():
        if value is not None:
            payload[key] = value
    return extract_structured(call_mcp("yomori_input", payload, url=url))


def stop_control(
    channel: str = "",
    *,
    stop_queue: bool = False,
    url: str = DEFAULT_YOMORI_MCP_URL,
) -> dict[str, Any]:
    payload: dict[str, Any] = {}
    if channel:
        payload["channel"] = channel
    if stop_queue:
        payload["stop_queue"] = True
    return extract_structured(call_mcp("yomori_stop", payload, url=url))


def manage_tasks(
    action: str = "list",
    *,
    channel: str = "",
    task: str = "",
    url: str = DEFAULT_YOMORI_MCP_URL,
) -> dict[str, Any]:
    """Query or control Yomori's built-in daily task queue via yomori_tasks."""
    act = action.strip().lower()
    if act not in VALID_YOMORI_TASK_ACTIONS:
        allowed = ", ".join(sorted(VALID_YOMORI_TASK_ACTIONS))
        raise ValueError(f"unsupported yomori_tasks action: {action!r} (choose from {allowed})")
    if act in {"enable", "disable"} and not task.strip():
        raise ValueError(f"task name or 1-based index is required for action={act!r}")
    payload: dict[str, Any] = {"action": act}
    if channel.strip():
        payload["channel"] = channel.strip()
    if task.strip():
        payload["task"] = task.strip()
    return extract_structured(call_mcp("yomori_tasks", payload, url=url))


def _observe_image(result: dict[str, Any]) -> tuple[bytes, dict[str, Any]]:
    image = next((item for item in result.get("content", []) if item.get("type") == "image"), None)
    text = next((item for item in result.get("content", []) if item.get("type") == "text"), None)
    if not image or not isinstance(image.get("data"), str) or image.get("mimeType") != "image/png":
        raise RuntimeError("MCP response did not contain a PNG frame")
    metadata = json.loads(text["text"]) if text and isinstance(text.get("text"), str) else {}
    return base64.b64decode(image["data"], validate=True), metadata


def observe_channel(
    channel: str = "",
    *,
    xywh: list[int] | tuple[int, int, int, int] | None = None,
    url: str = DEFAULT_YOMORI_MCP_URL,
) -> tuple[bytes, dict[str, Any]]:
    payload: dict[str, Any] = {}
    if channel:
        payload["channel"] = channel
    if xywh is not None:
        payload["xywh"] = list(xywh)
    return _observe_image(call_mcp("yomori_screenshot", payload, url=url))


def capture_and_save(
    channel_id: str,
    output_dir: Path,
    region: CropRegion,
    scale: int = 2,
    *,
    url: str = DEFAULT_YOMORI_MCP_URL,
) -> dict[str, Any]:
    status = extract_structured(call_mcp("yomori_status", {}, url=url))
    needle = channel_id.strip().casefold()
    channel = next(
        (
            item for item in status.get("channels", [])
            if str(item.get("id", "")).casefold() == needle
            or str(item.get("name", "")).casefold() == needle
            or str(item.get("user", "")).casefold() == needle
        ),
        None,
    )
    if channel is None:
        raise RuntimeError(f"Yomori channel not found: {channel_id}")
    if channel.get("state") != "Connected":
        raise RuntimeError(f"Yomori channel is not connected: {channel.get('state', 'unknown')}")

    resolved_id = str(channel.get("id", channel_id))
    raw, source_metadata = observe_channel(resolved_id, url=url)
    output_dir.mkdir(parents=True, exist_ok=True)
    full_path = output_dir / "full.png"
    full_path.write_bytes(raw)

    with Image.open(io.BytesIO(raw)) as opened:
        source = opened.convert("RGB")
        if source.size != (int(source_metadata.get("width", 0)), int(source_metadata.get("height", 0))):
            raise RuntimeError("PNG dimensions disagree with MCP metadata")
        if source.size != (int(channel.get("width", 0)), int(channel.get("height", 0))):
            raise RuntimeError("PNG dimensions disagree with channel status")
        native, scaled = build_focus_images(source, region, scale)
        native_path = output_dir / "focus.png"
        scaled_path = output_dir / f"focus-{scale}x.png"
        native.save(native_path, format="PNG")
        scaled.save(scaled_path, format="PNG")

    metadata = {
        "channelId": resolved_id,
        "source": {
            "width": source.width,
            "height": source.height,
            "capturedAt": source_metadata.get("capturedAt"),
            "capturedAtMs": source_metadata.get("capturedAtMs"),
            "frameSeq": source_metadata.get("frameSeq"),
            "clientMode": source_metadata.get("clientMode"),
            "state": source_metadata.get("state"),
            "pngBytes": len(raw),
        },
        "crop": asdict(region),
        "focus": {
            "nativeWidth": native.width,
            "nativeHeight": native.height,
            "scaledWidth": scaled.width,
            "scaledHeight": scaled.height,
            "scale": scale,
            "resampling": "LANCZOS",
            "detailWarning": "scaled pixels are interpolated and add no source detail",
        },
        "files": {
            "full": str(full_path),
            "focus": str(native_path),
            "scaledFocus": str(scaled_path),
        },
    }
    (output_dir / "metadata.json").write_text(json.dumps(metadata, ensure_ascii=False, indent=2), encoding="utf-8")
    return metadata


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(description="Capture a Yomori frame and create a coordinate-preserving focus crop.")
    parser.add_argument("--channel-id", required=True, help="Channel ID, display name, or Windows user.")
    parser.add_argument("--output-dir", required=True, type=Path)
    parser.add_argument("--crop", required=True, nargs=4, type=int, metavar=("X", "Y", "WIDTH", "HEIGHT"))
    parser.add_argument("--scale", default=2, type=int, choices=(1, 2, 3))
    parser.add_argument("--url", default=DEFAULT_YOMORI_MCP_URL, help="Yomori local MCP URL.")
    return parser


def main(argv: list[str] | None = None) -> int:
    args = build_parser().parse_args(argv)
    region = CropRegion(*args.crop)
    metadata = capture_and_save(args.channel_id, args.output_dir, region, args.scale, url=args.url)
    print(json.dumps(metadata, ensure_ascii=False))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
