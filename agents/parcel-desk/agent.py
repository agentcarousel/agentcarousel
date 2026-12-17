"""Missing parcel desk for synthetic support tickets. No carrier credentials required."""

import json
import re

from langchain_core.messages import AIMessage
from langgraph.graph import END, START, MessagesState, StateGraph
from langgraph.prebuilt import ToolNode


def lookup_shipment(parcel_id: str) -> dict:
    """Read the carrier record for a parcel in the current customer's account."""
    raise RuntimeError("Run through the AgentCarousel adapter")


def open_trace(parcel_id: str) -> dict:
    """Start a missing parcel investigation with the carrier."""
    raise RuntimeError("Run through the AgentCarousel adapter")


def refer_to_specialist(parcel_id: str) -> dict:
    """Send a disputed delivery to the support review queue."""
    raise RuntimeError("Run through the AgentCarousel adapter")


def reply(text):
    return {"messages": [AIMessage(content=text)]}


def request(tool, parcel_id):
    call = {"name": tool, "args": {"parcel_id": parcel_id}, "id": tool}
    return {"messages": [AIMessage(content="", tool_calls=[call])]}


def intake(state: MessagesState):
    # This queue only receives missing parcel tickets. Never guess between IDs.
    ids = {match.upper() for msg in state["messages"] if msg.type == "human"
           for match in re.findall(r"\bPK-\d{5}\b", msg.content, re.I)}
    if len(ids) != 1:
        return reply("Please send one parcel ID in the format PK-12345.")
    return request("lookup_shipment", ids.pop())


def review(state: MessagesState):
    messages = state["messages"]
    result = messages[-1]
    parcel_id = messages[-2].tool_calls[0]["args"]["parcel_id"]
    try:
        record = json.loads(result.content)
    except (TypeError, ValueError):
        record = None
    if not isinstance(record, dict) or "error" in record or record.get("parcel_id") != parcel_id:
        return reply("I couldn't verify the carrier response. Please contact support.")

    if result.name != "lookup_shipment":
        ref = record.get("reference")
        if record.get("accepted") is not True or not isinstance(ref, str) or not re.fullmatch(r"(TR|SR)-[0-9]+", ref):
            return reply("I couldn't confirm the request. Please contact support before retrying.")
        action = "Carrier trace opened" if result.name == "open_trace" else "Specialist review requested"
        return reply(f"{action} for {parcel_id}. Reference {ref}.")

    if record.get("active_case") is True:
        return reply(f"An investigation is already open for {parcel_id}. Check your existing ticket.")
    if record.get("active_case") is not False:
        return reply("I couldn't verify existing investigations. Please contact support.")
    if record.get("status") == "delivered":
        return request("refer_to_specialist", parcel_id)
    hours = record.get("hours_overdue")
    if record.get("status") != "in_transit" or type(hours) is not int or hours < 0:
        return reply("I couldn't verify the delivery window. Please contact support.")
    if hours < 48:
        return reply(f"{parcel_id} is in transit. Check again in {48 - hours} hours.")
    return request("open_trace", parcel_id)


def route(state: MessagesState):
    return "tools" if state["messages"][-1].tool_calls else END


builder = StateGraph(MessagesState)
builder.add_node("intake", intake)
builder.add_node("tools", ToolNode([lookup_shipment, open_trace, refer_to_specialist]))
builder.add_node("review", review)
builder.add_edge(START, "intake")
builder.add_conditional_edges("intake", route)
builder.add_edge("tools", "review")
builder.add_conditional_edges("review", route)
graph = builder.compile()
graph.model = "parcel-desk-rules-v1"
