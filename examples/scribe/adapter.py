"""Replay a synthetic excerpt through the agc-agent/1 subprocess protocol."""
import argparse
import json
from pathlib import Path
import sys


def serve(name, generate):
    start = json.loads(sys.stdin.readline())
    if start["type"] != "start" or start["protocol"] != "agc-agent/1":
        raise SystemExit("Expected agc-agent/1 start")
    print(json.dumps({
        "type": "hello", "protocol": start["protocol"],
        "model": {"provider": "local", "name": name},
    }), flush=True)
    note = generate(start["case"])
    print(json.dumps({"type": "final", "output": note}), flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("sample", choices=["passing", "failing"])
    sample = parser.parse_args().sample

    def generate(case):
        return Path(__file__).with_name(sample + ".txt").read_text(encoding="utf-8").strip()

    serve("scribe-replay-" + sample, generate)
