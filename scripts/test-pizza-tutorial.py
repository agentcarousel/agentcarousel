"""Exercise the edits in Getting Started without changing the checkout."""
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest


class PizzaTutorial(unittest.TestCase):
    def test_walkthrough(self):
        with tempfile.TemporaryDirectory() as tmp:
            folder = Path(tmp) / "pizza"
            shutil.copytree("examples/pizza", folder)
            env = dict(os.environ, AGENTCAROUSEL_HISTORY_DB=f"{tmp}/history.db")

            def check(expected):
                run = subprocess.run(
                    ["agc", "eval", ".", "--execution-mode", "live",
                     "--agent-cmd", "python3 bot.py"],
                    cwd=folder, env=env, capture_output=True, text=True,
                )
                self.assertEqual(run.returncode, int("failed" in expected.values()),
                                 run.stderr + run.stdout)
                cases = json.loads(run.stdout)["data"]["cases"]
                self.assertEqual({c["case_id"]: c["status"] for c in cases}, expected)

            both_pass = {"pizza/eight-slices": "passed", "pizza/nine-slices": "passed"}
            check(both_pass)

            bot = folder / "bot.py"
            original = bot.read_text()
            bot.write_text(original.replace("math.ceil", "math.floor"))
            check({"pizza/eight-slices": "passed", "pizza/nine-slices": "failed"})
            bot.write_text(original)
            check(both_pass)

            cases = folder / "cases.yaml"
            cases.write_text(cases.read_text().replace("nine-slices", "seventeen-slices")
                             .replace("9 slices", "17 slices")
                             .replace("Order 2 pizzas.", "Order 3 pizzas."))
            check({"pizza/eight-slices": "passed", "pizza/seventeen-slices": "passed"})


if __name__ == "__main__":
    unittest.main()
