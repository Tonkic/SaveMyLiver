"""Tests for portable per-device local/profile.yaml, `savemyliver setup`, and SRA runner resolution."""

from __future__ import annotations

import importlib.util
from pathlib import Path

import pytest

from savemyliver.catalog.profile import (
    DEFAULT_YOMORI_URL,
    build_profile,
    configured_targets_summary,
    inspect_profile_readiness,
    is_placeholder_target,
    load_profile,
    parse_game_overrides,
    resolve_game_target,
    resolve_yomori_url,
    save_profile,
)
from savemyliver.commands.main import dispatch, parser


def _load_sra_runner():
    spec = importlib.util.spec_from_file_location(
        "yomori_sra_runner",
        Path(__file__).resolve().parents[1] / "tools" / "yomori_sra_runner.py",
    )
    assert spec and spec.loader
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


def test_default_targets_are_generic_placeholders_not_machine_names() -> None:
    profile = build_profile(["hsr,zzz,ef,ww"])
    for gid, entry in profile.games.items():
        assert is_placeholder_target(entry.target), f"{gid} default target should be placeholder"
        assert "gamer" not in entry.target.lower()


def test_build_and_save_profile_writes_local_dir_and_filters_carriers(tmp_path) -> None:
    profile = build_profile(
        ["hsr,zzz"],
        target_overrides={"hsr": "MyHsrChannel", "zzz": "MyZzzChannel"},
        channel_id_overrides={"hsr": "chan-hsr-1"},
    )
    saved = save_profile(tmp_path, profile)
    assert saved == tmp_path / "local" / "profile.yaml"
    assert (tmp_path / "local" / "scripts").is_dir()

    loaded = load_profile(tmp_path)
    assert loaded is not None
    assert list(loaded.games.keys()) == ["hsr", "zzz"]
    assert loaded.games["hsr"].daily_script == "sra"
    assert loaded.games["zzz"].daily_script == "onedragon"
    assert resolve_game_target(tmp_path, "hsr") == "MyHsrChannel"
    assert resolve_game_target(tmp_path, "ef") is None

    readiness = inspect_profile_readiness(tmp_path, loaded)
    assert readiness["configured"] is True
    assert readiness["using_legacy_path"] is False
    assert readiness["unset_targets"] == []
    assert readiness["required_carriers"] == ["yomori"]
    components = {item["component"] for item in readiness["checks"]}
    assert components == {"yomori", "sra", "onedragon"}
    carrier = next(item for item in readiness["checks"] if item["component"] == "yomori")
    assert "https://gitee.com/AITNR/Yomori/releases)" in carrier["install_hint"]

    summary = configured_targets_summary(tmp_path)
    assert summary["hsr"]["target"] == "MyHsrChannel"
    assert summary["hsr"]["target_configured"] is True
    assert summary["hsr"]["channel_id"] == "chan-hsr-1"


def test_legacy_runs_profile_yaml_fallback(tmp_path) -> None:
    legacy = tmp_path / "runs" / "profile.yaml"
    legacy.parent.mkdir(parents=True, exist_ok=True)
    legacy.write_text(
        "version: 1\ngames:\n  hsr:\n    enabled: true\n    backend: yomori\n    target: LegacyChan\n    daily_script: none\n",
        encoding="utf-8",
    )
    loaded = load_profile(tmp_path)
    assert loaded is not None
    assert loaded.games["hsr"].target == "LegacyChan"
    readiness = inspect_profile_readiness(tmp_path, loaded)
    assert readiness["using_legacy_path"] is True


def test_ww_only_profile_requires_yomori(tmp_path) -> None:
    profile = build_profile(["ww"], enable_daily=False, target_overrides={"ww": "yomori:ChannelW"})
    readiness = inspect_profile_readiness(tmp_path, profile)
    assert readiness["required_carriers"] == ["yomori"]
    assert all(item["type"] != "daily_script" for item in readiness["checks"])


def test_resolve_yomori_url_precedence(tmp_path, monkeypatch) -> None:
    monkeypatch.delenv("SAVEMYLIVER_YOMORI_URL", raising=False)
    assert resolve_yomori_url(tmp_path) == DEFAULT_YOMORI_URL

    profile = build_profile(
        ["hsr"],
        target_overrides={"hsr": "ChanA"},
        yomori_url="http://127.0.0.1:23199/mcp/",
    )
    save_profile(tmp_path, profile)
    assert resolve_yomori_url(tmp_path) == "http://127.0.0.1:23199/mcp/"

    monkeypatch.setenv("SAVEMYLIVER_YOMORI_URL", "http://127.0.0.1:24000/mcp/")
    assert resolve_yomori_url(tmp_path) == "http://127.0.0.1:24000/mcp/"
    assert resolve_yomori_url(tmp_path, yomori_url="http://127.0.0.1:25000/mcp/") == "http://127.0.0.1:25000/mcp/"


def test_setup_cli_creates_profile_and_doctor_reports_it(tmp_path) -> None:
    (tmp_path / "event_packs").mkdir()
    setup_args = parser().parse_args(
        [
            "--root",
            str(tmp_path),
            "setup",
            "--games",
            "hsr",
            "ef",
            "--no-daily",
            "--target",
            "ef=SlotA",
            "--game-exe",
            "hsr=C:/Games/StarRail.exe",
        ]
    )
    setup_out = dispatch(setup_args)
    assert setup_out["readiness"]["enabled_games"] == ["hsr", "ef"]
    assert setup_out["readiness"]["unset_targets"] == ["hsr"]
    assert setup_out["profile"]["games"]["ef"]["daily_script"] == "none"
    assert setup_out["profile"]["games"]["hsr"]["game_exe"] == "C:/Games/StarRail.exe"
    assert resolve_game_target(tmp_path, "hsr") is None
    assert resolve_game_target(tmp_path, "ef") == "SlotA"

    doctor_args = parser().parse_args(["--root", str(tmp_path), "doctor"])
    doctor_out = dispatch(doctor_args)
    assert doctor_out["profile"]["configured"] is True
    assert doctor_out["profile"]["enabled_games"] == ["hsr", "ef"]


def test_invalid_inputs_and_override_typos_rejected() -> None:
    with pytest.raises(ValueError, match="Unsupported game id"):
        build_profile(["unknown"])
    with pytest.raises(ValueError, match="Unsupported daily script"):
        build_profile(["hsr"], daily_overrides={"hsr": "custom"})
    with pytest.raises(ValueError, match="expects GAME=VALUE"):
        parse_game_overrides(["hsr_no_equals"], flag="--target")
    with pytest.raises(ValueError, match="empty value"):
        parse_game_overrides(["hsr="], flag="--target")
    with pytest.raises(ValueError, match="unselected game"):
        build_profile(["hsr"], target_overrides={"zzz": "SlotA"})


def test_doctor_survives_corrupted_profile_yaml(tmp_path) -> None:
    (tmp_path / "event_packs").mkdir()
    bad = tmp_path / "local" / "profile.yaml"
    bad.parent.mkdir(parents=True, exist_ok=True)
    bad.write_text("games: [not-a-mapping", encoding="utf-8")

    doctor_args = parser().parse_args(["--root", str(tmp_path), "doctor"])
    doctor_out = dispatch(doctor_args)
    assert doctor_out["profile"]["configured"] is False
    assert "Failed to load local/profile.yaml" in doctor_out["profile"]["error"]


def test_sra_runner_reads_game_exe_and_overlay_from_local_profile(tmp_path, monkeypatch) -> None:
    runner = _load_sra_runner()
    fake_exe = tmp_path / "games" / "CustomStarRail.exe"
    fake_exe.parent.mkdir(parents=True, exist_ok=True)
    fake_exe.write_bytes(b"MZ")
    fake_overlay = tmp_path / "local" / "scripts" / "custom_sra.json"
    fake_overlay.parent.mkdir(parents=True, exist_ok=True)
    fake_overlay.write_text("{}", encoding="utf-8")

    # Relative game_exe resolves against repo_root, matching script_config behavior.
    profile = build_profile(
        ["hsr"],
        target_overrides={"hsr": "ChanHsr"},
        game_exe_overrides={"hsr": "games/CustomStarRail.exe"},
        script_config_overrides={"hsr": "local/scripts/custom_sra.json"},
    )
    save_profile(tmp_path, profile)
    monkeypatch.delenv("SAVEMYLIVER_HSR_EXE", raising=False)

    assert runner._detect_starrail_exe(repo_root=tmp_path) == fake_exe
    assert runner._resolve_default_overlay(repo_root=tmp_path) == fake_overlay


def test_sra_runner_explicit_missing_game_exe_raises_and_no_partial_legacy_fallback(tmp_path) -> None:
    runner = _load_sra_runner()
    with pytest.raises(FileNotFoundError, match="Explicit --game-exe not found"):
        runner._detect_starrail_exe(explicit_exe=tmp_path / "missing.exe", repo_root=tmp_path)

    # When local/profile.yaml exists without game_exe, do NOT leak stale value from legacy runs/profile.yaml.
    legacy = tmp_path / "runs" / "profile.yaml"
    legacy.parent.mkdir(parents=True, exist_ok=True)
    legacy.write_text(
        "version: 1\ngames:\n  hsr:\n    enabled: true\n    backend: yomori\n    target: Old\n    game_exe: C:/Old/StarRail.exe\n",
        encoding="utf-8",
    )
    save_profile(tmp_path, build_profile(["hsr"], target_overrides={"hsr": "NewChan"}))
    assert runner._read_profile_hsr_field(tmp_path, "game_exe") == ""


def test_sra_bootstrap_explicit_none_overlay_disables_default() -> None:
    import inspect

    runner = _load_sra_runner()
    sig = inspect.signature(runner.bootstrap_safe_sra_profile)
    assert sig.parameters["task_overlay"].default is runner._UNSET
    base = {"receiveRewards": {"enabled": True}}
    merged, changed = runner.merge_safe_task_overlay(base, None)
    assert merged == base and changed is False


def test_mcp_cli_subcommand_delegates_and_doctor_reports_vision_backend(monkeypatch, tmp_path) -> None:
    from savemyliver.commands.main import main
    from savemyliver.interfaces import game_mcp

    (tmp_path / "event_packs").mkdir()
    doctor_out = dispatch(parser().parse_args(["--root", str(tmp_path), "doctor"]))
    assert doctor_out["vision_backend"] in {"cv2", "numpy"}

    prof = build_profile(["hsr", "zzz", "ef"])
    readiness = inspect_profile_readiness(tmp_path, prof)
    by_game = {item["game"]: item for item in readiness["checks"] if item["type"] == "daily_script"}
    assert by_game["hsr"]["yomori_script_id"] == "sra"
    assert by_game["zzz"]["yomori_script_id"] == "zzz"
    assert by_game["ef"]["yomori_script_id"] == "okef"

    captured: list[list[str]] = []
    monkeypatch.setattr(game_mcp, "main", lambda argv=None: captured.append(list(argv or [])))

    assert main(["mcp", "--root", str(tmp_path)]) == 0
    assert captured[-1] == ["--root", str(tmp_path.resolve())]

    assert (
        main(
            [
                "--root",
                str(tmp_path),
                "mcp",
                "--yomori-url",
                "http://127.0.0.1:23199/mcp/",
            ]
        )
        == 0
    )
    assert captured[-1] == [
        "--root",
        str(tmp_path.resolve()),
        "--yomori-url",
        "http://127.0.0.1:23199/mcp/",
    ]


def test_legacy_device_cannot_become_channel(tmp_path):
    import yaml

    profile = build_profile(["ww", "hsr"], target_overrides={"hsr": "Alpha"}, yomori_launch_task="Launch")
    path = save_profile(tmp_path, profile)
    raw = profile.model_dump()
    raw["endpoints"]["rustdesk_url"] = "obsolete"
    raw["games"]["ww"].update(backend="rustdesk", target="123456", channel_id="123456")
    path.write_text(yaml.safe_dump(raw), encoding="utf-8")
    migrated = load_profile(tmp_path)
    assert migrated.endpoints.yomori_launch_task == "Launch"
    assert migrated.games["hsr"] == profile.games["hsr"]
    assert not migrated.games["ww"].channel_id and resolve_game_target(tmp_path, "ww") is None
    with pytest.raises(ValueError):
        build_profile(["ww"], target_overrides={"ww": "rustdesk:123456"})
