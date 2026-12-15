"""Build and test a non-editable Linux wheel with read-only release resources."""

import argparse
import json
import os
import subprocess
import sys
import tempfile
from pathlib import Path

from windows_bundle import copy_resources

ROOT = Path(__file__).resolve().parents[2]


def smoke(work: Path, *, uv: str = "uv", offline: bool = False) -> dict:
    work = work.resolve()
    env = {
        key: value for key, value in os.environ.items()
        if not key.startswith(("PYTHON", "SAVEMYLIVER_"))
        and key not in {"VIRTUAL_ENV", "UV_PROJECT_ENVIRONMENT"}
    }
    environment = work / "venv"
    env["UV_PROJECT_ENVIRONMENT"] = str(environment)
    python = environment / "bin/python"
    uv_base = [uv, "--offline"] if offline else [uv]

    def command(args: list[str | Path], cwd: Path, variables: dict = env):
        return subprocess.run(
            args, check=True, cwd=cwd, env=variables, encoding="utf-8",
            capture_output=True, timeout=180,
        ).stdout

    wheels = work / "wheels"
    command([*uv_base, "build", "--wheel", "--out-dir", wheels, "--python", "3.12"], ROOT)
    artifacts = list(wheels.glob("savemyliver-*.whl"))
    if len(artifacts) != 1:
        raise RuntimeError("expected exactly one fresh SaveMyLiver wheel")
    command([*uv_base, "sync", "--locked", "--no-dev", "--no-install-project", "--python", "3.12"], ROOT)
    command([*uv_base, "pip", "install", "--python", python, "--no-deps", artifacts[0]], work)
    resources, home, launch = work / "发行资源", work / "用户数据", work / "空工作目录"
    launch.mkdir()
    count = copy_resources(ROOT, resources, set())
    runtime_env = {**env, "SAVEMYLIVER_RESOURCE_ROOT": str(resources), "SAVEMYLIVER_HOME": str(home)}

    # -I suppresses PYTHONPATH, user site and implicit checkout imports. Verify
    # the import came from the installed wheel, not an editable source path.
    prefix = [python, "-I", "-X", "utf8"]
    command([*prefix, "-c",
             "from pathlib import Path; import importlib.util, savemyliver, sys; "
             "assert Path(savemyliver.__file__).resolve().is_relative_to(Path(sys.prefix)); "
             "assert importlib.util.find_spec('cv2') is None"], launch, runtime_env)
    doctor = json.loads(command([*prefix, "-m", "savemyliver", "doctor"], launch, runtime_env))
    if (doctor["live_input_enabled"] or "hsr.example-event" not in doctor["packages"]
            or Path(doctor["root"]) != home or Path(doctor["resources"]) != resources
            or home.exists()):
        raise RuntimeError("installed wheel did not discover separated release resources")
    demo = json.loads(command(
        [*prefix, "-m", "savemyliver.commands.product", "demo", "--step-delay", "0"],
        launch, runtime_env,
    ))
    if (demo.get("status") != "succeeded" or demo.get("mode") != "simulation"
            or demo.get("input_sent") is not False or list(launch.iterdir())
            or any((resources / name).exists() for name in ("local", "data", "runs"))
            or not (home / "runs/status" / f"{demo['run_id']}.json").is_file()):
        raise RuntimeError("installed wheel did not complete the isolated no-input demo")
    return {
        "status": "passed",
        "wheel": artifacts[0].name,
        "resource_files": count,
        "runtime": "Linux / non-editable installed wheel / CPython 3.12",
        "mode": "simulation",
        "input_sent": False,
    }


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--uv", default="uv")
    parser.add_argument("--offline", action="store_true", help="require a pre-warmed interpreter and wheel cache")
    args = parser.parse_args()
    if sys.platform != "linux":
        parser.error("this smoke uses the Linux wheel and venv layout")
    try:
        with tempfile.TemporaryDirectory(prefix="sml-linux-wheel-") as name:
            report = smoke(Path(name), uv=args.uv, offline=args.offline)
    except subprocess.CalledProcessError as error:
        step = error.cmd[1] if len(error.cmd) > 1 else "wheel smoke"
        print(f"Linux wheel smoke failed during {step!s}: {error.stderr}", file=sys.stderr)
        return 1
    except (OSError, ValueError, RuntimeError, subprocess.TimeoutExpired) as error:
        print(f"Linux wheel smoke stopped: {error}", file=sys.stderr)
        return 1
    print(json.dumps(report, ensure_ascii=False))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
