"""Build a disabled Yomori task list from explicit paths; never launch a task."""

from __future__ import annotations

import argparse
import json
import subprocess
from pathlib import Path


def existing_file(value: str) -> Path:
    path = Path(value)
    if not path.is_absolute() or not path.is_file():
        raise argparse.ArgumentTypeError(f"expected an existing absolute file: {path}")
    return path.resolve()


def _make_task(
    *,
    label: str,
    channel: str,
    order: int,
    script_path: Path,
    argv: list[str],
    minutes: int,
    mode: str = "direct_process",
    launcher_process: str = "",
    game_process: str = "",
) -> dict[str, object]:
    entry: dict[str, object] = {
        "name": label,
        "enabled": False,
        "task_kind": "script",
        "channel_id": channel,
        "order": order,
        "script_path": str(script_path),
        "use_args": bool(argv),
        "args": subprocess.list2cmdline(argv),
        "wait_mode": mode,
        "timeout_minutes": minutes,
        "timeout_action": "stop_all",
    }
    if launcher_process or game_process:
        entry["launcher_process"] = launcher_process
        entry["game_process"] = game_process
        entry["cleanup_touched"] = True
    return entry


def build_savemyliver_dual_channel_tasks(
    *,
    primary_channel: str,
    secondary_channel: str,
    tools_dir: Path,
    preflight_only: bool = False,
    okef_task_index: int | None = None,
    sra_config_name: str = "SaveMyLiverDaily",
) -> list[dict[str, object]]:
    """Build a 2-channel (max 2 concurrent, 2+1 serial-within-channel) Yomori task list."""
    okef_cmd = existing_file(str(tools_dir / "ok-ef-gamer.cmd"))
    od_cmd = existing_file(str(tools_dir / "onedragon-gamer.cmd"))
    sra_cmd = existing_file(str(tools_dir / "sra-gamer.cmd"))

    if preflight_only:
        return [
            _make_task(
                label="OK-EF · 终末地环境预检",
                channel=primary_channel,
                order=1,
                script_path=okef_cmd,
                argv=["--check"],
                minutes=2,
                mode="exit_code",
            ),
            _make_task(
                label="一条龙 · 绝区零环境预检",
                channel=primary_channel,
                order=2,
                script_path=od_cmd,
                argv=["--check"],
                minutes=2,
                mode="exit_code",
            ),
            _make_task(
                label="SRA · 崩铁环境预检与默认配置初始化",
                channel=secondary_channel,
                order=3,
                script_path=sra_cmd,
                argv=["--check", "--bootstrap-safe-defaults"],
                minutes=2,
                mode="exit_code",
            ),
        ]

    if okef_task_index is None:
        okef_label = "OK-EF · 终末地一键日常并关游戏"
        okef_argv = ["--close-game", "--daily"]
    else:
        okef_label = f"OK-EF · 终末地任务 {okef_task_index} 并关游戏"
        okef_argv = ["--close-game", "-t", str(okef_task_index), "-e"]

    return [
        _make_task(
            label=okef_label,
            channel=primary_channel,
            order=1,
            script_path=okef_cmd,
            argv=okef_argv,
            minutes=60,
            mode="exit_code",
            launcher_process="Launcher.exe",
            game_process="Endfield.exe; PlatformProcess.exe; UnityCrashHandler64.exe",
        ),
        _make_task(
            label="一条龙 · 绝区零日常并关游戏",
            channel=primary_channel,
            order=2,
            script_path=od_cmd,
            argv=["-c"],
            minutes=120,
            mode="exit_code",
            launcher_process="HYP.exe",
            game_process="ZenlessZoneZero.exe; UnityCrashHandler64.exe",
        ),
        {
            "name": "等待 · 错峰建立第二通道会话",
            "enabled": False,
            "task_kind": "wait",
            "channel_id": secondary_channel,
            "order": 3,
            "wait_seconds": 8,
            "wait_timing": "before_connect",
        },
        _make_task(
            label=f"SRA · 崩铁每日（{sra_config_name}）",
            channel=secondary_channel,
            order=4,
            script_path=sra_cmd,
            argv=["--bootstrap-safe-defaults", "--run-config", sra_config_name],
            minutes=90,
            mode="exit_code",
            launcher_process="HYP.exe; launcher.exe",
            game_process="StarRail.exe; UnityCrashHandler64.exe",
        ),
    ]


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--channel-id", required=True, help="Primary Yomori channel ID (e.g. <channel_id>).")
    parser.add_argument(
        "--secondary-channel-id",
        default="",
        help="Optional second Yomori channel ID (e.g. <secondary_channel_id>) for 2-channel parallel layout (max 2 concurrent).",
    )
    parser.add_argument(
        "--savemyliver-wrappers",
        action="store_true",
        help="Emit the 3 SaveMyLiver wrapper tasks (OK-EF + OneDragon on primary channel, SRA on secondary channel).",
    )
    parser.add_argument(
        "--preflight-only",
        action="store_true",
        help="With --savemyliver-wrappers, emit read-only --check preflight tasks instead of game execution tasks.",
    )
    parser.add_argument(
        "--okef-task-index",
        type=int,
        default=None,
        help="Optional explicit OK-EF task index (e.g. 1=DailyTask, 16=DailyRewardTask in v2.0.33). Omit to resolve DailyTask (--daily) by class name.",
    )
    parser.add_argument("--sra-config-name", default="SaveMyLiverDaily", help="SRA config name for --savemyliver-wrappers.")
    parser.add_argument("--output", required=True, type=Path)
    for name in ("okef", "onedragon", "march7", "sra-python", "sra-main"):
        parser.add_argument("--" + name, type=existing_file)

    args = parser.parse_args(argv)
    channel = args.channel_id.strip()
    secondary = args.secondary_channel_id.strip() or channel
    if not channel or bool(args.sra_python) != bool(args.sra_main):
        parser.error("require a nonempty channel; supply both SRA paths or neither")

    if args.savemyliver_wrappers:
        if args.okef_task_index is not None and args.okef_task_index <= 0:
            parser.error("--okef-task-index must be positive")
        tasks = build_savemyliver_dual_channel_tasks(
            primary_channel=channel,
            secondary_channel=secondary,
            tools_dir=Path(__file__).resolve().parent,
            preflight_only=args.preflight_only,
            okef_task_index=args.okef_task_index,
            sra_config_name=args.sra_config_name,
        )
    else:
        tasks = []

        def add(label: str, path: Path | None, cmd_argv: list[str], minutes: int, mode: str = "direct_process") -> None:
            if path is not None:
                tasks.append(
                    _make_task(
                        label=label,
                        channel=channel,
                        order=len(tasks) + 1,
                        script_path=path,
                        argv=cmd_argv,
                        minutes=minutes,
                        mode=mode,
                    )
                )

        add("OK-EF · 终末地完整每日并关游戏", args.okef, ["--close-game", "--daily"], 60, mode="exit_code")
        add("绝区零一条龙 · 仅启动器（待验）", args.onedragon, [], 180)
        add("三月七 · 列出任务", args.march7, ["-l"], 1, mode="exit_code")
        if args.sra_python:
            probe = Path(__file__).resolve().with_name("yomori_sra_preflight.py")
            sra_argv = [str(probe), str(args.sra_main), str(args.sra_python)]
            add("SRA · 只读安装预检", args.sra_python, sra_argv, 1, mode="exit_code")
        if not tasks:
            parser.error("supply at least one tool path or --savemyliver-wrappers")

    with args.output.open("x", encoding="utf-8") as out:
        json.dump({"tasks": tasks}, out, ensure_ascii=False, indent=2)
        out.write("\n")
    print(f"{len(tasks)} disabled tasks: {args.output}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
