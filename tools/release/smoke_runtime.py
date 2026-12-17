"""Windows relocated bundle smoke tests (offline; never calls game input)."""
from __future__ import annotations

import argparse
import json
import os
import queue
import socket
import subprocess
import sys
import tempfile
import threading
import time
import urllib.error
import urllib.request
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path


def assert_mcp(python: str, registration: dict | None = None) -> None:
    spec = registration or {"command": python, "args": ["-X", "utf8", "-B", "-m", "savemyliver", "mcp"]}
    with subprocess.Popen(
        [spec["command"], *spec["args"]],
        cwd=spec.get("cwd"),
        env={**os.environ, **spec.get("env", {})},
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        stderr=subprocess.DEVNULL,
        text=True,
        encoding="utf-8",
    ) as process:
        messages: queue.Queue[str] = queue.Queue()
        assert process.stdout is not None
        assert process.stdin is not None

        def read() -> None:
            for line in process.stdout:
                messages.put(line)

        threading.Thread(target=read, daemon=True).start()
        try:
            init = {
                "jsonrpc": "2.0", "id": 1, "method": "initialize",
                "params": {"protocolVersion": "2025-03-26", "capabilities": {},
                           "clientInfo": {"name": "bundle-check", "version": "1"}},
            }
            process.stdin.write(json.dumps(init) + "\n")
            process.stdin.flush()
            assert json.loads(messages.get(timeout=30))["result"]["serverInfo"]["name"]
            process.stdin.write(
                '{"jsonrpc":"2.0","method":"notifications/initialized"}\n'
                '{"jsonrpc":"2.0","id":2,"method":"tools/list"}\n'
            )
            process.stdin.flush()
            tools = json.loads(messages.get(timeout=30))["result"]["tools"]
            assert {"event_run", "game_stop", "task_status", "event_journey", "daily_plan",
                    "daily_scope", "daily_run", "daily_report", "game_setup"} <= {tool["name"] for tool in tools}
            args = {t["name"]: t["inputSchema"]["properties"] for t in tools if t["name"].startswith("daily_")}
            assert "defer_from" in args["daily_plan"] and {"defer_from", "preview"} <= args["daily_scope"].keys()
        finally:
            process.terminate()


def assert_desktop_worker(python: str, payload: Path) -> None:
    """Exercise the real entry point with no access to a live user profile or controller."""
    requests = []

    class Status(BaseHTTPRequestHandler):
        def do_POST(self):
            data = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
            requests.append((self.path, data["method"], data["params"], self.headers.get("Authorization")))
            status = {"channels": [{"id": "qa-a", "name": "测试通道"}],
                      "queue": {"isRunning": False}, "controlAllowed": False}
            body = json.dumps({"jsonrpc": "2.0", "id": data["id"], "result": {"structuredContent": status}})
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.end_headers()
            self.wfile.write(body.encode())

        def log_message(self, *args):
            pass

    with tempfile.TemporaryDirectory() as home, HTTPServer(("127.0.0.1", 0), Status) as local:
        env = {**os.environ, "SAVEMYLIVER_HOME": home, "YOMORI_MCP_TOKEN": "",
               "SAVEMYLIVER_YOMORI_URL": f"http://127.0.0.1:{local.server_port}/mcp/"}
        thread = threading.Thread(target=local.serve_forever, daemon=True)
        thread.start()
        try:
            output = subprocess.run(
                [python, "-B", "-X", "utf8", "configure.py", "startup"], cwd=payload, env=env,
                check=True, timeout=30, capture_output=True, encoding="utf-8",
            )
            assert json.loads(output.stdout) == {"channels": {"qa-a": "测试通道"}, "current": {}}
            assert requests == [("/mcp/", "tools/call", {"name": "yomori_status", "arguments": {"log_lines": 0}}, None)]
            assert not (Path(home) / "local/profile.yaml").exists()
        finally:
            local.shutdown()
            thread.join(timeout=5)


def assert_hud(payload: Path) -> None:
    with socket.socket() as reserved:
        reserved.bind(("127.0.0.1", 0))
        port = reserved.getsockname()[1]
    executable = payload / "savemyliver-hud.exe"
    endpoint = f"http://127.0.0.1:{port}/health"
    # No game, script or user process is launched; the HUD runs headless.
    with tempfile.TemporaryDirectory() as home, subprocess.Popen(
        [str(executable.resolve()), "--headless", "--no-run-feed", "--port", str(port)],
        cwd=home,
        env={**os.environ, "SAVEMYLIVER_HOME": home},
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    ) as process:
        try:
            deadline = time.monotonic() + 12
            while time.monotonic() < deadline:
                if process.poll() is not None:
                    raise RuntimeError("HUD stopped before serving health")
                try:
                    with urllib.request.urlopen(endpoint, timeout=1) as response:
                        assert response.status == 200
                        assert json.load(response)["pet"] == "custom:HuGanJiang"
                        return
                except urllib.error.URLError:
                    time.sleep(0.1)
            raise RuntimeError("HUD health did not become ready")
        finally:
            process.terminate()


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--payload", type=Path)
    parser.add_argument("--pi-config", type=Path)
    args = parser.parse_args()
    python = sys.executable
    if args.pi_config:
        registration = json.loads(args.pi_config.read_text(encoding="utf-8-sig"))["mcpServers"]["savemyliver"]
        assert_mcp(python, registration)
        print("Registered Pi stdio command, environment and working directory passed.")
        return
    if args.payload is None:
        parser.error("--payload is required for relocation smoke")
    subprocess.run(
        [python, "-X", "utf8", "-B", "-c",
         "import cv2, mcp, numpy, PIL, savemyliver, win32clipboard, yaml; print(cv2.__version__)"],
        check=True, timeout=30,
    )
    subprocess.run(
        [python, "-X", "utf8", "-B", "-m", "savemyliver", "index"],
        check=True, timeout=40,
    )
    run = subprocess.run(
        [python, "-X", "utf8", "-B", "-m", "savemyliver", "demo"],
        check=True, timeout=40, capture_output=True, encoding="utf-8",
    )
    result = json.loads(run.stdout)
    assert result.get("mode") == "simulation", result
    assert_mcp(python)
    assert_desktop_worker(python, args.payload)
    assert_hud(args.payload)
    print("Relocated Python, bundled resources, simulated graph, MCP, read-only desktop worker and HUD passed.")


if __name__ == "__main__":
    main()
