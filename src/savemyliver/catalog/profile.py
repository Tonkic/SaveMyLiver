"""Local per-device game and script profile (stored in gitignored local/profile.yaml)."""

from __future__ import annotations

import os
import re
from pathlib import Path
from typing import Literal
from urllib.parse import urlsplit

import yaml
from pydantic import BaseModel, ConfigDict, Field, field_validator

from savemyliver.knowledge.evidence import atomic_write

GameId = Literal["hsr", "zzz", "ef", "ww"]
BackendKind = Literal["yomori"]

DEFAULT_YOMORI_URL = "http://127.0.0.1:23100/mcp/"
_LOOPBACK_HOSTS = frozenset({"127.0.0.1", "localhost", "::1"})
_SAFE_TASK_NAME_RE = re.compile(r"^[A-Za-z0-9_.\-\\]{1,128}$")


def validate_optional_loopback_url(url: str, *, label: str = "MCP endpoint") -> str:
    """Validate an optional loopback HTTP(S) URL (empty string allowed)."""
    cleaned = url.strip()
    if not cleaned:
        return ""
    parts = urlsplit(cleaned)
    try:
        _ = parts.port
    except ValueError as exc:
        raise ValueError(f"{label} has an invalid port") from exc
    if (
        parts.scheme not in {"http", "https"}
        or parts.hostname not in _LOOPBACK_HOSTS
        or parts.username
        or parts.password
        or parts.query
        or parts.fragment
    ):
        raise ValueError(f"{label} must be a loopback HTTP(S) URL without credentials/query")
    return cleaned


def validate_launch_task_name(name: str) -> str:
    """Validate an optional Windows Scheduled Task name (reject shell metacharacters & traversal)."""
    cleaned = name.strip()
    if not cleaned:
        return ""
    if ".." in cleaned or not _SAFE_TASK_NAME_RE.fullmatch(cleaned):
        raise ValueError(
            f"Invalid scheduled task name {name!r}: only letters, digits, '_', '-', '.', and '\\' (max 128 chars, no '..') are allowed"
        )
    return cleaned

GAME_CATALOG: dict[GameId, dict[str, str]] = {
    "hsr": {
        "name": "崩坏：星穹铁道",
        "backend": "yomori",
        "default_target": "yomori:<channel>",
        "default_daily_script": "sra",
        "yomori_script_id": "sra",
        "third_party_dir": "third_party/SRA",
        "upstream_url": "https://github.com/Shasnow/StarRailAssistant",
    },
    "zzz": {
        "name": "绝区零",
        "backend": "yomori",
        "default_target": "yomori:<channel>",
        "default_daily_script": "onedragon",
        "yomori_script_id": "zzz",
        "third_party_dir": "third_party/OneDragon",
        "upstream_url": "https://github.com/OneDragon-Anything/ZenlessZoneZero-OneDragon",
    },
    "ef": {
        "name": "明日方舟：终末地",
        "backend": "yomori",
        "default_target": "yomori:<channel>",
        "default_daily_script": "ok-ef",
        "yomori_script_id": "okef",
        "third_party_dir": "third_party/OK-EF",
        "upstream_url": "https://github.com/AliceJump/ok-end-field",
    },
    "ww": {
        "name": "鸣潮",
        "backend": "yomori",
        "default_target": "yomori:<channel>",
        "default_daily_script": "okww-dualpc",
        "yomori_script_id": "",
        "third_party_dir": "third_party/OKWW-DualPC",
        "upstream_url": "https://github.com/xueyuannnn/okww-dualpc",
    },
}

YOMORI_RELEASE_URL = "https://gitee.com/AITNR/Yomori/releases"


class EndpointsConfig(BaseModel):
    model_config = ConfigDict(extra="forbid")

    yomori_url: str = DEFAULT_YOMORI_URL
    yomori_launch_task: str = ""

    @field_validator("yomori_launch_task")
    @classmethod
    def _check_task_name(cls, value: str) -> str:
        return validate_launch_task_name(value)


class GameProfileEntry(BaseModel):
    model_config = ConfigDict(extra="forbid")

    enabled: bool = True
    backend: BackendKind
    target: str
    channel_id: str = ""
    daily_script: str = "none"
    daily_task_ref: str = ""
    game_exe: str = ""
    script_config: str = ""
    script_mcp_url: str = ""
    script_mcp_allow_raw_input: bool = False

    @field_validator("target", "channel_id")
    @classmethod
    def _validate_binding(cls, value: str) -> str:
        if not is_placeholder_target(value):
            channel_name(value)
        return value

    @field_validator("script_mcp_url")
    @classmethod
    def _check_script_mcp_url(cls, value: str) -> str:
        return validate_optional_loopback_url(value, label="script_mcp_url")


class UserProfile(BaseModel):
    model_config = ConfigDict(extra="forbid")

    version: int = 1
    endpoints: EndpointsConfig = Field(default_factory=EndpointsConfig)
    games: dict[GameId, GameProfileEntry] = Field(default_factory=dict)


def local_dir(root: Path) -> Path:
    return root / "local"


def profile_path(root: Path) -> Path:
    return local_dir(root) / "profile.yaml"


def legacy_profile_path(root: Path) -> Path:
    return root / "runs" / "profile.yaml"


def active_profile_path(root: Path) -> Path:
    primary = profile_path(root)
    if primary.is_file():
        return primary
    legacy = legacy_profile_path(root)
    if legacy.is_file():
        return legacy
    return primary


def channel_name(target: str) -> str:
    prefix, sep, name = target.strip().partition(":")
    if sep and prefix.strip().lower() != "yomori":
        raise ValueError("Expected a Yomori channel or yomori:<channel>")
    channel = name.strip() if sep else prefix
    if is_placeholder_target(channel):
        raise ValueError("yomori:<channel> requires a channel")
    return channel


def is_placeholder_target(target: str) -> bool:
    stripped = target.strip()
    return not stripped or ("<" in stripped and ">" in stripped)


def load_profile(root: Path) -> UserProfile | None:
    path = active_profile_path(root)
    if not path.is_file():
        return None
    raw = yaml.safe_load(path.read_text(encoding="utf-8")) or {}
    if isinstance(raw, dict):
        endpoints = raw.get("endpoints")
        if isinstance(endpoints, dict):
            endpoints.pop("rustdesk_url", None)
            endpoints.pop("rustdesk_launch_task", None)
        games = raw.get("games")
        if isinstance(games, dict):
            for entry in games.values():
                if isinstance(entry, dict) and (entry.get("backend") == "rustdesk" or
                        str(entry.get("target", "")).strip().lower().startswith("rustdesk:")):
                    entry.update(backend="yomori", target="yomori:<channel>", channel_id="")
    return UserProfile.model_validate(raw)


def save_profile(root: Path, profile: UserProfile) -> Path:
    path = profile_path(root)
    path.parent.mkdir(parents=True, exist_ok=True)
    (local_dir(root) / "scripts").mkdir(parents=True, exist_ok=True)
    rendered = yaml.safe_dump(profile.model_dump(mode="json"), allow_unicode=True, sort_keys=False)
    atomic_write(path, rendered.encode("utf-8"))
    return path


def resolve_game_target(root: Path, game_id: str) -> str | None:
    """Return the configured concrete target for a game, or None if unset/placeholder."""
    profile = load_profile(root)
    if profile is None:
        return None
    key = game_id.strip().lower()
    entry = profile.games.get(key)  # type: ignore[arg-type]
    if entry is None or not entry.enabled:
        return None
    if not is_placeholder_target(entry.target):
        return entry.target.strip()
    if entry.backend == "yomori" and entry.channel_id.strip():
        return f"yomori:{entry.channel_id.strip()}"
    return None


def resolve_game_channel_id(root: Path, game_id: str) -> str:
    """Return the optional configured Yomori channel_id for a game, or empty string."""
    try:
        profile = load_profile(root)
    except (OSError, ValueError, yaml.YAMLError):
        return ""
    if profile is None:
        return ""
    key = game_id.strip().lower()
    entry = profile.games.get(key)  # type: ignore[arg-type]
    if entry is None or not entry.enabled:
        return ""
    return entry.channel_id.strip()


def resolve_script_mcp(root: Path, game_id: str) -> tuple[str, bool]:
    """Return (script_mcp_url, allow_raw_input) for a game, or ('', False) if unset/disabled."""
    key = game_id.strip().lower()
    if key not in GAME_CATALOG:
        raise ValueError(f"Unsupported game id: {game_id!r} (choose from {', '.join(GAME_CATALOG)})")
    try:
        profile = load_profile(root)
    except (OSError, ValueError, yaml.YAMLError):
        return "", False
    if profile is None:
        return "", False
    entry = profile.games.get(key)  # type: ignore[arg-type]
    if entry is None or not entry.enabled:
        return "", False
    return entry.script_mcp_url.strip(), bool(entry.script_mcp_allow_raw_input)


def resolve_launch_tasks(root: Path) -> dict[str, str]:
    """Return validated scheduled task names configured in local/profile.yaml for each carrier."""
    try:
        profile = load_profile(root)
    except (OSError, ValueError, yaml.YAMLError):
        return {"yomori": ""}
    if profile is None:
        return {"yomori": ""}
    return {
        "yomori": profile.endpoints.yomori_launch_task,
    }


def resolve_yomori_url(
    root: Path,
    *,
    yomori_url: str | None = None,
) -> str:
    """Resolve MCP endpoints with precedence: explicit arg > env var > local profile > default."""
    profile: UserProfile | None = None
    try:
        profile = load_profile(root)
    except (OSError, ValueError, yaml.YAMLError):
        profile = None
    eff_yomori = (
        (yomori_url or "").strip()
        or os.environ.get("SAVEMYLIVER_YOMORI_URL", "").strip()
        or (profile.endpoints.yomori_url.strip() if profile else "")
        or DEFAULT_YOMORI_URL
    )
    return eff_yomori


def parse_game_overrides(items: list[str], *, flag: str, allow_empty: bool = False) -> dict[str, str]:
    """Parse repeatable GAME=VALUE CLI flags without silently dropping typos."""
    parsed: dict[str, str] = {}
    for raw in items:
        if "=" not in raw:
            raise ValueError(f"{flag} expects GAME=VALUE, got {raw!r}")
        game, value = raw.split("=", 1)
        code = game.strip().lower()
        val = value.strip()
        if code not in GAME_CATALOG:
            raise ValueError(f"{flag} references unsupported game {code!r} (choose from {', '.join(GAME_CATALOG)})")
        if not val and not allow_empty:
            raise ValueError(f"{flag} has empty value for {code!r}")
        parsed[code] = val
    return parsed


def build_profile(
    games: list[str],
    *,
    enable_daily: bool = True,
    daily_overrides: dict[str, str] | None = None,
    target_overrides: dict[str, str] | None = None,
    channel_id_overrides: dict[str, str] | None = None,
    game_exe_overrides: dict[str, str] | None = None,
    script_config_overrides: dict[str, str] | None = None,
    script_mcp_overrides: dict[str, str] | None = None,
    script_mcp_allow_raw_games: list[str] | None = None,
    yomori_url: str = DEFAULT_YOMORI_URL,
    yomori_launch_task: str = "",
) -> UserProfile:
    selected: list[GameId] = []
    for raw in games:
        for item in raw.split(","):
            code = item.strip().lower()
            if not code:
                continue
            if code not in GAME_CATALOG:
                raise ValueError(f"Unsupported game id: {code!r} (choose from {', '.join(GAME_CATALOG)})")
            if code not in selected:
                selected.append(code)  # type: ignore[arg-type]
    if not selected:
        raise ValueError("Specify at least one game (hsr, zzz, ef, ww)")

    selected_set = set(selected)
    daily_map = daily_overrides or {}
    target_map = target_overrides or {}
    channel_id_map = channel_id_overrides or {}
    game_exe_map = game_exe_overrides or {}
    script_config_map = script_config_overrides or {}
    script_mcp_map = script_mcp_overrides or {}
    allow_raw_set: set[str] = set()
    for raw in script_mcp_allow_raw_games or []:
        code = raw.strip().lower()
        if code not in GAME_CATALOG:
            raise ValueError(f"--allow-script-raw-input references unsupported game {code!r}")
        if code not in selected_set:
            raise ValueError(f"--allow-script-raw-input specified for unselected game(s): {code}")
        allow_raw_set.add(code)

    for flag, mapping in (
        ("--daily", daily_map),
        ("--target", target_map),
        ("--channel-id", channel_id_map),
        ("--game-exe", game_exe_map),
        ("--script-config", script_config_map),
        ("--script-mcp", script_mcp_map),
    ):
        unselected = sorted(k for k in mapping if k not in selected_set)
        if unselected:
            raise ValueError(f"{flag} specified for unselected game(s): {', '.join(unselected)}")

    entries: dict[GameId, GameProfileEntry] = {}
    for code in selected:
        meta = GAME_CATALOG[code]
        daily = daily_map.get(code, meta["default_daily_script"] if enable_daily else "none").strip().lower()
        allowed_scripts = {"none", meta["default_daily_script"]}
        if daily not in allowed_scripts:
            raise ValueError(
                f"Unsupported daily script {daily!r} for {code} (allowed: {', '.join(sorted(allowed_scripts))})"
            )
        target = target_map.get(code, meta["default_target"]).strip()
        if not target:
            raise ValueError(f"Empty target for {code}")
        raw_mcp = script_mcp_map.get(code, "").strip()
        if raw_mcp.lower() == "none":
            raw_mcp = ""
        entries[code] = GameProfileEntry(
            enabled=True,
            backend=meta["backend"],  # type: ignore[arg-type]
            target=target,
            channel_id=channel_id_map.get(code, "").strip(),
            daily_script=daily,
            game_exe=game_exe_map.get(code, "").strip(),
            script_config=script_config_map.get(code, "").strip(),
            script_mcp_url=raw_mcp,
            script_mcp_allow_raw_input=code in allow_raw_set,
        )
    return UserProfile(
        endpoints=EndpointsConfig(
            yomori_url=yomori_url.strip() or DEFAULT_YOMORI_URL,
            yomori_launch_task=validate_launch_task_name(yomori_launch_task),
        ),
        games=entries,
    )


def configured_targets_summary(root: Path) -> dict[str, dict[str, object]]:
    """Summarize enabled per-game targets for MCP discovery (safe on missing/invalid YAML)."""
    try:
        profile = load_profile(root)
    except (OSError, ValueError, yaml.YAMLError):
        return {}
    if profile is None:
        return {}
    return {
        gid: {
            "backend": entry.backend,
            "target": entry.target,
            "target_configured": not is_placeholder_target(entry.target),
            "channel_id": entry.channel_id,
            "daily_script": entry.daily_script,
            "script_mcp_configured": bool(entry.script_mcp_url.strip()),
            "script_mcp_url": entry.script_mcp_url.strip(),
            "script_mcp_allow_raw_input": bool(entry.script_mcp_allow_raw_input),
        }
        for gid, entry in profile.games.items()
        if entry.enabled
    }


def inspect_profile_readiness(root: Path, profile: UserProfile | None) -> dict[str, object]:
    current_path = active_profile_path(root)
    if profile is None:
        return {
            "configured": False,
            "profile_path": str(profile_path(root)),
            "local_dir": str(local_dir(root)),
            "hint": (
                "Optional when verifying channels via game_targets + game_observe and passing explicit targets. "
                "To bind per-game targets, launch tasks, or script MCPs, run "
                "`uv run savemyliver setup --games hsr,zzz --target hsr=<channel> --target zzz=<channel>`."
            ),
        }
    enabled_games = [gid for gid, entry in profile.games.items() if entry.enabled]
    carriers = sorted({profile.games[gid].backend for gid in enabled_games})
    unset_targets = [gid for gid in enabled_games if is_placeholder_target(profile.games[gid].target)]
    checks: list[dict[str, object]] = []
    if "yomori" in carriers:
        checks.append(
            {
                "component": "yomori",
                "type": "carrier",
                "endpoint": profile.endpoints.yomori_url,
                "local_clone_present": (root / "third_party" / "Yomori").is_dir(),
                "install_hint": (
                    f"Reuse Yomori or verify the latest stable setup.exe from Gitee ({YOMORI_RELEASE_URL}) and enable "
                    "Settings -> Developer -> Local MCP Server."
                ),
            }
        )
    for gid in enabled_games:
        entry = profile.games[gid]
        if entry.daily_script and entry.daily_script != "none":
            meta = GAME_CATALOG[gid]
            rel_dir = meta["third_party_dir"]
            clone_present = (root / rel_dir).is_dir()
            checks.append(
                {
                    "component": entry.daily_script,
                    "game": gid,
                    "type": "daily_script",
                    "path": rel_dir,
                    "present": clone_present,
                    "source_clone_present": clone_present,
                    "yomori_managed_recommended": gid != "ww",
                    **(
                        {"yomori_script_id": meta["yomori_script_id"]}
                        if entry.backend == "yomori" and meta.get("yomori_script_id")
                        else {}
                    ),
                    "script_mcp_configured": bool(entry.script_mcp_url.strip()),
                    "script_mcp_url": entry.script_mcp_url.strip(),
                    "script_config": entry.script_config,
                    "script_config_present": bool(
                        entry.script_config and (
                            Path(entry.script_config).is_file()
                            if Path(entry.script_config).is_absolute()
                            else (root / entry.script_config).is_file()
                        )
                    ),
                    "upstream_url": meta["upstream_url"],
                    "install_hint": (
                        "Recommended: install and orchestrate via Yomori's built-in script catalog "
                        "(accessible through SaveMyLiver daily_tasks); cloning third_party/ is optional."
                        if gid != "ww"
                        else "Run OKWW-DualPC locally against the configured Yomori channel."
                    ),
                }
            )
    script_mcps = {
        gid: {
            "configured": bool(profile.games[gid].script_mcp_url.strip()),
            "url": profile.games[gid].script_mcp_url.strip(),
            "allow_raw_input": bool(profile.games[gid].script_mcp_allow_raw_input),
        }
        for gid in enabled_games
    }
    return {
        "configured": True,
        "profile_path": str(current_path),
        "using_legacy_path": current_path == legacy_profile_path(root),
        "local_dir": str(local_dir(root)),
        "enabled_games": enabled_games,
        "unset_targets": unset_targets,
        "required_carriers": carriers,
        "endpoints": profile.endpoints.model_dump(mode="json"),
        "script_mcps": script_mcps,
        "checks": checks,
    }
