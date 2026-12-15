"""Run the public CLI and MCP transport across separate OS processes."""

import asyncio
import json
import os
import subprocess
import sys
from pathlib import Path
from shutil import copytree

from mcp import ClientSession, StdioServerParameters
from mcp.client.stdio import stdio_client

ROOT = Path(__file__).resolve().parents[1]


def test_no_input_demo_status_over_real_stdio(tmp_path):
    resources = tmp_path / "只读资源"
    resources.mkdir()
    # Only the bundled example is needed; the checkout is not the runtime's data home.
    example = ROOT / "event_packs" / "hsr" / "example-event"

    copytree(example, resources / "event_packs" / "hsr" / "example-event")
    home = tmp_path / "用户数据"
    cwd = tmp_path / "无关工作目录"
    cwd.mkdir()
    env = {
        key: value for key, value in os.environ.items()
        if not key.startswith(("SAVEMYLIVER_", "PYTHON"))
    }
    paths = {"SAVEMYLIVER_HOME": str(home), "SAVEMYLIVER_RESOURCE_ROOT": str(resources)}
    server = StdioServerParameters(
        command=sys.executable,
        args=["-I", "-X", "utf8", "-m", "savemyliver", "mcp"],
        env={**env, **paths},
        cwd=str(cwd),
    )

    async def exercise(errlog):
        async with asyncio.timeout(45):
            async with stdio_client(server, errlog=errlog) as (incoming, outgoing):
                async with ClientSession(incoming, outgoing) as session:
                    initialized = await session.initialize()
                    assert initialized.serverInfo.name == "savemyliver"
                    inventory = await session.list_tools()
                    assert {"event_context", "task_status", "game_stop"} <= {
                        tool.name for tool in inventory.tools
                    }
                    completed = await asyncio.to_thread(
                        subprocess.run,
                        [
                            sys.executable, "-I", "-X", "utf8", "-m",
                            "savemyliver.commands.product", "demo", "--step-delay", "0",
                        ],
                        env={**env, **paths},
                        cwd=cwd,
                        capture_output=True,
                        text=True,
                        encoding="utf-8",
                        timeout=30,
                    )
                    assert completed.returncode == 0, (completed.stdout, completed.stderr)
                    demo = json.loads(completed.stdout)
                    assert demo["status"] == "succeeded"
                    assert demo["mode"] == "simulation"
                    assert demo["input_sent"] is False
                    result = await session.call_tool(
                        "task_status", {"action": "get", "run_id": demo["run_id"]}
                    )
                    assert not result.isError, result.content
                    assert result.structuredContent is not None
                    assert result.structuredContent["status"] == "found"
                    assert result.structuredContent["task"]["status"] == "succeeded"
                    assert result.structuredContent["task"]["run_id"] == demo["run_id"]

    with (tmp_path / "mcp-stderr.log").open("w+", encoding="utf-8") as errlog:
        asyncio.run(exercise(errlog))
    assert not list(cwd.iterdir())
