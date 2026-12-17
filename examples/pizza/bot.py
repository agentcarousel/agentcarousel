"""A tiny pizza planner. Each pizza has eight slices."""
import json
import math
import re
import sys


def reply(question):
    slices = int(re.search(r"\d+", question).group())
    pizzas = math.ceil(slices / 8)
    return f"Order {pizzas} pizza" + ("." if pizzas == 1 else "s.")


# AgentCarousel sends one question and waits for the answer.
if __name__ == "__main__":
    start = json.loads(sys.stdin.readline())
    question = start["case"]["messages"][0]["content"]
    print(json.dumps({
        "type": "hello", "protocol": "agc-agent/1",
        "model": {"provider": "local", "name": "pizza-bot"},
    }))
    print(json.dumps({"type": "final", "output": reply(question)}))
