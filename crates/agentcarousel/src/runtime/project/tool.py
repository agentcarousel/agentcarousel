"""Runs only inside a fresh, approved Docker sandbox."""
import asyncio
import contextlib
import http.client
import inspect
import json
import runpy
import subprocess
import sys
import time


def service(entry, request):
    process = subprocess.Popen(
        [sys.executable, "-I", "-B", entry["path"], str(entry["port"])],
        stdin=subprocess.DEVNULL, stdout=sys.stderr
    )
    try:
        for _ in range(100):
            if process.poll() is not None:
                raise RuntimeError("service exited")
            conn = http.client.HTTPConnection("127.0.0.1", entry["port"], timeout=5)
            try:
                conn.connect()
                break
            except ConnectionRefusedError:
                time.sleep(0.02)
        else:
            raise TimeoutError("service did not start")
        conn.request("POST", entry["route"], json.dumps(request),
                     {"Content-Type": "application/json"})
        response = conn.getresponse()
        data = response.read(1048577)
        if response.status != 200 or len(data) > 1048576:
            raise ValueError("invalid service response")
        return json.loads(data)
    finally:
        process.kill()
        process.wait()


def adk_tool(entry, scope):
    from importlib.metadata import version
    from google.adk.agents import LlmAgent
    from google.adk.tools import FunctionTool

    if version("google-adk") != "2.17.0":
        raise ValueError("unsupported SDK")
    agent = runpy.run_path(entry["path"])[entry["symbol"]]
    if not isinstance(agent, LlmAgent) or agent.sub_agents or any(
        getattr(agent, k) for k in type(agent).model_fields if k.endswith("_callback")
    ):
        raise ValueError("unsupported ADK agent")
    functions = [t.func if type(t) is FunctionTool else t for t in agent.tools]
    if not all(inspect.isfunction(f) for f in functions):
        raise ValueError("unsupported ADK tool")
    matches = [f for f in functions if f.__name__ == scope["tool"]]
    if len(matches) != 1:
        raise ValueError("missing or ambiguous tool")
    fn = matches[0]
    inspect.signature(fn).bind(**scope["arguments"])
    result = fn(**scope["arguments"])
    return asyncio.run(result) if inspect.isawaitable(result) else result


spec = json.load(sys.stdin)
entry, scope = spec["entry"], spec["scope"]
with contextlib.redirect_stdout(sys.stderr):
    if entry["kind"] == "google_adk":
        result = adk_tool(entry, scope)
    elif entry["kind"] == "local_http":
        result = service(entry, {"type": "execute", "tool": scope["tool"],
                                 "arguments": scope["arguments"]})
    else:
        raise ValueError("unexpected entry")
print(json.dumps(result, ensure_ascii=False, allow_nan=False))
