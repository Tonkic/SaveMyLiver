"""Installed Windows preview handoff, Pi registration and read-only diagnostics."""
from __future__ import annotations

import argparse
import asyncio
import json
import os
import re
import shutil
import sys
import tempfile
import time
from pathlib import Path
from typing import Any

from savemyliver import __version__
from savemyliver.backends.yomori.observe import (
    DEFAULT_YOMORI_MCP_URL,
    call_mcp,
    describe_endpoint,
    validate_yomori_url,
)
from savemyliver.knowledge.storage import safe_path

SKILLS = ("savemyliver-event", "savemyliver-skill-author", "savemyliver-contribute")
PI_SERVER = "savemyliver"
PI_OWNER = "Tonkic/SaveMyLiver"
MAX_CONFIG = 1024 * 1024


def _absolute(raw: Path | str) -> Path:
    path = Path(raw).expanduser()
    if not path.is_absolute():
        raise ValueError("需要绝对目录路径。")
    return path.resolve()


def _default_home() -> Path:
    local = os.environ.get("LOCALAPPDATA")
    return Path(local) / "SaveMyLiver" if local else Path.home() / ".local" / "share" / "SaveMyLiver"


def _default_pi_dir() -> Path:
    return Path(os.environ.get("PI_CODING_AGENT_DIR") or Path.home() / ".pi" / "agent")


def _config(path: Path) -> tuple[bytes | None, dict[str, Any]]:
    safe_path(path.parent, path.name)
    if not path.exists():
        return None, {}
    if not path.is_file() or path.stat().st_nlink != 1:
        raise ValueError("只处理普通的独立 Pi 配置文件。")
    with path.open("rb") as handle:
        raw = handle.read(MAX_CONFIG + 1)
    if len(raw) > MAX_CONFIG:
        raise ValueError("Pi 配置超出安全读取上限，请手动接入。")
    def unique(pairs):
        output = {}
        for key, val in pairs:
            if key in output:
                raise ValueError("Pi 配置存在重复键，请手动处理。")
            output[key] = val
        return output
    try:
        value = json.loads(raw.decode("utf-8-sig"), object_pairs_hook=unique)
    except UnicodeError as exc:
        raise ValueError("Pi 配置必须是 UTF-8 JSON。") from exc
    if not isinstance(value, dict):
        raise ValueError("Pi 配置不是 JSON 对象。")
    return raw, value


def _json_replace(path: Path, old: bytes | None, value: dict[str, Any]) -> None:
    payload = (json.dumps(value, ensure_ascii=False, indent=2) + "\n").encode("utf-8")
    if len(payload) > MAX_CONFIG:
        raise ValueError("更新后的 Pi 配置超出安全读取上限。")
    path.parent.mkdir(parents=True, exist_ok=True)
    fd, filename = tempfile.mkstemp(prefix=".savemyliver-", dir=path.parent)
    temporary = Path(filename)
    try:
        with os.fdopen(fd, "wb") as handle:
            handle.write(payload)
            handle.flush()
            os.fsync(handle.fileno())
        current, _ = _config(path)
        if current != old:
            raise ValueError("Pi 配置在准备过程中已变化；重新检查后再试。")
        os.replace(temporary, path)
    finally:
        temporary.unlink(missing_ok=True)


def _registration(python: Path, resources: Path, home: Path) -> dict[str, Any]:
    return {
        "type": "stdio",
        "command": str(python),
        "args": ["-X", "utf8", "-B", "-m", "savemyliver", "mcp"],
        "cwd": str(resources.parent),
        "timeout": 3700,
        "env": {
            "SAVEMYLIVER_HOME": str(home),
            "SAVEMYLIVER_RESOURCE_ROOT": str(resources),
            "SAVEMYLIVER_PI_OWNER": PI_OWNER,
        },
    }


def _owned(entry: object, home: Path) -> bool:
    if not isinstance(entry, dict) or not isinstance(entry.get("env"), dict):
        return False
    env = entry["env"]
    return env.get("SAVEMYLIVER_PI_OWNER") == PI_OWNER and env.get("SAVEMYLIVER_HOME") == str(home)


def _same_installation(previous: Path, current: Path) -> bool:
    # A single installation can retain registrations pointing at different release hashes.
    if previous == current:
        return True
    return (
        previous.name == current.name == "resources"
        and previous.parent.parent == current.parent.parent
        and current.parent.parent.name == "packages"
        and all(re.fullmatch(r"package-[0-9a-f]{16}", p.parent.name) for p in (previous, current))
    )


def _managed_server(entry: object, python: Path, resources: Path, home: Path) -> bool:
    if not _owned(entry, home):
        return False
    assert isinstance(entry, dict)
    raw = entry["env"].get("SAVEMYLIVER_RESOURCE_ROOT")
    if not isinstance(raw, str) or not _same_installation(Path(raw), resources):
        return False
    package = Path(raw).parent
    expected = {str(package / "runtime" / "python.exe")}
    if Path(raw) == resources:
        expected.add(str(python))
    return (entry.get("type") == "stdio" and entry.get("cwd") == str(package)
            and isinstance(entry.get("command"), str) and entry["command"] in expected
            and entry.get("args") in (["-X", "utf8", "-B", "-m", "savemyliver", "mcp"],
                                      ["-m", "savemyliver", "mcp"]))


def _profiles(home: Path):
    path = safe_path(home, "local", "pi-skills.json")
    original, state = _config(path)
    agents = state.get("profiles", {})
    if (not isinstance(agents, dict) or len(agents) > 256
            or (original is not None and "profiles" not in state)
            or len({Path(key) for key in agents}) != len(agents)):
        raise ValueError("护肝酱的 Pi 注册记录损坏或超限。")
    return path, original, state, agents


def _profile_dir(raw: str) -> Path:
    path = Path(raw)
    if (not path.is_absolute() or ".." in path.parts or path.drive.startswith("\\\\")
            or path.resolve() != path):
        raise ValueError("Pi 配置目录记录不是本机绝对路径，或已经重定向。")
    return path


def configure_pi(pi_dir: Path, python: Path, resources: Path, home: Path, *, apply: bool, remove: bool) -> dict:
    pi_dir = _profile_dir(str(pi_dir))
    config = pi_dir / "mcp.json"
    existing, doc = _config(config)
    servers = doc.get("mcpServers", {})
    if not isinstance(servers, dict):
        raise ValueError("Pi mcpServers 不是对象，拒绝改写。")
    ours = _managed_server(servers.get(PI_SERVER), python, resources, home)
    if not remove and PI_SERVER in servers and not ours:
        raise ValueError("Pi 已有同名的非托管配置，保留原配置；请手动接入。")
    if not remove and (not python.is_file() or not resources.is_dir()):
        raise ValueError("找不到发行版运行时或资源目录。")

    state_path, old_state, state, destinations = _profiles(home)
    agent = next((key for key in destinations if Path(key) == pi_dir), str(pi_dir))
    tracked = destinations.get(agent, [])
    if not isinstance(tracked, list) or not all(isinstance(item, str) for item in tracked):
        raise ValueError("护肝酱的 Pi 技能路径记录损坏。")
    managed = []
    for item in tracked:
        path = Path(item)
        if (path.name not in SKILLS or path.parent.name != "skills" or not path.is_absolute()
                or ".." in path.parts):
            raise ValueError("Pi 注册记录包含非护肝酱技能路径，拒绝改写。")
        if _same_installation(path.parent.parent, resources):
            managed.append(item)
    settings_path = pi_dir / "settings.json"
    old_settings, settings = _config(settings_path) if not remove or managed else (None, {})
    entries = settings.get("skills", [])
    if not isinstance(entries, list) or not all(isinstance(item, str) for item in entries):
        raise ValueError("Pi skills 不是路径列表，拒绝改写。")
    desired = [str(resources / "skills" / name) for name in SKILLS]
    if not remove and not all((Path(p) / "SKILL.md").is_file() for p in desired):
        raise ValueError("发行包缺少 Pi 技能文件。")
    new_entries = list(entries)
    for item in dict.fromkeys(managed):
        if item in new_entries and (remove or item not in desired):
            new_entries.remove(item)  # Never erase an extra occurrence added by the user.
    newly_tracked = [item for item in tracked if item not in managed]
    if not remove:
        for p in desired:
            if p not in new_entries:
                new_entries.append(p)
                newly_tracked.append(p)
            elif p in managed:
                newly_tracked.append(p)
    if remove:
        new_servers = {k: v for k, v in servers.items() if k != PI_SERVER or not ours}
    else:
        previous_entry = servers.get(PI_SERVER, {})
        registration = _registration(python, resources, home)
        new_servers = {**servers, PI_SERVER: {**previous_entry, **registration, "timeout": previous_entry.get("timeout", registration["timeout"]), "env": {
            **previous_entry.get("env", {}), **registration["env"],
        }}}
    changes = []
    if new_servers != servers:
        changes.append(config)
    if new_entries != entries:
        changes.append(settings_path)
    updated = dict(destinations)
    # Even when the user already listed all skills we still own the new MCP entry.
    if not remove or newly_tracked:
        updated[agent] = newly_tracked
    elif managed or ours or not _owned(servers.get(PI_SERVER), home):
        updated.pop(agent, None)
    if len(updated) > 256:
        raise ValueError("Pi 配置目录过多。")
    if apply:
        # Persist ownership before registration. On removal, clear it only after both
        # host files have succeeded, so interrupted cleanups are safe to retry.
        preserved = dict(destinations)
        if not remove:
            preserved[agent] = list(dict.fromkeys([*tracked, *newly_tracked]))
            if preserved != destinations:
                recovery = {**state, "profiles": preserved}
                _json_replace(state_path, old_state, recovery)
                old_state, saved = _config(state_path)
                if saved != recovery:
                    raise ValueError("Pi 注册记录已被其他进程修改，请重试。")
        if config in changes:
            _json_replace(config, existing, {**doc, "mcpServers": new_servers})
        if settings_path in changes:
            _json_replace(settings_path, old_settings, {**settings, "skills": new_entries})
        if updated != preserved:
            _json_replace(state_path, old_state, {**state, "profiles": updated})

    return {
        "status": "applied" if apply else "preview",
        "host": "pi",
        "operation": "remove" if remove else "register",
        "config_files": [str(p) for p in changes],
        "restart_required": bool(changes),
        "mcp_registration": None if remove else _registration(python, resources, home),
        "skills": [] if remove else desired,
        "pi_cli_on_path": shutil.which("pi") is not None,
    }


def remove_pi_profiles(python: Path, resources: Path, home: Path, *, apply: bool,
                       pi_dir: Path | None = None) -> dict:
    """Unregister only recorded profiles and an explicitly supplied legacy location."""
    _, _, _, destinations = _profiles(home)
    agents = {_profile_dir(raw) for raw in destinations}
    if pi_dir is not None:
        agents.add(pi_dir)
    changes = []
    # Preflight every tracked config before touching any host. A failed write stops
    # the installer before it removes the runtime and its retry command.
    for write in ([False, True] if apply else [False]):
        changes = []
        for agent in sorted(agents):
            try:
                plan = configure_pi(agent, python, resources, home, apply=write, remove=True)
            except (OSError, ValueError, RuntimeError) as exc:
                raise ValueError(f"无法清理 Pi 目录 {agent}：{exc}。请修复后重试。") from exc
            changes.extend(plan["config_files"])
    return {
        "status": "applied" if apply else "preview",
        "host": "pi",
        "operation": "remove-all",
        "profile_count": len(agents),
        "config_files": changes,
        "restart_required": bool(changes),
    }


def doctor(home: Path, resources: Path, pi_dir: Path, probe_url: str | None) -> dict:
    result: dict[str, Any] = {
        "platform": sys.platform,
        "runtime_version": __version__,
        "home": str(home),
        "resources": str(resources),
        "resources_ready": all((resources / name).is_dir() for name in ("event_packs", "game_packs", "skills")),
        "desktop_companion_present": (resources.parent / "savemyliver-hud.exe").is_file(),
        "pi_cli_on_path": shutil.which("pi") is not None,
        "pi_status": "manual_setup_required",
        "yomori": {"status": "not_checked"},
    }
    try:
        _, doc = _config(pi_dir / "mcp.json")
        server = doc.get("mcpServers", {}).get(PI_SERVER)
        if server:
            result["pi_status"] = "registered" if _owned(server, home) else "existing_unmanaged"
    except (OSError, ValueError, AttributeError):
        result["pi_status"] = "config_unreadable"
    if probe_url is not None:
        url = validate_yomori_url(probe_url)
        try:
            envelope = call_mcp("yomori_status", {"log_lines": 0}, url=url, timeout=2.0)
            data = envelope.get("structuredContent")
            if not isinstance(data, dict):
                content = envelope.get("content", [])
                data = json.loads(content[0].get("text", "{}")) if content else {}
            channels = data.get("channels", [])
            identity = describe_endpoint(url, timeout=2.0)
            missing = sorted({"yomori_screenshot", "yomori_input", "yomori_stop"} - set(identity["tools"]))
            result["yomori"] = {
                "status": "connected" if isinstance(channels, list) else "unexpected_reply",
                "endpoint": url,
                "channels": len(channels) if isinstance(channels, list) else 0,
                "online": sum(1 for ch in channels if isinstance(ch, dict) and ch.get("agentOnline"))
                if isinstance(channels, list) else 0,
                "control_allowed": data.get("controlAllowed") is True,
                "version": identity["version"],
                "activity_input_tools_ready": not missing,
                "missing_activity_tools": missing,
            }
        except (OSError, TypeError, ValueError, RuntimeError, AttributeError, IndexError):
            result["yomori"] = {
                "status": "not_ready", "endpoint": url,
                "next": "打开已安装的 Yomori，在设置内启用本机 MCP；如无现有安装，使用官方版本并完成通道授权。",
            }
    return result


def demo(home: Path, pause: float) -> dict:
    from savemyliver.catalog.registry import Registry
    from savemyliver.orchestration.simulation import run_demo
    from savemyliver.orchestration.task_status import TaskRun

    task = TaskRun(home, "hsr.example-event", game="hsr")
    for phase in ("准备本地模拟环境", "读取模拟画面", "核对模拟结果"):
        if task.stop_requested():
            task.update("cancelled", step="用户停止演示")
            return {"status": "cancelled", "run_id": task.run_id, "mode": "simulation", "input_sent": False}
        task.update("running", step=phase)
        time.sleep(pause)
    if task.stop_requested():
        task.update("cancelled", step="用户停止演示")
        return {"status": "cancelled", "run_id": task.run_id, "mode": "simulation", "input_sent": False}
    try:
        with Registry(home / "data" / "events.sqlite", home=home) as registry:
            registry.index(home / "event_packs")
            outcome = asyncio.run(run_demo(home, registry))
    except (OSError, RuntimeError, ValueError, KeyError):
        outcome = {"success": False}
    succeeded = outcome.get("success") is True
    status = "succeeded" if succeeded else "failed"
    task.update(status, step="模拟演示完成" if succeeded else "模拟演示未通过")
    return {"status": status, "run_id": task.run_id, "mode": "simulation", "input_sent": False,
            "simulation_run_id": outcome.get("run_id")}


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="SaveMyLiver Windows 发行版准备工具")
    parser.add_argument("--home", type=Path, default=os.environ.get("SAVEMYLIVER_HOME") or _default_home())
    parser.add_argument("--resources", type=Path, default=os.environ.get("SAVEMYLIVER_RESOURCE_ROOT"))
    parser.add_argument("--pi-dir", type=Path)
    commands = parser.add_subparsers(dest="command", required=True)
    pi = commands.add_parser("pi")
    pi.add_argument("--apply", action="store_true")
    scope = pi.add_mutually_exclusive_group()
    scope.add_argument("--remove", action="store_true", help="仅注销所选 Pi 目录")
    scope.add_argument("--remove-all", action="store_true", help="注销本安装登记过的全部 Pi 目录")
    check = commands.add_parser("doctor")
    check.add_argument("--probe-yomori", nargs="?", const=DEFAULT_YOMORI_MCP_URL)
    check.add_argument("--json", action="store_true", help="机器可读报告（默认也是 JSON）")
    approval = commands.add_parser("approve-draft")
    approval.add_argument("event_id")
    approval.add_argument("--digest", required=True)
    demo_cmd = commands.add_parser("demo")
    demo_cmd.add_argument("--step-delay", type=float, default=1.0, choices=(0.0, 0.5, 1.0, 2.0))
    args = parser.parse_args(argv)
    try:
        home = _absolute(args.home)
        pi_dir = _absolute(args.pi_dir) if args.pi_dir else None
        python = Path(sys.executable).resolve()
        resources = _absolute(args.resources) if args.resources else python.parent.parent / "resources"
        if args.command == "pi" and args.remove_all:
            result = remove_pi_profiles(python, resources, home, apply=args.apply, pi_dir=pi_dir)
        elif args.command == "pi":
            result = configure_pi(pi_dir or _absolute(_default_pi_dir()), python, resources, home,
                                  apply=args.apply, remove=args.remove)
        elif args.command == "doctor":
            result = doctor(home, resources, pi_dir or _absolute(_default_pi_dir()), args.probe_yomori)
        else:
            if resources.is_dir():
                os.environ["SAVEMYLIVER_RESOURCE_ROOT"] = str(resources)
            os.environ["SAVEMYLIVER_HOME"] = str(home)
            if args.command == "approve-draft":
                from savemyliver.catalog.distribution import approve_local_pack

                result = approve_local_pack(home, args.event_id, args.digest)
            else:
                result = demo(home, args.step_delay)
        print(json.dumps(result, ensure_ascii=False))
        return 1 if result.get("status") == "failed" else 0
    except (OSError, ValueError, RuntimeError) as exc:
        print(json.dumps({"status": "blocked", "reason": str(exc)}, ensure_ascii=False), file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
