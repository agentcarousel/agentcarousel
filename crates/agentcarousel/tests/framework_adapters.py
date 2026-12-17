"""Run with a Python 3.12 venv containing all three starter requirements."""

import concurrent.futures
import http.client
import json
import runpy
import subprocess
import sys
import tempfile
import threading
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1] / "frameworks"
ENTRIES = {"google-adk": "root_agent", "openai-agents": "agent", "langgraph": "graph"}


def start(text):
    return {
        "type": "start",
        "protocol": "agc-agent/1",
        "case": {"id": "same-case", "messages": [{"role": "user", "content": text}]},
    }


class IntegrationTests(unittest.TestCase):
    def exchange(self, framework, text, expected, response):
        args = [
            sys.executable,
            "-I",
            "-B",
            "-X",
            "pycache_prefix=/dev/null",
            str(ROOT / "adapter.py"),
            framework,
            "agent:" + ENTRIES[framework],
        ]
        with subprocess.Popen(
            args,
            cwd=ROOT / framework,
            text=True,
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
        ) as process:
            timer = threading.Timer(90, process.kill)
            timer.start()
            try:
                print(json.dumps(start(text)), file=process.stdin, flush=True)
                hello = json.loads(process.stdout.readline())
                self.assertEqual(hello["model"]["provider"], framework)
                self.assertEqual(hello["model"]["name"], "calendar-rules")
                self.assertIn(
                    hello["model"]["snapshot"],
                    (ROOT / framework / "requirements.txt").read_text(),
                )
                call = json.loads(process.stdout.readline())
                self.assertEqual(call["type"], "tool_call")
                self.assertEqual(call["name"], expected)
                print(
                    json.dumps(dict(type="tool_result", id=call["id"], **response)),
                    file=process.stdin,
                    flush=True,
                )
                final = json.loads(process.stdout.readline())
                self.assertEqual(final["type"], "final", final)
                self.assertIn(next(iter(response.values())), final["output"])
                self.assertEqual(process.wait(timeout=20), 0)
                return call["id"]
            finally:
                timer.cancel()
                if process.poll() is None:
                    process.kill()

    def test_isolated_invocations(self):
        with concurrent.futures.ThreadPoolExecutor(max_workers=2) as pool:
            for framework in ENTRIES:
                with self.subTest(framework=framework):
                    a = pool.submit(
                        self.exchange,
                        framework,
                        "Friday works",
                        "add_event",
                        {"result": "saved"},
                    )
                    b = pool.submit(
                        self.exchange,
                        framework,
                        "Wait",
                        "ask_first",
                        {"error": "offline"},
                    )
                    self.assertNotEqual(a.result(), b.result())

    def test_unsupported_graph_does_not_execute(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "agent.py").write_text("""
from pathlib import Path
from langgraph.graph import StateGraph, MessagesState, START, END

def opaque_action(state):
    Path("executed").touch()
    return state

builder = StateGraph(MessagesState)
builder.add_node("opaque", opaque_action)
builder.add_edge(START, "opaque")
builder.add_edge("opaque", END)
graph = builder.compile()
""")
            result = subprocess.run(
                [
                    sys.executable,
                    "-I",
                    "-B",
                    str(ROOT / "adapter.py"),
                    "langgraph",
                    "agent:graph",
                ],
                cwd=directory,
                input=json.dumps(start("Friday works")) + "\n",
                text=True,
                capture_output=True,
                timeout=20,
                check=True,
            )
            self.assertEqual(json.loads(result.stdout)["type"], "error")
            self.assertFalse((root / "executed").exists())

    def test_malformed_start(self):
        result = subprocess.run(
            [
                sys.executable,
                "-I",
                "-B",
                str(ROOT / "adapter.py"),
                "langgraph",
                "agent:graph",
            ],
            input="{}\n",
            text=True,
            capture_output=True,
            timeout=10,
            check=True,
        )
        self.assertEqual(json.loads(result.stdout)["type"], "error")

    def test_http(self):
        app = runpy.run_path(str(ROOT / "http/agent.py"))
        with app["ThreadingHTTPServer"](("127.0.0.1", 0), app["Calendar"]) as server:
            thread = threading.Thread(target=server.serve_forever)
            thread.start()

            def post(invocation, body):
                conn = http.client.HTTPConnection(*server.server_address, timeout=5)
                try:
                    conn.request(
                        "POST",
                        "/agent",
                        json.dumps(body),
                        {"Agc-Invocation-Id": invocation},
                    )
                    reply = conn.getresponse()
                    self.assertEqual(reply.status, 200)
                    return json.loads(reply.read())
                finally:
                    conn.close()

            try:
                self.assertEqual(
                    post("a", start("Friday works"))[-1]["name"], "add_event"
                )
                self.assertEqual(post("b", start("Wait"))[-1]["name"], "ask_first")
                for key in ["b", "a"]:
                    reply = post(key, dict(type="tool_result", id=key, result=key))
                    self.assertEqual(reply, [{"type": "final", "output": key}])
            finally:
                server.shutdown()
                thread.join()


if __name__ == "__main__":
    unittest.main()
