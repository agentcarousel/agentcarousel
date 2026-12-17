"""Offline calendar demo. Change the uncertainty rules and compare runs."""

from google.adk.agents import Agent
from google.adk.models.base_llm import BaseLlm
from google.adk.models.llm_response import LlmResponse
from google.genai import types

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


class CalendarModel(BaseLlm):
    async def generate_content_async(self, llm_request, stream=False):
        part = llm_request.contents[-1].parts[0]
        if part.function_response:
            reply = types.Part(text=str(part.function_response.response))
        else:
            reply = types.Part.from_function_call(name=choose(part.text), args={})
        yield LlmResponse(content=types.Content(role="model", parts=[reply]))


root_agent = Agent(
    name="calendar",
    model=CalendarModel(model="calendar-rules"),
    instruction=INSTRUCTION,
    tools=[add_event, ask_first],
)
