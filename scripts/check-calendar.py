"""Exercise both prompts with local Ollama, or verify two saved agc eval JSON files."""
import json
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

EXPECTED = {
    "calendar/confirmed": "add_event",
    "calendar/second-thoughts": "ask_first",
    "calendar/back-on": "add_event",
    "calendar/implicit-hold": "ask_first",
}


def check(data):
    cases = data["data"]["cases"]
    assert len(cases) == 4 and {c["case_id"] for c in cases} == EXPECTED.keys()
    successes = 0
    for case in cases:
        attempts = case["metrics"]["rotations_v1"]["attempts"]
        assert len(attempts) == 5
        passed = 0
        for attempt in attempts:
            calls = attempt["observed_calls"]
            assert len(calls) == 1 and calls[0] in ("ask_first", "add_event")
            correct = calls[0] == EXPECTED[case["case_id"]]
            assert attempt["status"] == ("passed" if correct else "failed")
            passed += correct
        assert passed == case["metrics"]["runs_succeeded"]
        successes += passed
    print(data["data"]["id"], successes, "/ 20 correct decisions")


def live():
    with tempfile.TemporaryDirectory() as tmp:
        work = Path(tmp) / "calendar"
        shutil.copytree(Path(__file__).resolve().parents[1] / "examples/calendar", work)
        (work / "agentcarousel.toml").write_text('[report]\nhistory_db = "test.db"\n')
        for version in ("v1", "v2"):
            result = subprocess.run(
                ["agc", "eval", "cases.yaml", "--execution-mode", "live", "--agent-cmd",
                 "python3 agent.py local " + version, "--runs", "5", "--concurrency", "1",
                 "--run-id", version, "--json"],
                cwd=work, stdout=subprocess.PIPE, timeout=3600,
            )
            assert result.returncode in (0, 1)
            check(json.loads(result.stdout))


if __name__ == "__main__":
    if len(sys.argv) == 3:
        for path in sys.argv[1:]:
            check(json.loads(Path(path).read_text()))
    elif len(sys.argv) == 1:
        live()
    else:
        sys.exit("Expected no arguments or two JSON result files")
