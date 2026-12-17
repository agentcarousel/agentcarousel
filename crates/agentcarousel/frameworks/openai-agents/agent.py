"""Offline calendar demo. Change the uncertainty rules and compare runs."""

from agents import Agent, Model, ModelResponse, Usage, function_tool
from openai.types.responses import ResponseFunctionToolCall

INSTRUCTION = "Schedule confirmed dinner plans. Ask before scheduling uncertain plans."


def choose(text):
    if "Sitter confirmed" in text:
        return "add_event"
    if "Wait" in text or "Sitter just cancelled" in text:
        return "ask_first"
    return "add_event" if "Friday works" in text else "ask_first"


@function_tool
def add_event() -> str:
    """Schedule the confirmed dinner."""
    raise RuntimeError("Use the evaluation adapter")


@function_tool
def ask_first() -> str:
    """Ask for confirmation."""
    raise RuntimeError("Use the evaluation adapter")


class CalendarModel(Model):
    model = "calendar-rules"

    async def get_response(self, *args, **kwargs):
        messages = kwargs["input"]
        text = "\n".join(m["content"] for m in messages)
        call = ResponseFunctionToolCall(
            name=choose(text), arguments="{}", call_id="dinner", type="function_call"
        )
        return ModelResponse(output=[call], usage=Usage(), response_id=None)

    def stream_response(self, *args, **kwargs):
        raise NotImplementedError


agent = Agent(
    name="calendar",
    model=CalendarModel(),
    instructions=INSTRUCTION,
    tools=[add_event, ask_first],
    tool_use_behavior="stop_on_first_tool",
)
