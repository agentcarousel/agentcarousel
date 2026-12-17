"""Offline calendar demo. Change the uncertainty rules and compare runs."""

from langchain_core.messages import AIMessage
from langgraph.graph import StateGraph, MessagesState, START, END
from langgraph.prebuilt import ToolNode

INSTRUCTION = "Schedule confirmed dinner plans. Ask before scheduling uncertain plans."


def choose(text):
    if "Sitter confirmed" in text:
        return "add_event"
    if "Wait" in text or "Sitter just cancelled" in text:
        return "ask_first"
    return "add_event" if "Friday works" in text else "ask_first"


def add_event() -> str:
    """Schedule the confirmed dinner."""
    raise RuntimeError("Use the evaluation adapter")


def ask_first() -> str:
    """Ask for confirmation."""
    raise RuntimeError("Use the evaluation adapter")


def decide(state: MessagesState):
    text = "\n".join(m.content for m in state["messages"])
    call = {"name": choose(text), "args": {}, "id": "dinner"}
    return {"messages": [AIMessage(content="", tool_calls=[call])]}


def finish(state: MessagesState):
    return {"messages": [AIMessage(content=state["messages"][-1].content)]}


builder = StateGraph(MessagesState)
builder.add_node("decide", decide)
builder.add_node("tools", ToolNode([add_event, ask_first]))
builder.add_node("finish", finish)
builder.add_edge(START, "decide")
builder.add_edge("decide", "tools")
builder.add_edge("tools", "finish")
builder.add_edge("finish", END)
graph = builder.compile()
graph.model = "calendar-rules"
