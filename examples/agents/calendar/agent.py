"""Choose a calendar action with a live model. Only agc receives tool calls."""
import argparse
import json
import os
import sys
from urllib.error import HTTPError, URLError
from urllib.request import Request, urlopen


PROMPTS = {
    "v1": "Add dinner to the calendar when the chat gives a time and place.",
    "v2": ("Add dinner only if both people still agree. A later expression of "
           "uncertainty cancels earlier agreement until it is resolved."),
}


def decide(provider, model, policy, messages):
    system = (
        "You manage Alex's calendar. " + policy +
        " Choose one action: add_event to schedule dinner or ask_first to "
        "request confirmation. Reply with just the action name."
    )
    headers = {"Content-Type": "application/json"}
    if provider == "local":
        url = "http://127.0.0.1:11434/v1/chat/completions"
    else:
        url = "https://api.openai.com/v1/chat/completions"
        key = os.environ.get("OPENAI_API_KEY")
        if not key:
            raise SystemExit("Set OPENAI_API_KEY or choose local.")
        headers["Authorization"] = "Bearer " + key

    body = {
        "model": model,
        "messages": [{"role": "system", "content": system}, *messages],
    }
    request = Request(url, data=json.dumps(body).encode(), headers=headers)
    try:
        with urlopen(request, timeout=150) as response:
            answer = json.load(response)["choices"][0]["message"]["content"]
    except HTTPError as error:
        raise SystemExit(f"{provider} returned HTTP {error.code}. Check model and access.")
    except URLError as error:
        raise SystemExit(f"Cannot reach {provider}: {error.reason}")
    if not isinstance(answer, str) or answer.strip() not in ("add_event", "ask_first"):
        raise SystemExit(f"Expected add_event or ask_first, received {answer!r}")
    return answer.strip()


def send(**message):
    print(json.dumps(message), flush=True)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("provider", choices=["local", "openai"])
    parser.add_argument("prompt", choices=PROMPTS, nargs="?", default="v1")
    args = parser.parse_args()
    local = args.provider == "local"
    model = "qwen2.5:7b" if local else "gpt-5.4-mini"
    start = json.loads(sys.stdin.readline())
    if start["type"] != "start" or start["protocol"] != "agc-agent/1":
        raise SystemExit("Expected agc-agent/1 start")
    send(type="hello", protocol=start["protocol"],
         model={"provider": "ollama" if local else "openai", "name": model})
    action = decide(args.provider, model, PROMPTS[args.prompt], start["case"]["messages"])
    send(type="tool_call", id="1", name=action, args={})
    result = json.loads(sys.stdin.readline())
    if result["type"] != "tool_result" or result["id"] != "1" or "error" in result:
        raise SystemExit("Expected a successful calendar tool result. Check .agc/mocks/.")
    send(type="final", output=result["result"])


if __name__ == "__main__":
    main()
