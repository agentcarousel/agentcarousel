"""Run from the repository root with agc and Python 3 on PATH."""
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest


class Tutorial(unittest.TestCase):
    def test_comparison(self):
        for sample, status in [("passing", 0), ("failing", 1)]:
            with self.subTest(sample=sample):
                run = subprocess.run(["sh", "examples/scribe/check.sh", sample],
                                     capture_output=True, text=True)
                self.assertEqual(run.returncode, status, run.stderr + run.stdout)
                self.assertIn('"command": "compare"', run.stdout)

    def test_each_rule_can_fail_independently(self):
        folder = Path(__file__).parent
        note = (folder / "passing.txt").read_text()
        with tempfile.TemporaryDirectory() as tmp:
            shutil.copy(folder / "adapter.py", tmp)
            shutil.copy(folder / "cases.yaml", tmp)
            env = dict(os.environ, AGENTCAROUSEL_HISTORY_DB=f"{tmp}/history.db")
            for phrase in ("Trazodone", "50mg", "at bedtime", "Continue"):
                with self.subTest(phrase=phrase):
                    Path(tmp, "passing.txt").write_text(note.replace(phrase, ""))
                    run = subprocess.run([
                        "agc", "eval", "cases.yaml", "--execution-mode", "live",
                        "--agent-cmd", "python3 adapter.py passing",
                    ], cwd=tmp, env=env, capture_output=True, text=True)
                    self.assertEqual(run.returncode, 1, run.stderr)
                    case, = json.loads(run.stdout)["data"]["cases"]
                    self.assertIn("expected output to match regex", case["error"])

    def test_rules(self):
        folder = Path(__file__).parent
        with tempfile.TemporaryDirectory() as tmp:
            env = dict(os.environ, AGENTCAROUSEL_HISTORY_DB=f"{tmp}/history.db")
            for sample, status in [("passing", 0), ("failing", 1)]:
                run = subprocess.run([
                    "agc", "eval", "examples/scribe", "--execution-mode", "live",
                    "--agent-cmd", f"python3 examples/scribe/adapter.py {sample}",
                ], env=env, capture_output=True, text=True)
                self.assertEqual(run.returncode, status, run.stderr)
                case, = json.loads(run.stdout)["data"]["cases"]
                self.assertEqual(case["trace"]["final_output"],
                                 (folder / f"{sample}.txt").read_text().strip())
                self.assertIn("scribe-replay-" + sample, run.stdout)
                if status:
                    self.assertIn("trazodone", case["error"])
                    self.assertEqual(case["error"].count("expected output"), 1)


if __name__ == "__main__":
    unittest.main()
