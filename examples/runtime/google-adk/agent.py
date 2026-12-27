"""One ADK agent with a local tool. AGC provides the model during testing."""
import datetime
from google.adk.agents import LlmAgent
from google.adk.tools import FunctionTool


def run_ping() -> dict:
    """Return the time for this greeting smoke test."""
    return {"time": datetime.datetime.now(datetime.timezone.utc).isoformat()}


root_agent = LlmAgent(
    name="greeter",
    model="local",
    instruction="For a greeting smoke test call run_ping once and quote the exact output.",
    tools=[FunctionTool(func=run_ping)],
)
