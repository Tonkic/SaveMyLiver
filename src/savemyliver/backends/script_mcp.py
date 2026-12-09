"""Per-game loopback Streamable HTTP client and raw-input filter for upstream script MCP servers."""

from __future__ import annotations

import asyncio
import re
from collections.abc import AsyncIterator
from contextlib import asynccontextmanager
from typing import Any

import httpx

from savemyliver.catalog.profile import validate_optional_loopback_url

MAX_SCRIPT_MCP_RESPONSE_BYTES = 8 * 1024 * 1024  # 8 MiB hard cap per uncompressed HTTP response

# Known low-level screenshot / pointer / keyboard / generic-operator tools in upstream
# script MCP servers (e.g. SRA, OneDragon) that overlap with SaveMyLiver's guarded
# game_observe / game_act / event_run pipeline.
RAW_TOOL_EXACT_NAMES = frozenset({
    # StarRailAssistant (SRAServer/mcp/server.py)
    "sra_screenshot",
    "sra_click_point",
    "sra_scroll",
    "sra_press_key",
    "sra_hold_key",
    "sra_operator_call",
    "sra_playsage_observe",
    "sra_playsage_step",
    "sra_playsage_ui_step",
    "sra_playsage_ui_drag",
    # ZenlessZoneZero-OneDragon (zzz_od/backend/mcp/app.py)
    "capture_game_screen",
    "click_game",
    "key_tap",
    "drag",
    "input_text",
})

_RAW_SINGLE_TOKENS = frozenset({
    "screenshot",
    "screencap",
    "click",
    "clicks",
    "mousedown",
    "mouseup",
    "mousemove",
    "drag",
    "swipe",
    "scroll",
    "wheel",
    "keypress",
    "keydown",
    "keyup",
    "typewrite",
})

_TOKEN_SPLIT_RE = re.compile(r"[_\-./:\s]+")
_CAMEL_RE = re.compile(r"(?<=[a-z0-9])(?=[A-Z])")


def validate_script_mcp_url(url: str) -> str:
    """Validate an optional per-game script MCP URL (reuses profile's loopback validator)."""
    return validate_optional_loopback_url(url, label="Script MCP endpoint")


def _tokenize_tool_name(name: str) -> tuple[str, ...]:
    expanded = _CAMEL_RE.sub("_", name.strip())
    return tuple(tok.lower() for tok in _TOKEN_SPLIT_RE.split(expanded) if tok)


def is_raw_input_or_capture_tool(name: str) -> bool:
    """Return True if an upstream script MCP tool is a low-level capture or input primitive."""
    normalized = name.strip().lower()
    if not normalized:
        return False
    if normalized in RAW_TOOL_EXACT_NAMES:
        return True
    tokens = _tokenize_tool_name(name)
    token_set = set(tokens)
    if token_set & _RAW_SINGLE_TOKENS:
        return True
    if "capture" in token_set and bool(token_set & {"screen", "frame", "desktop", "window"}):
        return True
    if "grab" in token_set and bool(token_set & {"screen", "frame", "desktop"}):
        return True
    if "mouse" in token_set and bool(token_set & {"move", "down", "up", "press", "release", "point", "button"}):
        return True
    if "key" in token_set and bool(token_set & {"press", "down", "up", "tap", "hold", "send", "input"}):
        return True
    if "keys" in token_set and bool(token_set & {"press", "send", "input"}):
        return True
    if "text" in token_set and bool(token_set & {"input", "type", "send"}):
        return True
    if "desktop" in token_set and "input" in token_set:
        return True
    if "send" in token_set and "input" in token_set:
        return True
    return False


def is_tool_read_only(tool_meta: dict[str, Any] | None) -> bool:
    """Conservatively treat tools as mutating unless standard MCP annotations set readOnlyHint=True."""
    if not isinstance(tool_meta, dict):
        return False
    ann = tool_meta.get("annotations")
    if isinstance(ann, dict):
        return ann.get("readOnlyHint") is True
    return False


class _BoundedByteStream(httpx.AsyncByteStream):
    def __init__(self, inner: httpx.AsyncByteStream, limit: int) -> None:
        self._inner = inner
        self._limit = limit
        self._seen = 0

    async def __aiter__(self) -> AsyncIterator[bytes]:
        async for chunk in self._inner:
            self._seen += len(chunk)
            if self._seen > self._limit:
                raise RuntimeError(f"Script MCP response exceeded {self._limit} bytes")
            yield chunk

    async def aclose(self) -> None:
        await self._inner.aclose()


class _GuardedLoopbackTransport(httpx.AsyncHTTPTransport):
    """Enforce no-redirect and bounded response bytes at the httpx transport layer."""

    def __init__(self, max_bytes: int) -> None:
        super().__init__(retries=0)
        self._max_bytes = max_bytes

    async def handle_async_request(self, request: httpx.Request) -> httpx.Response:
        validate_script_mcp_url(str(request.url))
        request.headers["accept-encoding"] = "identity"
        response = await super().handle_async_request(request)
        if 300 <= response.status_code < 400:
            await response.aclose()
            raise RuntimeError(f"Script MCP HTTP {response.status_code} redirect is disallowed for loopback endpoint")
        encoding = response.headers.get("content-encoding", "").strip().lower()
        if encoding and encoding != "identity":
            await response.aclose()
            raise RuntimeError(
                f"Script MCP compressed Content-Encoding {encoding!r} is disallowed on loopback endpoint"
            )
        raw_cl = response.headers.get("content-length")
        if raw_cl is not None:
            try:
                declared = int(raw_cl)
            except ValueError:
                declared = 0
            if declared > self._max_bytes:
                await response.aclose()
                raise RuntimeError(f"Script MCP response exceeded {self._max_bytes} bytes")
        response.stream = _BoundedByteStream(response.stream, self._max_bytes)
        return response


@asynccontextmanager
async def script_mcp_session(url: str, *, timeout: float = 10.0):
    """Open a bounded, loopback-only Streamable HTTP MCP ClientSession."""
    validated = validate_script_mcp_url(url)
    if not validated:
        raise ValueError("Script MCP endpoint URL is empty")
    from mcp import ClientSession
    from mcp.client.streamable_http import streamable_http_client

    budget = max(0.5, float(timeout))
    transport = _GuardedLoopbackTransport(MAX_SCRIPT_MCP_RESPONSE_BYTES)
    http_client = httpx.AsyncClient(
        transport=transport,
        follow_redirects=False,
        trust_env=False,
        timeout=httpx.Timeout(budget, read=budget),
    )
    try:
        async with http_client:
            async with (
                streamable_http_client(validated, http_client=http_client) as (read, write, _),
                ClientSession(read, write) as session,
            ):
                await asyncio.wait_for(session.initialize(), timeout=budget)
                yield session
    except BaseExceptionGroup as group:
        leaf: BaseException = group
        while isinstance(leaf, BaseExceptionGroup) and len(leaf.exceptions) == 1:
            leaf = leaf.exceptions[0]
        if leaf is not group:
            raise leaf from None
        raise


async def _fetch_all_tools(session: Any, *, timeout: float) -> list[dict[str, Any]]:
    tools: list[dict[str, Any]] = []
    cursor = None
    seen: set[str] = set()
    while True:
        result = await asyncio.wait_for(session.list_tools(cursor=cursor), timeout=timeout)
        tools.extend(tool.model_dump(mode="json") for tool in result.tools)
        cursor = result.nextCursor
        if cursor is None:
            return tools
        if cursor in seen:
            raise ValueError("Script MCP tools/list repeated a pagination cursor")
        seen.add(cursor)


def _compact_tool_entry(raw: dict[str, Any]) -> dict[str, Any]:
    return {
        "name": str(raw.get("name", "")),
        "description": str(raw.get("description") or ""),
        "inputSchema": raw.get("inputSchema") or {"type": "object", "properties": {}},
        "read_only": is_tool_read_only(raw),
    }


def format_script_mcp_error(exc: BaseException) -> str:
    """Extract a readable leaf error message, unwrapping anyio/asyncio ExceptionGroups."""
    cur: BaseException = exc
    while isinstance(cur, BaseExceptionGroup) and cur.exceptions:
        cur = cur.exceptions[0]
    return f"{type(cur).__name__}: {cur}"


async def list_script_tools(
    url: str,
    *,
    allow_raw_input: bool = False,
    timeout: float = 5.0,
) -> dict[str, Any]:
    """Connect to a game's loopback script MCP and return filtered high-level tools."""
    validated = validate_script_mcp_url(url)
    if not validated:
        return {"configured": False, "online": False, "tools": [], "filtered_tools": []}
    budget = max(0.5, float(timeout))
    async with asyncio.timeout(budget):
        async with script_mcp_session(validated, timeout=budget) as session:
            raw_tools = await _fetch_all_tools(session, timeout=budget)
    allowed: list[dict[str, Any]] = []
    filtered: list[str] = []
    for item in raw_tools:
        name = str(item.get("name", "")).strip()
        if not name:
            continue
        if not allow_raw_input and is_raw_input_or_capture_tool(name):
            filtered.append(name)
            continue
        allowed.append(_compact_tool_entry(item))
    return {
        "configured": True,
        "online": True,
        "endpoint": validated,
        "allow_raw_input": allow_raw_input,
        "tools": allowed,
        "filtered_tools": sorted(filtered),
    }


def _summarize_tool_result(result: Any) -> dict[str, Any]:
    blocks: list[dict[str, Any]] = []
    for item in getattr(result, "content", []) or []:
        kind = getattr(item, "type", None)
        if kind == "text":
            blocks.append({"type": "text", "text": str(getattr(item, "text", ""))})
        elif kind in {"image", "audio"}:
            data = str(getattr(item, "data", ""))
            blocks.append({
                "type": kind,
                "mime_type": str(getattr(item, "mimeType", "application/octet-stream")),
                "base64_bytes": len(data),
                "omitted": True,
                "note": "Binary media payload omitted from script MCP bridge; use SaveMyLiver game_observe for 1080p frames.",
            })
        elif kind == "resource":
            res_obj = getattr(item, "resource", None)
            blob = getattr(res_obj, "blob", None) if res_obj is not None else None
            if isinstance(blob, str):
                blocks.append({
                    "type": "resource",
                    "uri": str(getattr(res_obj, "uri", "")),
                    "mime_type": str(getattr(res_obj, "mimeType", "application/octet-stream")),
                    "base64_bytes": len(blob),
                    "omitted": True,
                    "note": "Binary resource blob omitted from script MCP bridge; use SaveMyLiver game_observe for 1080p frames.",
                })
            else:
                dumped = item.model_dump(mode="json") if hasattr(item, "model_dump") else {"type": str(kind)}
                blocks.append(dumped)
        else:
            dumped = item.model_dump(mode="json") if hasattr(item, "model_dump") else {"type": str(kind)}
            blocks.append(dumped)
    out: dict[str, Any] = {
        "is_error": bool(getattr(result, "isError", False)),
        "content": blocks,
    }
    structured = getattr(result, "structuredContent", None)
    if structured is not None:
        out["structured"] = structured
    return out


async def inspect_and_call_script_tool(
    url: str,
    tool_name: str,
    arguments: dict[str, Any] | None = None,
    *,
    allow_raw_input: bool = False,
    timeout: float = 30.0,
    on_before_mutating_call: Any = None,
) -> dict[str, Any]:
    """Validate, optionally guard with a lease callback, and invoke one tool on a game's script MCP."""
    validated = validate_script_mcp_url(url)
    if not validated:
        raise ValueError("Script MCP endpoint URL is empty")
    clean_tool = tool_name.strip()
    if not clean_tool:
        raise ValueError("tool name is required")
    if not allow_raw_input and is_raw_input_or_capture_tool(clean_tool):
        raise ValueError(
            f"tool {clean_tool!r} is blocked as a low-level input/capture primitive; "
            "use SaveMyLiver game_observe/game_act/event_run instead "
            "(or set script_mcp_allow_raw_input: true for this game in local/profile.yaml)"
        )
    args = arguments if arguments is not None else {}
    if not isinstance(args, dict):
        raise ValueError("arguments must be a JSON object")

    budget = max(1.0, float(timeout))
    async with asyncio.timeout(budget):
        async with script_mcp_session(validated, timeout=budget) as session:
            raw_tools = await _fetch_all_tools(session, timeout=min(budget, 5.0))
            matched = next((t for t in raw_tools if str(t.get("name", "")).strip() == clean_tool), None)
            if matched is None:
                available = sorted(
                    str(t.get("name", "")).strip()
                    for t in raw_tools
                    if str(t.get("name", "")).strip()
                    and (allow_raw_input or not is_raw_input_or_capture_tool(str(t.get("name", ""))))
                )
                raise ValueError(f"unknown script MCP tool {clean_tool!r}; available: {available}")
            read_only = is_tool_read_only(matched)
            if not read_only and on_before_mutating_call is not None:
                guard = on_before_mutating_call()
                if hasattr(guard, "__aenter__"):
                    async with guard:
                        res = await asyncio.wait_for(session.call_tool(clean_tool, args), timeout=budget)
                else:
                    with guard:
                        res = await asyncio.wait_for(session.call_tool(clean_tool, args), timeout=budget)
            else:
                res = await asyncio.wait_for(session.call_tool(clean_tool, args), timeout=budget)
    summary = _summarize_tool_result(res)
    summary["tool"] = clean_tool
    summary["read_only"] = read_only
    return summary
