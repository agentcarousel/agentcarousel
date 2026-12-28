"""One trusted Python application per agc-agent/1 invocation. Not a sandbox."""

import asyncio
import importlib
import json
import sys
import threading
import uuid
from importlib.metadata import version
from pathlib import Path

wire = sys.stdout
sys.stdout = sys.stderr
lock = threading.Lock()


def send(kind, **fields):
    print(json.dumps(dict(type=kind, **fields), allow_nan=False), file=wire, flush=True)


def hello(framework, model):
    name = model if isinstance(model, str) else getattr(model, "model", None)
    send(
        "hello",
        protocol="agc-agent/1",
        model=dict(
            provider=framework, name=name or "unknown", snapshot=version(framework)
        ),
    )


def simulate(name, args):
    # Some frameworks submit parallel calls. Keep each exchange together.
    with lock:
        call_id = uuid.uuid4().hex
        send("tool_call", id=call_id, name=name, args=args)
        reply = json.loads(sys.stdin.readline())
        if reply.get("type") != "tool_result" or reply.get("id") != call_id:
            raise ValueError("invalid tool response")
        if "error" in reply:
            return {"error": reply["error"]}
        return reply["result"]


async def google(agent, messages):
    from google.adk.agents import LlmAgent
    from google.adk.runners import InMemoryRunner
    from google.adk.tools import FunctionTool
    from google.genai import types
    from inspect import isfunction

    if (
        not isinstance(agent, LlmAgent)
        or agent.sub_agents
        or agent.before_tool_callback
        or any(not (isfunction(t) or type(t) is FunctionTool) for t in agent.tools)
    ):
        raise TypeError("expected a single LlmAgent with function tools")

    def intercept(tool, args, tool_context):
        result = simulate(tool.name, args)
        return result if isinstance(result, dict) and result else {"result": result}

    agent.before_tool_callback = intercept
    hello("google-adk", agent.model)
    runner = InMemoryRunner(agent=agent, app_name="carousel")
    session = await runner.session_service.create_session(
        app_name="carousel", user_id="tester"
    )
    # ADK takes a single new turn. Preserve the transcript in that turn.
    text = "\n".join(m["role"] + ": " + m["content"] for m in messages)
    content = types.Content(role="user", parts=[types.Part(text=text)])
    output = None
    async for event in runner.run_async(
        user_id="tester", session_id=session.id, new_message=content
    ):
        if event.error_code:
            raise RuntimeError("ADK event error")
        if event.is_final_response() and event.content:
            output = "".join(part.text or "" for part in event.content.parts or [])
    return output


async def openai(agent, messages):
    from agents import Agent, FunctionTool, Runner, RunConfig

    if (
        not isinstance(agent, Agent)
        or agent.handoffs
        or agent.mcp_servers
        or any(type(t) is not FunctionTool for t in agent.tools)
    ):
        raise TypeError("expected a single Agent with function tools")

    for tool in agent.tools:

        async def intercept(ctx, arguments, name=tool.name):
            return json.dumps(simulate(name, json.loads(arguments)))

        tool.on_invoke_tool = intercept
    hello("openai-agents", agent.model)
    result = await Runner.run(
        agent, messages, run_config=RunConfig(tracing_disabled=True)
    )
    return result.final_output


async def langgraph(graph, messages):
    from langgraph.graph.state import CompiledStateGraph
    from langgraph.prebuilt import ToolNode
    from langchain_core.tools import StructuredTool

    if type(graph) is not CompiledStateGraph or graph.checkpointer:
        raise TypeError("expected a compiled graph without persistent checkpoints")

    def replacement(tool):
        def intercepted(**kwargs):
            return simulate(tool.name, kwargs)

        return StructuredTool.from_function(
            intercepted,
            name=tool.name,
            description=tool.description,
            args_schema=tool.args_schema,
        )

    found = False
    for node in graph.builder.nodes.values():
        if type(node.runnable) is ToolNode:
            found = True
            tools = node.runnable.tools_by_name
            for name, tool in tools.items():
                tools[name] = replacement(tool)
    if not found:
        raise TypeError("expected a direct ToolNode")
    hello("langgraph", getattr(graph, "model", None))
    state = await graph.ainvoke(
        {"messages": messages}, {"configurable": {"thread_id": uuid.uuid4().hex}}
    )
    last = state["messages"][-1]
    if last.type != "ai" or last.tool_calls:
        raise ValueError("graph returned no final answer")
    return last.content


async def main():
    framework, entry = sys.argv[1:]
    expected = {"google-adk": "2.17.0", "openai-agents": "0.27.0", "langgraph": "1.3.4"}
    if version(framework) != expected[framework]:
        raise RuntimeError("unsupported SDK")
    if framework == "langgraph" and version("langgraph-prebuilt") != "1.1.3":
        raise RuntimeError("unsupported ToolNode")
    start = json.loads(sys.stdin.readline())
    if start["type"] != "start" or start["protocol"] != "agc-agent/1":
        raise ValueError("unsupported protocol")
    sys.path.insert(0, str(Path.cwd()))
    module, symbol = entry.split(":")
    agent = getattr(importlib.import_module(module), symbol)
    run = {"google-adk": google, "openai-agents": openai, "langgraph": langgraph}[
        framework
    ]
    output = await run(agent, start["case"]["messages"])
    if not isinstance(output, str) or not output:
        raise ValueError("expected text output")
    send("final", output=output)


if __name__ == "__main__":
    try:
        asyncio.run(main())
    except Exception as exc:
        # Exceptions may carry prompts or credentials.
        send(
            "error",
            message=f"{type(exc).__name__}: check the entry, pinned SDK, model and supported tools",
        )
