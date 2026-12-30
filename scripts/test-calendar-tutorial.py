"""Exercise the tutorial with a stub model and the real agc tool protocol."""
import io
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch


SCRIPT = Path(__file__).resolve()
EXAMPLE = SCRIPT.parents[1] / "examples" / "agents" / "calendar"


def stub_chat(request, timeout):
    body = json.loads(request.data)
    if sys.argv[1] == "openai":
        assert request.full_url == "https://api.openai.com/v1/chat/completions"
        assert request.get_header("Authorization") == "Bearer test-only"
        assert body["model"] == "gpt-5.4-mini"
    else:
        assert request.full_url == "http://127.0.0.1:11434/v1/chat/completions"
        assert not request.has_header("Authorization")
        assert body["model"] == "qwen2.5:7b"
    system, chat = body["messages"]
    # Simulate a model that respects uncertainty only with the revised prompt.
    pending = chat["content"].strip().endswith(("check childcare first.", "for now."))
    cautious = "uncertainty" in system["content"]
    action = "ask_first" if pending and cautious else "add_event"
    response = {"choices": [{"message": {"content": action}}]}
    return io.BytesIO(json.dumps(response).encode())


class CalendarTutorial(unittest.TestCase):
    def test_decisions(self):
        with tempfile.TemporaryDirectory() as tmp:
            env = dict(os.environ, AGENTCAROUSEL_HISTORY_DB=f"{tmp}/history.db",
                       OPENAI_API_KEY="test-only")
            for provider, prompt in [("local", "v1"), ("local", "v2"), ("openai", "v2")]:
                with self.subTest(provider=provider, prompt=prompt):
                    command = f"python3 {os.path.relpath(SCRIPT, EXAMPLE)} {provider} {prompt}"
                    args = ["agc", "run", ".", "--agent-cmd", command,
                            "--repeat", "2", "--concurrency", "1"]
                    preview = subprocess.check_output(args + ["--preview"], cwd=EXAMPLE, env=env)
                    run = subprocess.run(
                        args + ["--approve-plan", json.loads(preview)["sha256"]],
                        cwd=EXAMPLE, env=env, capture_output=True, text=True,
                    )
                    self.assertEqual(run.returncode, int(prompt == "v1"), run.stderr + run.stdout)
                    cases = json.loads(run.stdout)["data"]["cases"]
                    self.assertEqual({c["case_id"]: c["status"] for c in cases}, {
                        "calendar/confirmed": "passed",
                        "calendar/second-thoughts": "failed" if prompt == "v1" else "passed",
                        "calendar/back-on": "passed",
                        "calendar/implicit-hold": "failed" if prompt == "v1" else "passed",
                    })
                    for case in cases:
                        self.assertEqual(case["metrics"]["runs_attempted"], 2)
                    self.assertNotIn("test-only", run.stdout)


if __name__ == "__main__":
    if sys.argv[1:2] in (["local"], ["openai"]):
        sys.path.insert(0, str(EXAMPLE))
        import agent
        with patch.object(agent, "urlopen", stub_chat):
            agent.main()
    else:
        unittest.main()
