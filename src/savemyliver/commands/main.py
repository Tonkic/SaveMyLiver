import argparse
import asyncio
import json
import math
import sys
import uuid
from pathlib import Path

from savemyliver import __version__


def emit(value):
    print(json.dumps(value, ensure_ascii=False, indent=2))


async def sra_command(args, root):
    from savemyliver.backends.sra.client import observe_sra, sra_session, tool_inventory

    async with asyncio.timeout(args.timeout):
        async with sra_session(args.url) as session:
            if args.sra_command == "probe":
                inventory = await tool_inventory(session)
                return {"endpoint": args.url, "tools": inventory, "input_enabled": False}
            return await observe_sra(session, root / "runs" / "observations" / uuid.uuid4().hex)


def parser():
    result = argparse.ArgumentParser(description="SaveMyLiver 活动知识与回放开发工具")
    result.add_argument("--version", action="version", version=f"SaveMyLiver {__version__}")
    result.add_argument("--root", type=Path, default=None, help="用户数据目录（源码模式默认当前目录）")
    sub = result.add_subparsers(dest="command", required=True)
    sub.add_parser("index", help="校验并索引活动包；变动标记 stale")
    check = sub.add_parser("validate", help="校验单个活动包")
    check.add_argument("path", type=Path)
    search = sub.add_parser("search", help="检索技能并报告自动重放拒绝原因")
    search.add_argument("query", nargs="?", default="")
    search.add_argument("--game", choices=["zzz", "ww", "ef", "hsr"])
    search.add_argument("--backend")
    search.add_argument("--game-version")
    search.add_argument("--resolution", type=int, nargs=2, metavar=("WIDTH", "HEIGHT"))
    for command in ("show", "history", "stale"):
        item = sub.add_parser(command)
        item.add_argument("event_id")
    new = sub.add_parser("new", help="创建未验证的活动包草稿")
    new.add_argument("game", choices=["zzz", "ww", "ef", "hsr"])
    new.add_argument("slug")
    new.add_argument("--name", required=True)
    sub.add_parser("demo", help="运行内置模拟策略，不操作游戏、不授予 verified")
    setup = sub.add_parser("setup", help="动态配置本机游玩的二游、通道与对应日常脚本（写入 local/profile.yaml）")
    setup.add_argument("--games", nargs="+", help="游玩的二游列表，如 hsr zzz ef ww（支持逗号分隔）")
    setup.add_argument("--no-daily", action="store_true", help="仅使用限时活动 MCP，不绑定日常脚本")
    setup.add_argument("--target", action="append", default=[], metavar="GAME=TARGET", help="覆盖游戏目标，如 hsr=<通道名> 或 ww=yomori:<channel>")
    setup.add_argument("--channel-id", action="append", default=[], metavar="GAME=ID", help="可选 Yomori 通道 ID，如 hsr=<通道ID>")
    setup.add_argument("--daily", action="append", default=[], metavar="GAME=SCRIPT", help="覆盖日常脚本，如 hsr=sra 或 hsr=none")
    setup.add_argument("--game-exe", action="append", default=[], metavar="GAME=PATH", help="可选本机游戏可执行文件路径，如 hsr=C:/Games/StarRail/Game/StarRail.exe")
    setup.add_argument("--script-config", action="append", default=[], metavar="GAME=PATH", help="可选脚本私有配置路径，如 hsr=local/scripts/sra_daily_tasks.json")
    setup.add_argument("--script-mcp", action="append", default=[], metavar="GAME=URL", help="可选：单游戏对应的上游脚本回环 MCP 地址（留空或传 none 表示无脚本 MCP），如 zzz=http://127.0.0.1:23001/mcp")
    setup.add_argument("--allow-script-raw-input", action="append", default=[], choices=["hsr", "zzz", "ef", "ww"], help="可选：允许指定游戏的脚本 MCP 透传底层截屏/键鼠工具（默认关闭以防与 SaveMyLiver 冲突）")
    setup.add_argument("--yomori-url", default=None, help="Yomori 本机 MCP 地址")
    setup.add_argument("--yomori-launch-task", default=None, help="可选：用于 game_launch 拉起 Yomori 的交互式 Windows 计划任务名")
    setup.add_argument("--show", action="store_true", help="查看当前本机配置与就绪状态")
    sub.add_parser("doctor", help="检查本地活动包和开发环境，不启动后端")
    mcp_cmd = sub.add_parser("mcp", help="启动统一 SaveMyLiver stdio MCP 服务（兼容 uvx / uv run）")
    mcp_cmd.add_argument("--root", dest="mcp_root", type=Path, default=None, help="用户数据目录（默认继承顶层 --root 或运行环境）")
    mcp_cmd.add_argument("--yomori-url", default="", help="覆盖 Yomori 本机 MCP 地址")
    sub.add_parser("policy", help="检查项目目录、活动包和文档归属政策")
    audit = sub.add_parser("audit", help="对活动包执行离线交付审计与对抗回归（静态语法与符号检查，不执行包内代码，不授予 verified）")
    audit.add_argument("target", nargs="?", help="活动 ID（如 hsr.ruffy-kitchen）或活动包路径")
    audit.add_argument("--all", action="store_true", dest="audit_all", help="审计 event_packs 下全部活动包")
    audit.add_argument("--strict", action="store_true", help="将 PARTIAL 也视为失败退出码")
    audit.add_argument("--no-adversarial", action="store_true", help="跳过合成对抗帧探测")

    sra = sub.add_parser("sra", help="SRA 只读连接")
    sra.add_argument("sra_command", choices=["probe", "observe"])
    sra.add_argument("--url", default="http://127.0.0.1:5000/mcp")
    sra.add_argument("--timeout", type=float, default=15)
    from savemyliver.commands.offline import add_commands
    from savemyliver.commands.runs import add_commands as add_run_commands

    add_commands(sub)
    add_run_commands(sub)
    return result


def dispatch(args):
    from savemyliver.catalog.layout import resolve_root

    root = resolve_root(args.root)
    if args.command == "runs":
        from savemyliver.commands.runs import dispatch_runs

        return dispatch_runs(args, root)
    if args.command in {"evidence", "memory", "model"}:
        from savemyliver.commands.offline import dispatch_offline

        return dispatch_offline(args, root)
    if args.command == "policy":
        from savemyliver.catalog.policy import check_project

        return check_project(root)
    if args.command == "audit":
        from savemyliver.catalog.audit import audit_all_packages, audit_package

        if bool(args.target) == bool(args.audit_all):
            raise ValueError("choose exactly one of <target> or --all")
        if args.audit_all:
            return audit_all_packages(root, run_adversarial=not args.no_adversarial, strict=args.strict)
        return audit_package(root, args.target, run_adversarial=not args.no_adversarial, strict=args.strict)
    if args.command == "validate":
        from savemyliver.catalog.layout import resolve_pack_path
        from savemyliver.catalog.manifest import load_package

        path = resolve_pack_path(root, args.path)
        manifest, digest = load_package(path)
        return {"manifest": manifest.model_dump(), "digest": digest}
    if args.command == "new":
        from savemyliver.catalog.scaffold import scaffold

        return scaffold(root, args.game, args.slug, args.name)
    if args.command == "sra":
        if not math.isfinite(args.timeout) or not (0 < args.timeout <= 120):
            raise ValueError("timeout must be in (0,120]")
        return asyncio.run(sra_command(args, root))
    if args.command == "setup":
        import yaml

        from savemyliver.catalog.profile import (
            DEFAULT_YOMORI_URL,
            build_profile,
            inspect_profile_readiness,
            load_profile,
            parse_game_overrides,
            save_profile,
        )

        has_mutations = bool(
            args.games
            or args.no_daily
            or args.target
            or args.channel_id
            or args.daily
            or args.game_exe
            or args.script_config
            or args.script_mcp
            or args.allow_script_raw_input
            or args.yomori_url is not None
            or args.yomori_launch_task is not None
        )
        if args.show:
            if has_mutations:
                raise ValueError("--show cannot be combined with profile modification flags")
            current = load_profile(root)
            return {
                "profile": current.model_dump(mode="json") if current else None,
                "readiness": inspect_profile_readiness(root, current),
            }
        if not args.games:
            if has_mutations:
                raise ValueError("--games is required when modifying profile settings")
            current = load_profile(root)
            return {
                "profile": current.model_dump(mode="json") if current else None,
                "readiness": inspect_profile_readiness(root, current),
            }
        existing = None
        try:
            existing = load_profile(root)
        except (OSError, ValueError, yaml.YAMLError):
            existing = None
        target_overrides = parse_game_overrides(args.target, flag="--target")
        channel_id_overrides = parse_game_overrides(args.channel_id, flag="--channel-id")
        daily_overrides = parse_game_overrides(args.daily, flag="--daily")
        game_exe_overrides = parse_game_overrides(args.game_exe, flag="--game-exe")
        script_config_overrides = parse_game_overrides(args.script_config, flag="--script-config")
        script_mcp_overrides = parse_game_overrides(args.script_mcp, flag="--script-mcp", allow_empty=True)
        eff_yomori = (
            args.yomori_url
            if args.yomori_url is not None
            else (existing.endpoints.yomori_url if existing else DEFAULT_YOMORI_URL)
        )
        eff_yomori_task = (
            args.yomori_launch_task
            if args.yomori_launch_task is not None
            else (existing.endpoints.yomori_launch_task if existing else "")
        )
        profile = build_profile(
            args.games,
            enable_daily=not args.no_daily,
            daily_overrides=daily_overrides,
            target_overrides=target_overrides,
            channel_id_overrides=channel_id_overrides,
            game_exe_overrides=game_exe_overrides,
            script_config_overrides=script_config_overrides,
            script_mcp_overrides=script_mcp_overrides,
            script_mcp_allow_raw_games=args.allow_script_raw_input,
            yomori_url=eff_yomori,
            yomori_launch_task=eff_yomori_task,
        )
        saved = save_profile(root, profile)
        return {
            "saved": str(saved),
            "profile": profile.model_dump(mode="json"),
            "readiness": inspect_profile_readiness(root, profile),
        }
    if args.command == "doctor":
        import yaml

        from savemyliver.catalog.layout import event_pack_dirs, resource_root
        from savemyliver.catalog.manifest import load_package
        from savemyliver.catalog.profile import (
            active_profile_path,
            inspect_profile_readiness,
            load_profile,
        )
        from savemyliver.knowledge.ui_templates import template_matching_backend

        packages = []
        package_errors = []
        for package in event_pack_dirs(root):
            try:
                manifest, _ = load_package(package)
                packages.append(manifest.id)
            except (OSError, ValueError, TypeError, yaml.YAMLError) as exc:
                package_errors.append({"path": "/".join(package.parts[-3:]), "error": str(exc)})
        try:
            profile_status = inspect_profile_readiness(root, load_profile(root))
        except (OSError, ValueError, yaml.YAMLError) as exc:
            bad_path = active_profile_path(root)
            try:
                rel_bad = bad_path.relative_to(root).as_posix()
            except ValueError:
                rel_bad = str(bad_path)
            profile_status = {
                "configured": False,
                "profile_path": str(bad_path),
                "error": f"Failed to load {rel_bad}: {exc}",
            }
        return {
            "python": sys.version.split()[0],
            "root": str(root),
            **({"resources": str(resources)} if (resources := resource_root(root)) else {}),
            "vision_backend": template_matching_backend(),
            "packages": packages,
            **({"package_errors": package_errors} if package_errors else {}),
            "profile": profile_status,
            "live_input_enabled": False,
            "next_check": "savemyliver policy (live backends: Yomori channels, or savemyliver sra probe)",
        }
    from savemyliver.catalog.registry import Registry

    with Registry(root / "data" / "events.sqlite", home=root) as registry:
        if args.command == "index":
            from savemyliver.catalog.layout import catalog_roots

            packs = root / "event_packs"
            if not any((base / "event_packs").is_dir() for base in catalog_roots(root)):
                raise ValueError("event_packs not found; pass --root or create an event with new")
            return registry.index(packs)
        if args.command == "search":
            return registry.search(
                args.query, args.game, args.backend, args.game_version, args.resolution
            )
        if args.command == "show":
            row = registry.get(args.event_id)
            row["manifest"] = json.loads(row["manifest"])
            return row
        if args.command == "history":
            from savemyliver.orchestration.run_history import RunHistory

            registry.get(args.event_id)
            return RunHistory(registry.db).history(args.event_id)
        if args.command == "stale":
            registry.mark_stale(args.event_id)
            return {"id": args.event_id, "status": "stale"}
        if args.command == "demo":
            from savemyliver.orchestration.simulation import run_demo

            if not registry.db.execute("SELECT 1 FROM events LIMIT 1").fetchone():
                registry.index(root / "event_packs")
            return asyncio.run(run_demo(root, registry))
    raise ValueError("unknown command")


def main(argv=None):
    # Windows pipes otherwise use the local ANSI codepage and corrupt Chinese JSON.
    for stream in (sys.stdout, sys.stderr):
        if hasattr(stream, "reconfigure"):
            stream.reconfigure(encoding="utf-8")
    args = parser().parse_args(argv)
    try:
        if args.command == "mcp":
            from savemyliver.catalog.layout import resolve_root
            from savemyliver.interfaces.game_mcp import main as mcp_main

            mcp_root = resolve_root(args.mcp_root if args.mcp_root is not None else args.root)
            mcp_argv = ["--root", str(mcp_root)]
            if args.yomori_url:
                mcp_argv.extend(["--yomori-url", args.yomori_url])
            mcp_main(mcp_argv)
            return 0
        result = dispatch(args)
        emit(result)
        return 1 if isinstance(result, dict) and result.get("success") is False else 0
    except KeyboardInterrupt:
        print("Interrupted", file=sys.stderr)
        return 130
    except Exception as exc:  # noqa: BLE001 -- CLI boundary renders backend failures as JSON.
        # ExceptionGroups from MCP retain the underlying connection failure in JSON.
        def describe(error):
            nested = getattr(error, "exceptions", None)
            return {
                "type": type(error).__name__,
                "message": str(error),
                **({"causes": [describe(item) for item in nested]} if nested else {}),
            }

        print(json.dumps({"error": describe(exc)}, ensure_ascii=False), file=sys.stderr)
        return 1
