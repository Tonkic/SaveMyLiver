"""Read-only preflight check for SaveMyLiver's third_party/OneDragon environment."""

from __future__ import annotations

import argparse
import json
import sys
from pathlib import Path

import yaml


def inspect_onedragon(od_root: Path) -> dict[str, object]:
    od_root = od_root.resolve(strict=True)
    src_dir = od_root / "src"
    launcher_py = src_dir / "zzz_od" / "application" / "zzz_application_launcher.py"
    if not launcher_py.is_file():
        raise ValueError(f"OneDragon launcher is missing: {launcher_py}")

    if str(src_dir) not in sys.path:
        sys.path.insert(0, str(src_dir))

    import one_dragon  # noqa: F401
    import zzz_od  # noqa: F401

    account_yml = od_root / "config" / "01" / "game_account.yml"
    game_path = ""
    game_path_exists = False
    if account_yml.is_file():
        raw = yaml.safe_load(account_yml.read_text(encoding="utf-8")) or {}
        if isinstance(raw, dict) and isinstance(raw.get("game_path"), str):
            game_path = raw["game_path"].strip()
            game_path_exists = bool(game_path) and Path(game_path).is_file()

    return {
        "root": str(od_root),
        "python": sys.executable,
        "launcher": str(launcher_py),
        "instance01Configured": account_yml.is_file(),
        "gamePath": game_path,
        "gamePathExists": game_path_exists,
    }


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("onedragon_root", type=Path)
    args = parser.parse_args()
    info = inspect_onedragon(args.onedragon_root)
    if not info["gamePathExists"]:
        raise SystemExit(f"Configured ZenlessZoneZero.exe does not exist: {info['gamePath']!r}")
    print(json.dumps(info, ensure_ascii=False))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
