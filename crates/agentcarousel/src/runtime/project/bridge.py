"""SDK and local HTTP adapters. This program runs inside the reviewed image."""
import asyncio
import contextlib
import http.client
import inspect
import json
import runpy
import subprocess
import sys
import time
from importlib.metadata import version

wire = sys.stdout
sys.stdout = sys.stderr
entry = json.loads(sys.argv[1])


def read():
    line = sys.stdin.buffer.readline(1048577)
    if not line or len(line) > 1048576:
        raise ValueError("invalid frame")
    return json.loads(line)


def write(frame):
    print(json.dumps(frame, allow_nan=False), file=wire, flush=True)


def local_http():
    service = subprocess.Popen([sys.executable, "-I", "-B", entry["path"],
                                str(entry["port"])], stdin=subprocess.DEVNULL,
                               stdout=sys.stderr)
    try:
        while True:
            frame = read()
            conn = http.client.HTTPConnection("127.0.0.1", entry["port"], timeout=8)
            for _ in range(100):
                if service.poll() is not None:
                    raise ValueError("service stopped")
                try:
                    conn.connect()
                    break
                except ConnectionRefusedError:
                    time.sleep(0.02)
            else:
                raise TimeoutError("server unavailable")
            conn.request("POST", entry["route"], json.dumps(frame),
                         {"Content-Type": "application/json"})
            reply = conn.getresponse()
            raw = reply.read(1048577)
            if reply.status != 200 or len(raw) > 1048576:
                raise ValueError("bad agent response")
            data = json.loads(raw)
            write(data)
            if data["body"]["type"] in ("final", "error"):
                return
    finally:
        service.kill()
        service.wait()


async def google():
    if version("google-adk") != "2.17.0":
        raise ValueError("unsupported ADK version")
    from google.adk.agents import LlmAgent
    from google.adk.models.base_llm import BaseLlm
    from google.adk.models.llm_response import LlmResponse
    from google.adk.runners import InMemoryRunner
    from google.adk.tools import FunctionTool
    from google.genai import types

    first = read()
    start = first["body"]
    invocation = first["invocation"]
    sequence = 1

    def respond(body):
        nonlocal sequence
        sequence += 1
        write({"protocol": "agc-agent/2", "invocation": invocation,
               "sequence": sequence, "body": body})

    def ask(body, expected):
        nonlocal sequence
        respond(body)
        frame = read()
        sequence += 1
        if (frame["protocol"] != "agc-agent/2" or frame["invocation"] != invocation
                or frame["sequence"] != sequence or frame["body"]["type"] != expected):
            raise ValueError("invalid AGC reply")
        return frame["body"]

    agent = runpy.run_path(entry["path"])[entry["symbol"]]
    if (type(agent) is not LlmAgent or agent.sub_agents or not isinstance(agent.instruction, str)
            or any(getattr(agent, k) for k in type(agent).model_fields if k.endswith("_callback"))
            or any(not (inspect.isfunction(t) or type(t) is FunctionTool) for t in agent.tools)):
        raise ValueError("expected a single LlmAgent with Python functions")
    tools = {t.name if type(t) is FunctionTool else t.__name__: t for t in agent.tools}
    if len(tools) != len(agent.tools):
        raise ValueError("ambiguous tool")
    pending = []

    class LocalModel(BaseLlm):
        async def generate_content_async(self, llm_request, stream=False):
            if pending or stream:
                raise ValueError("unexpected ADK exchange")
            instruction = llm_request.config.system_instruction
            if not isinstance(instruction, str):
                raise ValueError("unsupported instruction")
            turn = ask({"type": "model", "system": instruction,
                        "user": start["prompt"]}, "reply")
            parts = []
            if turn["text"]:
                parts.append(types.Part(text=turn["text"]))
            for call in turn["calls"]:
                pending.append(call)
                parts.append(types.Part(function_call=types.FunctionCall(
                    id=call["id"], name=call["name"], args=call["arguments"])))
            yield LlmResponse(content=types.Content(role="model", parts=parts))

    def intercept(tool, args, tool_context):
        call = pending.pop(0)
        if call["name"] != tool.name or call["arguments"] != args or tool.name not in tools:
            raise ValueError("ADK call changed")
        target = tools[tool.name]
        fn = target.func if type(target) is FunctionTool else target
        inspect.signature(fn).bind(**args)
        response = ask(dict(call, type="tool"), "result")
        if response["id"] != call["id"]:
            raise ValueError("uncorrelated result")
        # A nonempty dict tells ADK to skip the original Python function.
        return {"result": response["output"]}

    agent.model = LocalModel(model="agc-local")
    agent.instruction = agent.instruction + "\n" + start["instructions"]
    agent.before_tool_callback = intercept
    runner = InMemoryRunner(agent=agent, app_name="carousel")
    session = await runner.session_service.create_session(app_name="carousel", user_id="tester")
    ask({"type": "ready", "capabilities": ["model", "tools", "final"]}, "continue")
    message = types.Content(role="user", parts=[types.Part(text=start["prompt"])])
    final = None
    async for event in runner.run_async(user_id="tester", session_id=session.id, new_message=message):
        if event.error_code:
            raise ValueError("ADK failed")
        if event.is_final_response() and event.content:
            final = "".join(part.text or "" for part in event.content.parts or [])
    if final is None or pending:
        raise ValueError("incomplete session")
    respond({"type": "final", "text": final})


with contextlib.redirect_stdout(sys.stderr):
    if entry["kind"] == "google_adk":
        asyncio.run(google())
    elif entry["kind"] == "local_http":
        local_http()
    else:
        raise ValueError("unsupported entry")
