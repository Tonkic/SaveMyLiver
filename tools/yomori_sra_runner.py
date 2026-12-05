"""Cross-session SRA preflight, safe config bootstrap, and exit-code-aware task runner."""

from __future__ import annotations

import argparse
import json
import os
import sys
from pathlib import Path

DEFAULT_STARRAIL_CANDIDATES = (
    Path(r"D:\star rail\Game\StarRail.exe"),
    Path(r"D:\Star Rail\Game\StarRail.exe"),
)
SAVEMYLIVER_DAILY_CONFIG_NAME = "SaveMyLiverDaily"


def _detect_starrail_exe() -> Path | None:
    for candidate in DEFAULT_STARRAIL_CANDIDATES:
        if candidate.is_file():
            return candidate
    return None


def bootstrap_safe_sra_profile(sra_root: Path, config_name: str = SAVEMYLIVER_DAILY_CONFIG_NAME) -> dict[str, object]:
    """Ensure current user's %APPDATA%\\SRA has non-credential game path and daily reward config."""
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
    detected_exe = _detect_starrail_exe()
    updated_settings = False
    if detected_exe is not None and not general.gamePaths:
        general.gamePaths = [str(detected_exe)]
        general.gamePathIndex = 0
        general.gameArgsFullScreenMode = "窗口化"
        general.gameArgsWindowSize = "1920x1080"
        settings_svc.save_settings()
        updated_settings = True

    config_file = ConfigsDir / f"{config_name}.json"
    created_config = False
    if not config_file.exists():
        cfg = TasksConfig.from_dict(
            {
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
        )
        config_file.write_text(
            json.dumps(cfg.to_dict(), ensure_ascii=False, indent=2) + "\n",
            encoding="utf-8",
        )
        created_config = True

    return {
        "user": os.environ.get("USERNAME", ""),
        "settingsPath": str(SettingsJson),
        "updatedSettings": updated_settings,
        "gamePaths": list(settings_svc.settings.General.gamePaths),
        "configPath": str(config_file),
        "createdConfig": created_config,
    }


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

    from SRACore.services.app_context import AppContext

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
    group = parser.add_mutually_exclusive_group()
    group.add_argument("--run-config", metavar="NAME", help="Run an SRA task config synchronously.")
    group.add_argument("--single", metavar="TASK", help="Run a single SRA task synchronously.")
    parser.add_argument("--config", metavar="NAME", default=None, help="Optional config name for --single.")
    parser.add_argument("--log-level", default="INFO", choices=("TRACE", "DEBUG", "INFO", "WARNING", "ERROR"))
    return parser


def main(argv: list[str] | None = None) -> int:
    args = build_parser().parse_args(argv)
    sra_root = args.sra_root.resolve(strict=True)
    main_py = sra_root / "main.py"
    python_exe = Path(sys.executable).resolve()

    if args.check:
        from yomori_sra_preflight import inspect_install

        report: dict[str, object] = inspect_install(main_py, python_exe)
        if args.bootstrap_safe_defaults:
            report["profile"] = bootstrap_safe_sra_profile(sra_root)
        print(json.dumps(report, ensure_ascii=False))
        return 0

    if args.bootstrap_safe_defaults:
        bootstrap_safe_sra_profile(sra_root)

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
