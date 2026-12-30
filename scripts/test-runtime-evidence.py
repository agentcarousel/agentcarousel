#!/usr/bin/env python3
"""Exercise the built CLI using a loopback fixture, synthetic inputs and no Docker."""
import copy
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from threading import Thread

ROOT = Path(__file__).resolve().parents[1]
BINARY = Path(sys.argv[1] if len(sys.argv) > 1 else ROOT / "target/debug/agc").resolve()
MODEL = "example:7"


class Fixture(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def reply(self, value):
        data = json.dumps(value).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def do_GET(self):
        assert self.path == "/api/tags"
        self.reply({"models": [{"name": MODEL, "model": MODEL, "digest": "a" * 64}]})

    def do_POST(self):
        request = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        assert request["model"] == MODEL
        if self.path == "/api/show":
            return self.reply({"capabilities": ["completion", "tools"]})
        assert self.path == "/api/chat" and request["stream"] is False
        fields = request.get("format", {}).get("properties", {})
        last = request["messages"][-1]
        message = {"role": "assistant"}
        if getattr(self.server, "instructions", False) and "lines" in fields:
            text = {"lines": [{"path": "SKILL.md", "line": 5}]}
        elif getattr(self.server, "instructions", False) and "cases" in fields:
            case = {"id": "hello", "prompt": "Run Hello World", "kind": "explicit",
                    "links": [1], "direct": True, "skill": "hello-world", "calls": [],
                    "contains": ["Hello, world!"], "confirmation": None}
            text = {"cases": [case, {**case, "id": "other", "prompt": "Another request"}]}
        elif "lines" in fields:
            text = {"lines": [{"path": "SKILL.md", "line": n} for n in range(5, 9)]}
        elif "cases" in fields:
            text = {"cases": [{
                "id": "greet", "prompt": "Perform a Hello World test.", "kind": "implicit",
                "links": [1, 2, 3, 4], "direct": False, "skill": "hello-world",
                "calls": [{"name": "run_ping", "arguments": {}, "exit": 0}],
                "contains": ["Hello, world!"], "confirmation": "Hello World passed.",
            }]}
        elif "skill" in fields:
            text = {"skill": "hello-world"}
        elif last["role"] == "tool":
            stdout = json.loads(last["content"])["stdout"]
            text = f"Hello, world!\n{stdout}\nHello World passed."
        elif request.get("tools") and not self.server.omit:
            message["tool_calls"] = [{"function": {"name": "run_ping", "arguments": {}}}]
            text = ""
        else:
            text = "Hello, world!"
        message["content"] = text if isinstance(text, str) else json.dumps(text)
        self.reply({"model": MODEL, "done": True, "done_reason": "stop", "message": message})


def exercise(server, tmp):
    env = {**os.environ, "HOME": str(tmp), "USERPROFILE": str(tmp), "CI": "true"}
    target = tmp / "hello-world"
    shutil.copytree(ROOT / "crates/agentcarousel/tests/fixtures/runtime/hello-world", target, ignore=shutil.ignore_patterns(".agc"))
    endpoint = f"http://127.0.0.1:{server.server_port}"
    output = tmp / "proof.json"

    def call(status, *args):
        result = subprocess.run([BINARY, *args, "--json"], env=env, cwd=tmp,
                                capture_output=True, text=True, timeout=30)
        assert result.returncode == status, (args, result.returncode, result.stdout[:300], result.stderr)
        return json.loads(result.stdout)

    def project(status, command, *args):
        return call(status, command, target, "--endpoint", endpoint, *args)

    command = call(0, "robots", "commands", "robots", "runtime", "--brief")
    assert "file*" in command["arguments"] and "--sha256=VALUE" in command["arguments"]
    initial = project(6, "carousel", "--ci", "--mode", "all", "--model", f"ollama/{MODEL}")
    assert initial["status"] == "review_required" and initial["started"] == 0
    project(0, "init", "--mode", "all", "--model", f"ollama/{MODEL}")
    assert endpoint not in json.dumps(initial) and MODEL not in json.dumps(initial)
    exact = project(0, "discover", "--preview")
    assert exact["destination"] == endpoint and exact["body"]["model"] == MODEL
    assert project(0, "discover", "--preview")["sha256"] == exact["sha256"]
    register = project(6, "discover", "--approve-sha256", exact["sha256"])["register"]
    prompt = project(0, "discover", "--resume", register, "--preview")
    assert prompt["stage"] == "designer" and prompt["register"] == register
    project(6, "discover", "--resume", register, "--approve-sha256", prompt["sha256"])
    review = project(0, "review", "--preview")["review"]
    assert review["suite"]["cases"][0]["calls"][0]["name"] == "run_ping"
    pending = project(6, "review", "--approve-requests", review["requests_sha256"])
    assert endpoint not in json.dumps(pending) and MODEL not in json.dumps(pending)
    provisional = project(6, "carousel", "--ci", "--mode", "all")
    assert provisional["started"] == 0 and provisional["planned"] == 15
    assert project(0, "carousel", "--history")["history"] == []
    review = project(0, "review", "--mode", "simulated", "--preview")["review"]
    project(0, "review", "--mode", "simulated", "--approve-requests", review["requests_sha256"],
            "--approve-expectations", review["expectations_sha256"])
    run = ["carousel", "--ci", "--mode", "simulated", "--evidence", output]
    project(5, *run, "--require-baseline")
    passed = project(0, *run)
    assert MODEL not in json.dumps(passed)
    assert MODEL not in json.dumps(project(0, "carousel", "--history"))
    project(0, "review", "--mode", "simulated", "--approve-baseline", passed["run"])
    stable = project(0, *run, "--require-baseline")
    assert stable["modes"][0]["comparison"] == "stable"
    original = json.loads(output.read_text())
    canonical = json.dumps([original[k] for k in ("schema", "run", "summary")],
                           separators=(",", ":"), ensure_ascii=False).encode()
    assert "sha256:" + hashlib.sha256(canonical).hexdigest() == original["digest"]
    call(0, "verify", "--runtime", output, "--sha256", stable["digest"])
    verified = call(0, "verify", output, "--runtime")
    assert verified["valid"] and MODEL not in json.dumps(verified)
    assert call(0, "robots", "runtime", output, "--sha256", stable["digest"])["valid"]
    call(4, "robots", "runtime", output, "--sha256", "sha256:" + "0" * 64)
    call(4, "verify", "--runtime", output, "--sha256", "sha256:" + "0" * 64)
    for change in ("remove", "repeat", "rebind", "result", "plan", "turn", "total", "score", "drift"):
        record = copy.deepcopy(original)
        attempts = record["run"]["attempts"]
        if change == "remove":
            attempts.pop()
        elif change == "repeat":
            attempts[-1] = attempts[0]
        elif change == "rebind":
            attempts[0]["observations"][0]["attempt"]["attempt"] = 4
        elif change == "result":
            attempts[0]["observations"][-1]["event"]["outcome_checked"]["matches"] = False
        elif change == "plan":
            record["run"]["policy"]["tools"][0]["max_calls"] += 1
        elif change == "turn":
            attempts[0]["exchanges"][-1]["answer"]["text"] = "Made up"
        elif change == "total":
            record["summary"]["passed"] = 0
        elif change == "score":
            attempts[0]["verdict"]["code"] = 1
        elif change == "drift":
            record["run"]["previous"][0]["behavior"].reverse()
            record["run"]["previous"][0]["behavior"][0] = "sha256:" + "1" * 64
        # Reseal after changing the payload to exercise the semantic checks.
        encoded = json.dumps([record[k] for k in ("schema", "run", "summary")],
                             separators=(",", ":"), ensure_ascii=False).encode()
        record["digest"] = "sha256:" + hashlib.sha256(encoded).hexdigest()
        output.write_text(json.dumps(record))
        assert call(4, "verify", "--runtime", output)["valid"] is False, change
    server.omit = True
    failed = project(1, *run, "--require-baseline")
    assert failed["modes"][0]["comparison"] == "drift"
    assert call(0, "verify", "--runtime", output)["evaluation_exit"] == 1
    assert call(1, "robots", "runtime", output)["rotations"] == failed["rotations"]
    assert project(0, "carousel", "--history")["history"][0]["digest"] == failed["digest"]
    project(2, "review", "--mode", "simulated", "--approve-baseline", failed["run"])
    server.omit = False
    project(0, *run, "--require-baseline")
    print("Passed review, baseline, nine evidence mutations, verified failure and correction")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as directory, ThreadingHTTPServer(("127.0.0.1", 0), Fixture) as http:
        http.omit = False
        Thread(target=http.serve_forever, daemon=True).start()
        try:
            exercise(http, Path(directory))
        finally:
            http.shutdown()
