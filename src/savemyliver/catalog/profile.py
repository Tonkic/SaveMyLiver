"""Local per-device game and script profile (stored in gitignored runs/profile.yaml)."""

from __future__ import annotations

from pathlib import Path
from typing import Literal

import yaml
from pydantic import BaseModel, Field

GameId = Literal["hsr", "zzz", "ef", "ww"]
BackendKind = Literal["yomori", "rustdesk"]

GAME_CATALOG: dict[GameId, dict[str, str]] = {
    "hsr": {
        "name": "崩坏：星穹铁道",
        "backend": "yomori",
        "default_target": "Gamer2",
        "default_daily_script": "sra",
        "third_party_dir": "third_party/SRA",
        "upstream_url": "https://github.com/Shasnow/StarRailAssistant",
    },
    "zzz": {
        "name": "绝区零",
        "backend": "yomori",
        "default_target": "Gamer",
        "default_daily_script": "onedragon",
        "third_party_dir": "third_party/OneDragon",
        "upstream_url": "https://github.com/OneDragon-Anything/ZenlessZoneZero-OneDragon",
    },
    "ef": {
        "name": "明日方舟：终末地",
        "backend": "yomori",
        "default_target": "Gamer",
        "default_daily_script": "ok-ef",
        "third_party_dir": "third_party/OK-EF",
        "upstream_url": "https://github.com/AliceJump/ok-end-field",
    },
    "ww": {
        "name": "鸣潮",
        "backend": "rustdesk",
        "default_target": "rustdesk:<device_id>",
        "default_daily_script": "okww-dualpc",
        "third_party_dir": "third_party/OKWW-DualPC",
        "upstream_url": "https://github.com/xueyuannnn/okww-dualpc",
    },
}

YOMORI_RELEASE_URL = "https://github.com/AITNR/Yomori/releases/latest"


class GameProfileEntry(BaseModel):
    enabled: bool = True
    backend: BackendKind
    target: str
    daily_script: str = "none"


class UserProfile(BaseModel):
    version: int = 1
    games: dict[GameId, GameProfileEntry] = Field(default_factory=dict)


def profile_path(root: Path) -> Path:
    return root / "runs" / "profile.yaml"


def load_profile(root: Path) -> UserProfile | None:
    path = profile_path(root)
    if not path.is_file():
        return None
    raw = yaml.safe_load(path.read_text(encoding="utf-8")) or {}
    return UserProfile.model_validate(raw)


def save_profile(root: Path, profile: UserProfile) -> Path:
    path = profile_path(root)
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(
        yaml.safe_dump(profile.model_dump(mode="json"), allow_unicode=True, sort_keys=False),
        encoding="utf-8",
    )
    return path


def build_profile(
    games: list[str],
    *,
    enable_daily: bool = True,
    daily_overrides: dict[str, str] | None = None,
    target_overrides: dict[str, str] | None = None,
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

    daily_map = daily_overrides or {}
    target_map = target_overrides or {}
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
        entries[code] = GameProfileEntry(
            enabled=True,
            backend=meta["backend"],  # type: ignore[arg-type]
            target=target,
            daily_script=daily,
        )
    return UserProfile(games=entries)


def inspect_profile_readiness(root: Path, profile: UserProfile | None) -> dict[str, object]:
    if profile is None:
        return {
            "configured": False,
            "profile_path": str(profile_path(root)),
            "hint": "Run `uv run savemyliver setup --games hsr,zzz` to configure your games and scripts.",
        }
    enabled_games = [gid for gid, entry in profile.games.items() if entry.enabled]
    carriers = sorted({profile.games[gid].backend for gid in enabled_games})
    checks: list[dict[str, object]] = []
    if "yomori" in carriers:
        checks.append(
            {
                "component": "yomori",
                "type": "carrier",
                "local_clone_present": (root / "third_party" / "Yomori").is_dir(),
                "install_hint": f"Download latest Yomori release ({YOMORI_RELEASE_URL}) and enable Settings -> Developer -> Local MCP Server.",
            }
        )
    if "rustdesk" in carriers:
        checks.append(
            {
                "component": "rustdesk-mcp",
                "type": "carrier",
                "install_hint": "Run local OKWW-DualPC + RustDeskMCP targeting your remote Wuthering Waves device.",
            }
        )
    for gid in enabled_games:
        entry = profile.games[gid]
        if entry.daily_script and entry.daily_script != "none":
            meta = GAME_CATALOG[gid]
            rel_dir = meta["third_party_dir"]
            checks.append(
                {
                    "component": entry.daily_script,
                    "game": gid,
                    "type": "daily_script",
                    "path": rel_dir,
                    "present": (root / rel_dir).is_dir(),
                    "upstream_url": meta["upstream_url"],
                }
            )
    return {
        "configured": True,
        "profile_path": str(profile_path(root)),
        "enabled_games": enabled_games,
        "required_carriers": carriers,
        "checks": checks,
    }
