"""Cross-session SRA preflight, safe config bootstrap, and exit-code-aware task runner."""

from __future__ import annotations

import argparse
import json
import os
import re
import sys
from pathlib import Path
from typing import Any

_UNSET: Any = object()

REPO_ROOT = Path(__file__).resolve().parents[1]
_COMMON_STARRAIL_RELPATHS = (
    Path("Star Rail") / "Game" / "StarRail.exe",
    Path("Star Rail") / "Games" / "StarRail.exe",
    Path("star rail") / "Game" / "StarRail.exe",
    Path("Program Files") / "Star Rail" / "Game" / "StarRail.exe",
    Path("Program Files") / "HoYoPlay" / "games" / "Star Rail Game" / "StarRail.exe",
    Path("Games") / "Star Rail" / "Game" / "StarRail.exe",
)
SAVEMYLIVER_DAILY_CONFIG_NAME = "SaveMyLiverDaily"
SAFE_TASK_OVERLAY_SECTIONS = ("trailblazePower", "receiveRewards", "cosmicStrife")
LOCAL_TASK_OVERLAY = REPO_ROOT / "local" / "scripts" / "sra_daily_tasks.json"
LEGACY_TASK_OVERLAY = REPO_ROOT / "runs" / "services" / "sra" / "daily_tasks.json"
DEFAULT_TASK_OVERLAY = LOCAL_TASK_OVERLAY
_SENSITIVE_KEY_RE = re.compile(r"(token|passw|secret|cookie|account|uid|auth|cred|login|api.?key)", re.IGNORECASE)
_SAFE_CONFIG_NAME_RE = re.compile(r"^[A-Za-z0-9._-]+$")


def _resolve_config_in_dir(configs_dir: Path, config_name: str) -> Path:
    """Resolve a single-segment config name strictly inside configs_dir."""
    if not config_name or "/" in config_name or "\\" in config_name or ".." in config_name or not _SAFE_CONFIG_NAME_RE.fullmatch(config_name):
        raise ValueError(f"Invalid SRA config name: {config_name!r}")
    base = configs_dir.resolve()
    target = (base / f"{config_name}.json").resolve()
    if not target.is_relative_to(base):
        raise ValueError(f"SRA config path escapes ConfigsDir: {config_name!r}")
    return target


def _sanitize_section(value: object) -> object:
    """Recursively strip any credential/UID-like keys from exported/merged task sections."""
    if isinstance(value, dict):
        return {
            k: _sanitize_section(v)
            for k, v in value.items()
            if isinstance(k, str) and not _SENSITIVE_KEY_RE.search(k)
        }
    if isinstance(value, list):
        return [_sanitize_section(item) for item in value]
    if isinstance(value, (str, int, float, bool)) or value is None:
        return value
    return str(value)


def _read_profile_hsr_field(repo_root: Path, field: str) -> str:
    """Read an optional games.hsr.<field> from active profile (local/profile.yaml, or legacy runs/profile.yaml only when local is absent)."""
    try:
        import yaml
    except ImportError:
        return ""
    primary = repo_root / "local" / "profile.yaml"
    legacy = repo_root / "runs" / "profile.yaml"
    active = primary if primary.is_file() else legacy
    if not active.is_file():
        return ""
    try:
        data = yaml.safe_load(active.read_text(encoding="utf-8")) or {}
    except (OSError, yaml.YAMLError):
        return ""
    games = data.get("games") if isinstance(data, dict) else None
    hsr = games.get("hsr") if isinstance(games, dict) else None
    val = hsr.get(field) if isinstance(hsr, dict) else None
    return val.strip() if isinstance(val, str) and val.strip() else ""


def _resolve_default_overlay(repo_root: Path = REPO_ROOT, *, for_write: bool = False) -> Path:
    configured = _read_profile_hsr_field(repo_root, "script_config")
    if configured:
        path = Path(configured)
        return path if path.is_absolute() else (repo_root / path)
    local_path = repo_root / "local" / "scripts" / "sra_daily_tasks.json"
    if for_write or local_path.is_file():
        return local_path
    legacy_path = repo_root / "runs" / "services" / "sra" / "daily_tasks.json"
    return legacy_path if legacy_path.is_file() else local_path


def _detect_starrail_exe(explicit_exe: Path | None = None, repo_root: Path = REPO_ROOT) -> Path | None:
    if explicit_exe is not None:
        if explicit_exe.is_file():
            return explicit_exe.resolve()
        rel_candidate = repo_root / explicit_exe
        if not explicit_exe.is_absolute() and rel_candidate.is_file():
            return rel_candidate.resolve()
        raise FileNotFoundError(f"Explicit --game-exe not found: {explicit_exe}")
    env_exe = os.environ.get("SAVEMYLIVER_HSR_EXE", "").strip()
    if env_exe:
        p = Path(env_exe)
        if p.is_file():
            return p
    profile_exe = _read_profile_hsr_field(repo_root, "game_exe")
    if profile_exe:
        p = Path(profile_exe)
        if not p.is_absolute():
            p = repo_root / p
        if p.is_file():
            return p
    for drive in ("C", "D", "E", "F"):
        root = Path(f"{drive}:\\")
        if not root.exists():
            continue
        for rel in _COMMON_STARRAIL_RELPATHS:
            candidate = root / rel
            if candidate.is_file():
                return candidate
    return None


def export_safe_task_overlay(source_config: Path, output_path: Path = DEFAULT_TASK_OVERLAY) -> dict[str, object]:
    """Export only non-credential task sections from a host SRA config JSON to a shared overlay."""
    raw = json.loads(source_config.read_text(encoding="utf-8"))
    if not isinstance(raw, dict):
        raise TypeError(f"Expected JSON object in {source_config}")
    overlay = {
        key: _sanitize_section(raw[key])
        for key in SAFE_TASK_OVERLAY_SECTIONS
        if isinstance(raw.get(key), dict)
    }
    output_path.parent.mkdir(parents=True, exist_ok=True)
    output_path.write_text(json.dumps(overlay, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    return {
        "source": str(source_config),
        "overlayPath": str(output_path),
        "sections": sorted(overlay.keys()),
    }


def merge_safe_task_overlay(base_config: dict[str, object], overlay_path: Path | None) -> tuple[dict[str, object], bool]:
    """Merge only allowlisted non-credential task sections from overlay_path into base_config."""
    if overlay_path is None or not overlay_path.is_file():
        return base_config, False
    raw = json.loads(overlay_path.read_text(encoding="utf-8"))
    if not isinstance(raw, dict):
        return base_config, False
    merged = dict(base_config)
    changed = False
    for key in SAFE_TASK_OVERLAY_SECTIONS:
        section = raw.get(key)
        if isinstance(section, dict):
            sanitized = _sanitize_section(section)
            existing = merged.get(key)
            combined = {**existing, **sanitized} if isinstance(existing, dict) and isinstance(sanitized, dict) else sanitized
            if existing != combined:
                merged[key] = combined
                changed = True
    return merged, changed


def bootstrap_safe_sra_profile(
    sra_root: Path,
    config_name: str = SAVEMYLIVER_DAILY_CONFIG_NAME,
    *,
    task_overlay: Path | None = _UNSET,
    game_exe: Path | None = None,
) -> dict[str, object]:
    """Ensure current user's %APPDATA%\\SRA has non-credential game path and daily reward config.

    Omit ``task_overlay`` to auto-resolve the default overlay; pass ``task_overlay=None`` explicitly
    to disable merging any task overlay.
    """
    resolved_overlay: Path | None = _resolve_default_overlay() if task_overlay is _UNSET else task_overlay
    sra_root = sra_root.resolve(strict=True)
    if str(sra_root) not in sys.path:
        sys.path.insert(0, str(sra_root))

    from SRACore.models.tasks_config import TasksConfig
    from SRACore.services.setting_service import SettingsService
    from SRACore.util.const import AppDataDir, ConfigsDir, SettingsJson

    AppDataDir.mkdir(parents=True, exist_ok=True)
    ConfigsDir.mkdir(parents=True, exist_ok=True)

    settings_svc = SettingsService()
    general = settings_svc.settings.General
    detected_exe = _detect_starrail_exe(explicit_exe=game_exe)
    updated_settings = False
    was_empty = not general.gamePaths
    if detected_exe is not None and (game_exe is not None or was_empty):
        target_str = str(detected_exe)
        if list(general.gamePaths) != [target_str] or general.gamePathIndex != 0:
            general.gamePaths = [target_str]
            general.gamePathIndex = 0
            if was_empty:
                general.gameArgsFullScreenMode = "窗口化"
                general.gameArgsWindowSize = "1920x1080"
            settings_svc.save_settings()
            updated_settings = True

    config_file = _resolve_config_in_dir(ConfigsDir, config_name)
    created_config = False
    if not config_file.exists():
        base_dict: dict[str, object] = {
            "name": config_name,
            "startGame": {
                "enabled": True,
                "game.channel": 0,
                "game.useGlobalPath": True,
                "game.path": str(detected_exe) if detected_exe else "",
                "autologin": False,
                "relogin": False,
            },
            "receiveRewards": {
                "enabled": True,
                "rewards.assignments": True,
                "rewards.dailyTraining": True,
                "rewards.giftOfOdyssey": True,
                "rewards.mail": True,
                "rewards.namelessHonor": True,
                "rewards.redeemCode": False,
                "rewards.trailblazeProfile": True,
            },
            "trailblazePower": {
                "enabled": False,
            },
            "cosmicStrife": {
                "enabled": False,
            },
            "missionAccomplished": {
                "enabled": True,
                "exitGame": True,
                "exitApp": False,
                "logout": False,
                "logoff": False,
                "shutdown": False,
                "sleep": False,
            },
        }
        created_config = True
    else:
        base_dict = json.loads(config_file.read_text(encoding="utf-8"))

    merged_dict, synced_overlay = merge_safe_task_overlay(base_dict, resolved_overlay)
    if created_config or synced_overlay:
        cfg = TasksConfig.from_dict(merged_dict)
        config_file.write_text(
            json.dumps(cfg.to_dict(), ensure_ascii=False, indent=2) + "\n",
            encoding="utf-8",
        )

    return {
        "user": os.environ.get("USERNAME", ""),
        "settingsPath": str(SettingsJson),
        "updatedSettings": updated_settings,
        "gamePaths": list(settings_svc.settings.General.gamePaths),
        "configPath": str(config_file),
        "createdConfig": created_config,
        "syncedOverlay": synced_overlay,
        "overlayPath": str(resolved_overlay) if resolved_overlay else "",
    }


def configure_rdp_foreground_capture(
    operator_cls: type[object],
    *,
    session_name: str | None = None,
) -> bool:
    """In dedicated RDP sub-sessions, bypass PrintWindow so D3D11 games capture cleanly under RDPEGFX."""
    effective_session = (
        os.environ.get("SESSIONNAME", "") if session_name is None else session_name
    ).strip().upper()
    if not effective_session.startswith("RDP-"):
        return False
    orig = getattr(operator_cls, "_screenshot", None)
    if orig is None or getattr(orig, "_sml_rdp_fg_wrapped", False):
        return False

    def _rdp_foreground_screenshot(hwnd: int, region: object, background: bool = True) -> object:
        return orig(hwnd, region, False)

    _rdp_foreground_screenshot._sml_rdp_fg_wrapped = True  # type: ignore[attr-defined]
    operator_cls._screenshot = staticmethod(_rdp_foreground_screenshot)  # type: ignore[attr-defined]
    return True


def run_sra(
    sra_root: Path,
    *,
    config_name: str | None,
    single_task: str | None,
    log_level: str = "INFO",
) -> int:
    sra_root = sra_root.resolve(strict=True)
    os.chdir(sra_root)
    if str(sra_root) not in sys.path:
        sys.path.insert(0, str(sra_root))

    from SRACore.operators.operator import Operator
    from SRACore.services.app_context import AppContext

    configure_rdp_foreground_capture(Operator)
    context = AppContext(log_level=log_level, working_dir=str(sra_root))
    try:
        if single_task:
            context.task_manager.run_task_and_wait(single_task, config_name)
        else:
            targets = [config_name] if config_name else []
            context.task_manager.run_and_wait(*targets)
        status = context.task_status()
    finally:
        context.shutdown()

    print(json.dumps(status, ensure_ascii=False))
    state = str(status.get("status", "")).lower()
    if state != "completed" or status.get("error"):
        return 1
    return 0


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--sra-root", required=True, type=Path)
    parser.add_argument("--check", action="store_true", help="Run read-only install preflight.")
    parser.add_argument(
        "--bootstrap-safe-defaults",
        action="store_true",
        help="Ensure non-credential game path and SaveMyLiverDaily config exist in current user's APPDATA.",
    )
    parser.add_argument(
        "--game-exe",
        type=Path,
        default=None,
        help=(
            "Explicit StarRail.exe path (requires --bootstrap-safe-defaults; "
            "overrides existing SRA gamePaths, whereas SAVEMYLIVER_HSR_EXE and local/profile.yaml only fill empty gamePaths)."
        ),
    )
    parser.add_argument(
        "--task-overlay",
        type=Path,
        default=None,
        help="Optional non-credential task overlay JSON merged into SaveMyLiverDaily during bootstrap.",
    )
    parser.add_argument(
        "--export-tasks-from",
        metavar="CONFIG_NAME",
        default=None,
        help="Export non-credential task sections from current user's <CONFIG_NAME>.json into --task-overlay.",
    )
    group = parser.add_mutually_exclusive_group()
    group.add_argument("--run-config", metavar="NAME", help="Run an SRA task config synchronously.")
    group.add_argument("--single", metavar="TASK", help="Run a single SRA task synchronously.")
    parser.add_argument("--config", metavar="NAME", default=None, help="Optional config name for --single.")
    parser.add_argument("--log-level", default="INFO", choices=("TRACE", "DEBUG", "INFO", "WARNING", "ERROR"))
    return parser


def main(argv: list[str] | None = None) -> int:
    for stream in (sys.stdout, sys.stderr):
        if hasattr(stream, "reconfigure"):
            stream.reconfigure(encoding="utf-8")
    args = build_parser().parse_args(argv)
    sra_root = args.sra_root.resolve(strict=True)
    main_py = sra_root / "main.py"
    python_exe = Path(sys.executable).resolve()

    if args.game_exe is not None and not args.bootstrap_safe_defaults:
        raise SystemExit("--game-exe requires --bootstrap-safe-defaults.")

    task_overlay = (
        args.task_overlay
        if args.task_overlay is not None
        else _resolve_default_overlay(for_write=bool(args.export_tasks_from))
    )

    if args.export_tasks_from:
        if str(sra_root) not in sys.path:
            sys.path.insert(0, str(sra_root))
        from SRACore.util.const import ConfigsDir

        source_file = _resolve_config_in_dir(ConfigsDir, args.export_tasks_from)
        if not source_file.is_file():
            raise SystemExit(f"Source SRA config not found: {source_file}")
        exported = export_safe_task_overlay(source_file, task_overlay)
        if args.bootstrap_safe_defaults:
            exported["profile"] = bootstrap_safe_sra_profile(
                sra_root, task_overlay=task_overlay, game_exe=args.game_exe
            )
        print(json.dumps(exported, ensure_ascii=False))
        return 0

    if args.check:
        from yomori_sra_preflight import inspect_install

        report: dict[str, object] = inspect_install(main_py, python_exe)
        if args.bootstrap_safe_defaults:
            report["profile"] = bootstrap_safe_sra_profile(
                sra_root, task_overlay=task_overlay, game_exe=args.game_exe
            )
        print(json.dumps(report, ensure_ascii=False))
        return 0

    if args.bootstrap_safe_defaults:
        bootstrap_safe_sra_profile(sra_root, task_overlay=task_overlay, game_exe=args.game_exe)

    if not args.run_config and not args.single:
        raise SystemExit("Specify --check, --run-config <NAME>, or --single <TASK>.")

    return run_sra(
        sra_root,
        config_name=args.run_config if args.run_config else args.config,
        single_task=args.single,
        log_level=args.log_level,
    )


if __name__ == "__main__":
    raise SystemExit(main())
