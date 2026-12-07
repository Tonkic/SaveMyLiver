"""Tests for dynamic local game/script profile and `savemyliver setup`."""

from __future__ import annotations

import pytest

from savemyliver.catalog.profile import (
    build_profile,
    inspect_profile_readiness,
    load_profile,
    save_profile,
)
from savemyliver.commands.main import dispatch, parser


def test_build_and_save_profile_filters_carriers_and_scripts(tmp_path) -> None:
    profile = build_profile(["hsr,zzz"], target_overrides={"hsr": "Gamer2"})
    save_profile(tmp_path, profile)
    loaded = load_profile(tmp_path)
    assert loaded is not None
    assert list(loaded.games.keys()) == ["hsr", "zzz"]
    assert loaded.games["hsr"].daily_script == "sra"
    assert loaded.games["zzz"].daily_script == "onedragon"

    readiness = inspect_profile_readiness(tmp_path, loaded)
    assert readiness["configured"] is True
    assert readiness["required_carriers"] == ["yomori"]
    components = {item["component"] for item in readiness["checks"]}
    assert components == {"yomori", "sra", "onedragon"}


def test_ww_only_profile_requires_rustdesk_not_yomori(tmp_path) -> None:
    profile = build_profile(["ww"], enable_daily=False, target_overrides={"ww": "rustdesk:123456"})
    readiness = inspect_profile_readiness(tmp_path, profile)
    assert readiness["required_carriers"] == ["rustdesk"]
    assert all(item["component"] != "yomori" for item in readiness["checks"])
    assert all(item["type"] != "daily_script" for item in readiness["checks"])


def test_setup_cli_creates_profile_and_doctor_reports_it(tmp_path) -> None:
    (tmp_path / "event_packs").mkdir()
    setup_args = parser().parse_args(
        ["--root", str(tmp_path), "setup", "--games", "hsr", "ef", "--no-daily", "--target", "ef=Gamer"]
    )
    setup_out = dispatch(setup_args)
    assert setup_out["readiness"]["enabled_games"] == ["hsr", "ef"]
    assert setup_out["profile"]["games"]["ef"]["daily_script"] == "none"

    doctor_args = parser().parse_args(["--root", str(tmp_path), "doctor"])
    doctor_out = dispatch(doctor_args)
    assert doctor_out["profile"]["configured"] is True
    assert doctor_out["profile"]["enabled_games"] == ["hsr", "ef"]


def test_invalid_game_id_rejected() -> None:
    with pytest.raises(ValueError, match="Unsupported game id"):
        build_profile(["unknown"])


def test_unsupported_daily_script_rejected() -> None:
    with pytest.raises(ValueError, match="Unsupported daily script"):
        build_profile(["hsr"], daily_overrides={"hsr": "custom"})


def test_doctor_survives_corrupted_profile_yaml(tmp_path) -> None:
    (tmp_path / "event_packs").mkdir()
    bad = tmp_path / "runs" / "profile.yaml"
    bad.parent.mkdir(parents=True, exist_ok=True)
    bad.write_text("games: [not-a-mapping", encoding="utf-8")

    doctor_args = parser().parse_args(["--root", str(tmp_path), "doctor"])
    doctor_out = dispatch(doctor_args)
    assert doctor_out["profile"]["configured"] is False
    assert "Failed to load runs/profile.yaml" in doctor_out["profile"]["error"]
