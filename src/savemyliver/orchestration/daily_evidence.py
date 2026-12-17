"""Bounded, local, same-run script signals. Never expose original log lines or infer rewards."""

import hashlib
import os
import re
from datetime import date
from pathlib import Path

from savemyliver.knowledge.storage import read_json, safe_path

SIGNALS = {
    "hsr": {
        "training_reward_step_finished": "任务完成：领取每日实训奖励",
        "exit_game": "退出游戏",
        "routine_finished": "All tasks completed.",
        "guide_timeout": "等待指南界面超时",
    },
    "zzz": {
        "bakery_finished": "指令[ 吼吼饼铺 ] 执行成功",
        "activity_reward_claimed": "返回状态 日常奖励领取成功",
        "routine_finished": "指令[ 一条龙 ] 执行成功 返回状态 全部结束",
        "bakery_text_not_found": "指令[ 吼吼饼铺 ] 节点 移动交互 -> 领取奖励 返回状态 未识别目标文本",
    },
    "ef": {
        "task_executor_finished": "TaskExecutor:Successfully Executed Task, Exiting Game and App!",
        "reward_step_finished": "DailyRewardTask:日常奖励领取完成",
        "map_not_detected": "未检测到地图状态",
        "map_failed": "进入地图失败",
        "regional_trade_failed": "RegionalBuildTask:买卖货失败:",
        "craft_equipment_failed": "DailyTask:任务 ⭐造装备 执行失败",
        "task_failure_markers": "DailyTask:任务失败标记 |",
        "sanity_item_use_events": "DailyBattleTask:已使用 ",
        "sanity_spent": "DailyBattleTask:扣除本轮消耗理智:",
        "battle_reward_missing": "DailyBattleTask:未发现奖励领取点",
        "execution_aborted": "DailyTask:发生异常，终止游戏",
    },
}


def script_root(root):
    override = os.environ.get("SAVEMYLIVER_SCRIPT_ROOT")
    settings = safe_path(root, "local", "script-root.json")
    if not override and settings.is_file():
        override = read_json(settings)["third_party"]
    base = Path(override or root / "third_party")
    if not base.is_absolute() or base.drive.startswith("\\\\"):
        raise ValueError("script root must be a local absolute path")
    return base


def log_file(root, game):
    base = script_root(root)
    path = {"hsr": ("SRA", "log", f"SRA{date.today():%Y%m%d}.log"),
            "zzz": ("OneDragon", ".log", "log.txt"),
            "ef": ("OK-EF", "logs", "ok-script.log")}[game]
    return safe_path(base, *path)


def boundary(stream, offset):
    stream.seek(max(0, offset - 128))
    return hashlib.sha256(stream.read(min(offset, 128))).hexdigest()


def baseline(root, game):
    try:
        path = log_file(root, game)
        key = hashlib.sha256(str(path).encode()).hexdigest()
        if not path.is_file():
            return {"file": key, "offset": 0}
        with path.open("rb") as stream:
            stat = os.fstat(stream.fileno())
            return {"file": key, "offset": stat.st_size, "inode": stat.st_ino,
                    "boundary": boundary(stream, stat.st_size)}
    except (OSError, ValueError):
        return {}


def inspect_log(root, game, start, since):
    try:
        path = log_file(root, game)
        if not start or start.get("file") != hashlib.sha256(str(path).encode()).hexdigest():
            return {"log": "unavailable"}
        with path.open("rb") as stream:
            stat = os.fstat(stream.fileno())
            offset = start["offset"]
            if stat.st_mtime < since or stat.st_size <= offset:
                return {"log": "no_new_data"}
            if "inode" in start and (stat.st_ino != start["inode"]
                                     or boundary(stream, offset) != start["boundary"]):
                return {"log": "rotated"}
            limit = 2 * 1024 * 1024
            stream.seek(max(offset, stat.st_size - limit))
            text = stream.read(limit).decode("utf-8", "replace")
        markers = {name: text.count(pattern) for name, pattern in SIGNALS[game].items() if pattern in text}
        if re.search(r"\b(?:ERROR|CRITICAL|Traceback)\b", text):
            markers["errors_present"] = True
        return {"log": "new_data", "signals": markers, "partial": stat.st_size - offset > limit}
    except (OSError, ValueError):
        return {"log": "unavailable"}
