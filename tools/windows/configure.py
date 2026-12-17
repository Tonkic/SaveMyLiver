"""Installed HUD worker. Configuration and daily dispatch use the same gates as the Agent."""

import asyncio
import json
import os
import sys
from pathlib import Path

from savemyliver.backends.yomori import conditional_queue
from savemyliver.catalog.layout import resolve_root
from savemyliver.catalog.profile import YOMORI_RELEASE_URL, load_profile, resolve_yomori_url
from savemyliver.commands.product import _registration
from savemyliver.orchestration import onboarding

GUIDE = (
    "请用护肝酱 game_setup 只读检查并指导配置四游日常，复用现有任务。"
    "修改前让我确认准确通道、专用脚本与 taskRef；不要启动游戏或队列。"
    "鸣潮单独监督。完成后按通道 daily_plan 预检，列出任务、资源和收尾。"
)


def copy_text(text):
    import win32clipboard

    win32clipboard.OpenClipboard()
    try:
        win32clipboard.EmptyClipboard()
        win32clipboard.SetClipboardText(text, win32clipboard.CF_UNICODETEXT)
    finally:
        win32clipboard.CloseClipboard()


def dialog(text, *, confirm=False):
    import ctypes

    # Yes/No, default No; informational messages cannot authorize a run.
    return ctypes.windll.user32.MessageBoxW(None, text, "护肝酱 · 每日队列", 0x134 if confirm else 0x40) == 6


async def call(server, name, **kwargs):
    reply = await server.call_tool(name, kwargs)
    return reply[1] if isinstance(reply, tuple) else json.loads(reply[0].text)


def settings(root, url):
    status = onboarding.rpc(url, "yomori_status", log_lines=0)
    if issue := onboarding.controller_issue(status):
        raise ValueError(issue)
    channels = onboarding.public_channels(status)
    profile = load_profile(root)
    return {"channels": {c["id"]: c.get("name") or c["id"] for c in channels.values()},
            "current": {g: p.target for g, p in profile.games.items() if p.enabled} if profile else {}}


async def save_binding(root, url, server, changes):
    if not isinstance(changes, dict) or len(changes) != 1:
        raise ValueError("select one game and channel")
    game, channel = next(iter(changes.items()))
    result = await call(server, "game_setup", action="bind", bindings=changes)
    if result.get("bound") != [game] or result.get("queue_started") is not False:
        raise ValueError("unconfirmed binding")
    current = settings(root, url)
    if current["current"].get(game) != f"yomori:{channel}" or channel not in current["channels"]:
        raise ValueError("binding changed before readback")
    return current


def review_lines(plan, channel, games):
    scope = plan["approved_scope"]
    order, tasks = plan["queue_order"], scope["tasks"]
    if (scope.get("contract") != "conditional-queue-v1" or scope.get("scope_channel") != channel
            or not conditional_queue.token(scope.get("controller_id"))
            or not all(conditional_queue.digest(scope.get(k)) for k in ("revision", "finish_digest"))
            or plan.get("finish_channel_ids") != [channel] or set(plan["games"]) != set(games)
            or sorted(order) != sorted(games) or len(tasks) != len(games)):
        raise ValueError("incomplete reviewed scope")
    lines, ids = [], set()
    for n, (game, item) in enumerate(zip(order, tasks, strict=True), 1):
        row = plan["games"][game]
        name, ref = row["task"], item["task_id"]
        if (row["channel_id"] != channel or item["channel_id"] != channel
                or not conditional_queue.digest(item["binding_digest"])
                or not conditional_queue.token(ref) or ref in ids
                or not name.strip() or not name.isprintable() or len(name) > 100):
            raise ValueError("invalid reviewed task")
        ids.add(ref)
        lines.append(f"{n}. {game}：{name}（ID：{ref}）")
    return "\n".join(lines)


async def daily(root, server):
    profile = load_profile(root)
    groups = {}
    for game, entry in (profile.games.items() if profile else ()):
        if game in ("hsr", "zzz", "ef") and entry.enabled and entry.channel_id and entry.daily_task_ref:
            groups.setdefault(entry.channel_id, []).append(game)
    if not groups:
        dialog("没有已绑定的脚本任务。请先复制每日配置提示词，核对并绑定 taskRef。鸣潮需单独监督。")
        return
    for channel, games in groups.items():
        if not conditional_queue.token(channel):
            dialog("未启动。请重新核对游戏通道 ID。")
            return
        if len(groups) > 1 and not dialog(f"预检通道 {channel}（{', '.join(games)}）？否：跳过此组。", confirm=True):
            continue
        plan = await call(server, "daily_plan", games=games, scope_channel=channel)
        if (plan.get("ready") is not True or plan.get("execution_supported") is not True
                or plan.get("scope_channel") != channel or plan.get("phases") != ["queue"] or not plan.get("plan_id")):
            if "uu_session_fix_busy" in plan.get("blockers", []):
                dialog("未启动。UU 会话修正尚未结束。请等待结束后重新预检，不切换通道、不复用旧计划。")
            else:
                dialog(f"未启动。请核对：{plan.get('next') or plan.get('blockers') or '游戏配置'}")
            return
        try:
            ordered = review_lines(plan, channel, games)
        except (KeyError, TypeError, ValueError, AttributeError):
            dialog("未启动。预检任务范围不完整或已变化，请重新核对。")
            return
        review = (f"通道：{channel}\n执行顺序：\n{ordered}"
                  + "\n可能消耗游戏资源。请在 Yomori 核对全部启用任务、账号、消耗设置和隐藏收尾（保持会话 Keep）。"
                    "\n确认范围及收尾并立即执行这一个通道？")
        if not dialog(review, confirm=True):
            return
        pid = plan["plan_id"]
        try:
            reply = await call(server, "daily_run", plan_id=pid, confirm_scope=True, confirm_finish=True)
            state = reply.get("state", "unknown")
        except Exception:
            state = "unknown"
        dialog(f"派发状态：{state}。不代表领奖成功。请用 daily_report 查询原计划 {pid}，不要重复启动。")
        return


async def main(mode):
    package = Path(__file__).resolve().parent
    resources = package / "resources"
    os.environ["SAVEMYLIVER_RESOURCE_ROOT"] = str(resources)
    root = resolve_root()
    if mode == "copy":
        entry = _registration(Path(sys.executable), resources, root)
        copy_text(json.dumps({"mcpServers": {"savemyliver": entry}}, ensure_ascii=False, indent=2))
    elif mode == "guide":
        copy_text(GUIDE)
    elif mode in ("download", "folder"):
        os.startfile(YOMORI_RELEASE_URL if mode == "download" else package)
    else:
        url = resolve_yomori_url(root)
        if mode in ("save", "daily"):
            from savemyliver.interfaces.game_mcp import create_server

            server = create_server(root, yomori_url=url)
            if mode == "daily":
                return await daily(root, server)
            print(json.dumps(await save_binding(root, url, server, json.load(sys.stdin))))
            return
        elif mode not in ("startup", "refresh"):
            raise ValueError("unknown desktop action")
        print(json.dumps(settings(root, url)))


if __name__ == "__main__":
    asyncio.run(main(sys.argv[1]))
