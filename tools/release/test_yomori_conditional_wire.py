"""Validate a hash-pinned Yomori candidate against the installed SML Python client.

This runs the real serializer from the candidate DLL on synthetic data and
serves its bytes over temporary IPv4 loopback. It never starts the WinUI app,
contacts an existing controller, changes Windows, or dispatches a task.
"""
import argparse
import hashlib
import json
import os
import secrets
import shutil
import subprocess
import tempfile
import threading
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path
from unittest.mock import patch

from savemyliver.backends.yomori import conditional_queue as cq
from savemyliver.orchestration import routines

CS = """
using System.Reflection;
using System.Text.Json;
using System.Runtime.Loader;
var dll = Path.GetFullPath(args[0]);
AssemblyLoadContext.Default.Resolving += (ctx, name) => {
    var p = Path.Combine(Path.GetDirectoryName(dll)!, name.Name + ".dll");
    return File.Exists(p) ? ctx.LoadFromAssemblyPath(p) : null;
};
var a = AssemblyLoadContext.Default.LoadFromAssemblyPath(dll);
var server = a.GetType("Yomori.Services.YomoriMcpServer", true)!;
var flags = BindingFlags.NonPublic | BindingFlags.Static;
var options = (JsonSerializerOptions)server.GetField("JsonWrite", flags)!.GetValue(null)!;
var wrap = args[1] == "baseline" ? "Ok" : "ConditionalQueueOk";
var ok = server.GetMethod(wrap, flags)!;
var journal = a.GetType("Yomori.Services.ConditionalQueueJournal", true)!;
var store = Activator.CreateInstance(journal, BindingFlags.Instance | BindingFlags.Public | BindingFlags.NonPublic,
    null, new object[] { Path.Combine(Directory.GetCurrentDirectory(), "receipts.json") }, null)!;
object Call(string name, params object?[] argv) =>
    journal.GetMethod(name, BindingFlags.Instance | BindingFlags.NonPublic)!.Invoke(store, argv)!;
var c = (string)Call("Controller");
object Reserve(string id, bool eligible) {
    var tuple = Call("Reserve", c, id, "sample", "owner", eligible);
    return tuple.GetType().GetField("Item1")!.GetValue(tuple)!;
}
object Public(object op) => op.GetType().GetMethod("Public")!.Invoke(op, ["owner"])!;
var taskRef = new string('c', 64);
if (args[1] != "baseline") {
    var taskType = a.GetType("Yomori.Models.TaskConfig", true)!;
    object Task(string channel, string name) {
        var item = Activator.CreateInstance(taskType)!;
        taskType.GetProperty("ChannelId")!.SetValue(item, channel);
        taskType.GetProperty("Name")!.SetValue(item, name);
        return item;
    }
    var tasks = new[] { Task("qa2", "a1"), Task("qa", "b1"), Task("qa2", "a2") };
    var refs = a.GetType("Yomori.Services.ScriptSetup", true)!.GetMethod("LegacyTaskRef", flags)!;
    string Ref(int index, object item) => (string)refs.Invoke(null, [index, item])!;
    string Channel(object task) => (string)taskType.GetProperty("ChannelId")!.GetValue(task)!;
    var pick = journal.GetMethod("PositionsForScope", flags)!.MakeGenericMethod(typeof(object));
    string[] Selected(string channel) => ((IEnumerable<(object Task, int Index)>)
        pick.Invoke(null, [tasks, (Func<object, string>)Channel, channel])!)
        .Select(row => Ref(row.Index, row.Task)).ToArray();
    string[] global = tasks.Select((task, index) => Ref(index, task)).ToArray();
    if (!Selected("qa").SequenceEqual([global[1]]) || !Selected("qa2").SequenceEqual([global[0], global[2]]))
        throw new InvalidOperationException("Scoped references disagree with [A,B,A] global inventory");
    taskRef = global[1];
}
var scope = new[] { new { task_id = "test-task", channel_id = "qa", task_ref = taskRef,
    binding_digest = new string('d', 64) } };
var snapshot = new { contract = "conditional-queue-v1", controller_id = c, revision = new string('a', 64),
    finish_digest = new string('b', 64), tasks = scope, executable = true, blocker = (string?)null,
    finish_policy = "keep", max_channels = 1, scope_channel = "qa" };
foreach (var pair in new Dictionary<string, object> {
    ["snapshot"] = snapshot,
    ["busy"] = new { snapshot.contract, snapshot.controller_id, snapshot.revision, snapshot.finish_digest,
        snapshot.tasks, executable = false, blocker = "uu_session_fix_busy", snapshot.finish_policy,
        snapshot.max_channels, snapshot.scope_channel },
    ["receipt"] = Public(Reserve("rejected-scope", false)),
    ["cancel"] = Public(Call("Cancel", c, "cancel-first", null, "owner")),
    ["accepted"] = Public(Reserve("accepted-op", true)),
}) {
    var body = new { jsonrpc = "2.0", id = 1, result = ok.Invoke(null, [pair.Value]) };
    File.WriteAllBytes(pair.Key + ".json", JsonSerializer.SerializeToUtf8Bytes(body, options));
}
var ordinary = server.GetMethod("Ok", flags)!.Invoke(null, [new { optional = (string?)null }]);
File.WriteAllBytes("ordinary.json", JsonSerializer.SerializeToUtf8Bytes(ordinary, options));
"""


def serialized_packets(dll, baseline):
    with tempfile.TemporaryDirectory(prefix="sml-yomori-wire-") as tmp:
        root = Path(tmp)
        refs = ("System.Text.Json", "System.Text.Encodings.Web", "System.IO.Pipelines")
        for name in refs:
            shutil.copyfile(dll.parent / (name + ".dll"), root / (name + ".dll"))
        references = "".join(f'<Reference Include="{name}"><HintPath>{name}.dll</HintPath></Reference>'
                             for name in refs)
        (root / "Probe.csproj").write_text(
            '<Project Sdk="Microsoft.NET.Sdk"><PropertyGroup><OutputType>Exe</OutputType>'
            '<TargetFramework>net8.0</TargetFramework><ImplicitUsings>enable</ImplicitUsings>'
            '<Nullable>enable</Nullable></PropertyGroup><ItemGroup>' + references + '</ItemGroup></Project>',
            encoding="utf-8",
        )
        (root / "Program.cs").write_text(CS, encoding="utf-8")
        (root / "NuGet.Config").write_text("<configuration><packageSources><clear /></packageSources></configuration>",
                                         encoding="utf-8")
        subprocess.run(["dotnet", "run", "--project", "Probe.csproj", "--", str(dll),
                        "baseline" if baseline else "candidate"], cwd=root, check=True, timeout=90)
        return {name: (root / f"{name}.json").read_bytes()
                for name in ("snapshot", "busy", "receipt", "cancel", "accepted", "ordinary")}


def validate(packets):
    objects = {k: json.loads(v) for k, v in packets.items()}
    assert "optional" not in objects.pop("ordinary")["structuredContent"]
    for packet in objects.values():
        result = packet["result"]
        assert json.loads(result["content"][0]["text"]) == result["structuredContent"]

    controller = objects["snapshot"]["result"]["structuredContent"]["controller_id"]
    key = secrets.token_hex(24)
    mode = {"case": "", "text_only": False}
    calls = []

    class Handler(BaseHTTPRequestHandler):
        def log_message(self, *_):
            pass

        def do_POST(self):
            if self.path != "/mcp/" or self.headers.get("Authorization") != "Bearer " + key:
                self.send_error(403)
                return
            args = json.loads(self.rfile.read(int(self.headers["Content-Length"])))["params"]
            action = args["arguments"]["action"]
            calls.append(action)
            if args["name"] == "yomori_conditional_queue" and action == "identity":
                self.send_response(200)
                self.end_headers()
                self.wfile.write(json.dumps({"result": {"structuredContent": {"controller_id": controller}}}).encode())
                return
            if (args["name"] != "yomori_conditional_queue" or action not in ("snapshot", "receipt", "cancel")
                    or (action == "snapshot" and args["arguments"].get("scope_channel") != "qa")):
                self.send_error(400)
                return
            if action == "receipt" and args["arguments"].get("operation_id") == "accepted-op":
                action = "accepted"
            if action == "snapshot" and mode["case"] == "busy":
                action = "busy"
            body = packets[action]  # receive the real serialized bytes by default
            if mode["text_only"] or mode["case"] not in ("", "busy"):
                packet = json.loads(body)
                result = packet["result"]
                value = result["structuredContent"]
                match mode["case"]:
                    case "missing":
                        value.pop("blocker" if action == "snapshot" else "run_id", None)
                    case "foreign":
                        value["controller_id"] = "foreign-controller"
                    case "wrong_operation":
                        value["operation_id"] = "another-operation"
                    case "contradiction":
                        value["is_running"] = True
                result["content"][0]["text"] = json.dumps(value)
                if mode["text_only"]:
                    del result["structuredContent"]
                body = json.dumps(packet).encode()
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)

    listing = {"tasks": [{"name": "fixture", "channelId": "qa", "enabled": True},
                         {"name": "other scope", "channelId": "qa2", "enabled": True}]}
    binding = objects["snapshot"]["result"]["structuredContent"]["tasks"][0]["task_ref"]
    plan = {"scope_channel": "qa", "games": {"hsr": {"task": "fixture", "channel_id": "qa", "task_ref": binding}}}

    def blocks(fn):
        try:
            fn()
        except ValueError:
            return True
        return False

    with HTTPServer(("127.0.0.1", 0), Handler) as server, patch.dict(os.environ, {"YOMORI_MCP_TOKEN": key}):
        client = cq.reviewed_adapter(f"http://127.0.0.1:{server.server_port}/mcp/")
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        try:
            def approve():
                return cq.approved_scope(client.snapshot_for("qa"), plan, listing)

            def receipt():
                return client.receipt_for(controller, "rejected-scope")

            def cancel():
                return client.cancel({"controller_id": controller, "operation_id": "cancel-first", "run_id": None})

            mode.update(text_only=False, case="")
            assert approve()["scope_channel"] == "qa"
            mode["case"] = "busy"
            snapshot = client.snapshot_for("qa")
            assert snapshot["executable"] is False and snapshot["blocker"] == "uu_session_fix_busy"
            assert blocks(approve)
            # Keep the real SML planner, adapter, HTTP exchange and DLL bytes.
            # Only inventory and local per-game prerequisites are synthetic.
            calls.clear()
            endpoint = f"http://127.0.0.1:{server.server_port}/mcp/"
            ready = {**plan, "ready": True, "phases": ["queue"], "blockers": [], "queue_games": ["hsr"]}
            with (tempfile.TemporaryDirectory(prefix="sml-uu-plan-") as tmp,
                  patch.object(routines, "inventory", return_value=listing),
                  patch.object(routines, "check_plan", return_value=ready)):
                blocked = routines.create_plan(Path(tmp), endpoint, ["hsr"], {}, listing,
                                               cq.reviewed_adapter(endpoint), scope_channel="qa")
            assert calls == ["identity", "snapshot"]
            assert blocked["next"] == "wait_for_uu_session_fix_then_replan"
            assert not blocked["ready"] and not blocked["execution_supported"] and "plan_id" not in blocked
            mode["case"] = ""
            assert cq.outcome(receipt(), controller, "rejected-scope") == ("conflict", None)
            assert cq.outcome(cancel(), controller, "cancel-first") == ("cancelled", None)
            accepted = client.receipt_for(controller, "accepted-op")
            state, run = cq.outcome(accepted, controller, "accepted-op")
            assert state == "accepted_pending" and run
            assert cq.outcome(accepted, controller, "accepted-op", known_run="incorrect") == (
                "dispatch_unknown", None)
            mode["case"] = "missing"
            assert blocks(approve)
            assert cq.outcome(receipt(), controller, "rejected-scope") == ("dispatch_unknown", None)
            mode["case"] = "foreign"
            assert blocks(approve) and blocks(receipt)
            for malformed in ("wrong_operation", "contradiction"):
                mode["case"] = malformed
                assert cq.outcome(receipt(), controller, "rejected-scope") == ("dispatch_unknown", None)
            mode.update(text_only=True, case="")
            try:
                approve()
            except TypeError:
                pass  # SML still requires structuredContent; text parity is audited above.
            else:
                raise AssertionError("SML must not promote an unstructured reply")
        finally:
            server.shutdown()
            thread.join()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("dll", type=Path)
    parser.add_argument("sha256")
    parser.add_argument("--baseline", action="store_true")
    args = parser.parse_args()
    dll = args.dll.resolve(strict=True)
    if hashlib.sha256(dll.read_bytes()).hexdigest() != args.sha256:
        parser.error("candidate DLL SHA-256 does not match the stated audit input")
    validate(serialized_packets(dll, args.baseline))
    print("PASS — production serializer and strict SML HTTP client; structured/text parity, text-only rejected")
    print("PASS — SML create_plan: UU busy, identity + snapshot only, no approval, no retry or dispatch")


if __name__ == "__main__":
    main()
