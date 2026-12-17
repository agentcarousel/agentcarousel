"""Walk through a real offline carousel in a disposable Parcel Review project."""

import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[1]
SAMPLE = ROOT / "skills" / "parcel-review"
AGC = shutil.which("agc")
COLOR = sys.stdout.isatty() and "NO_COLOR" not in os.environ and os.getenv("TERM") != "dumb"
CUTOFF = "parcel-review/trace-at-cutoff"


def paint(text, code="1;36"):
    return f"\033[{code}m{text}\033[0m" if COLOR else text


def ask(prompt, choices=("",)):
    while True:
        answer = input(paint("\n› " + prompt + "  ", "1;33")).strip().lower()
        if answer in ("q", "quit"):
            raise SystemExit("Walkthrough stopped.")
        if answer in choices:
            return answer
        print("Choose 1 or 2, or q to quit." if "1" in choices else "Press Enter for the default or q to quit.")


def run(project, *args, expected=0):
    print(paint("$ agc " + " ".join(args) + " --json", "1;34"), flush=True)
    result = subprocess.run(
        [AGC, *args, "--json"], cwd=project, capture_output=True, text=True,
        env=dict(os.environ, AGENTCAROUSEL_HISTORY_DB=str(project / "history.db")),
    )
    if result.returncode != expected:
        raise SystemExit(result.stderr or result.stdout or "agc failed")
    response = json.loads(result.stdout)
    if response.get("ok") is False:
        raise SystemExit(result.stdout)
    return response.get("data", response)


def replay(project):
    # agc returns 1 when the evaluation completed with a failed case.
    data = run(project, "eval", "--execution-mode", "mock", "--runs", "5",
               expected=1)
    summary = data["summary"]
    print("\n  Case                  Answer       1  2  3  4  5")
    failed = set()
    total = 0
    for case in data["cases"]:
        attempts = case["metrics"]["rotations_v1"]["attempts"]
        total += len(attempts)
        marks = "  ".join(paint("✓", "1;32") if a["status"] == "passed"
                          else paint("✗", "1;31") for a in attempts)
        if case["status"] != "passed":
            failed.add(case["case_id"])
        name = case["case_id"].split("/")[-1]
        answer = case["trace"]["final_output"]
        print(f"  {name:<21} {answer:<12} {marks}")
    print(paint(f"\n  {summary['passed']}/{summary['total']} cases passed across {total} attempts.",
                "1;33" if failed else "1;32"))
    if failed != {CUTOFF} or summary["total"] != 6 or total != 30:
        raise SystemExit("Unexpected results. Check the sample cases and recordings.")


def walkthrough(project):
    for name in ("SKILL.md", "prompt.md"):
        shutil.copyfile(SAMPLE / name, project / name)
    print(paint("\nAgentCarousel  •  Parcel Review  /  offline", "1;35"))
    print("You’ll test a parcel support skill. No model, API key or carrier calls.")
    print("Follow the prompts or type q to quit. The temporary copy is removed on exit.")
    print(paint("\n1/4  Start with a skill"))
    print("This copy has only SKILL.md and the policy it links to, prompt.md.")
    print("agc init connects the policy to a new test project in .agc/.")
    ask("Initialize the copy? [Enter]")
    run(project, "init", "--skill", "prompt.md", "--yes")
    print((project / ".agc/project.toml").read_text().strip())

    print(paint("\n2/4  Predict a decision"))
    print("A parcel is still in transit. There’s no open case.")
    print("The policy says to start a trace at 48 hours overdue or later.")
    guess = ask("At exactly 48 hours, what should it say? [1] WAIT 1  [2] TRACE",
                ("1", "2", "wait 1", "trace"))
    print(("Correct. " if guess in ("2", "trace") else "WAIT 1 fits 47 hours. ")
          + "At 48 hours the expected answer is TRACE.")
    print("\nCopying the sample tests and recordings into the new project.")
    print("  .agc/fixtures/cases.yaml   Inputs and rules for scoring each answer")
    print("  .agc/mocks/responses.json  Saved answers to replay offline")
    for path in (".agc/fixtures/cases.yaml", ".agc/mocks/responses.json"):
        shutil.copyfile(SAMPLE / path, project / path)
    # Change the recording in the tour only. Keep the real scoring rule intact.
    path = project / ".agc/mocks/responses.json"
    recordings = json.loads(path.read_text())
    for item in recordings:
        if item["args_match"]["case_id"] == CUTOFF:
            item["response"] = "WAIT 1"
    path.write_text(json.dumps(recordings))
    print("One saved answer in this copy is deliberately wrong. Can you spot it?")
    run(project, "validate")
    print("The cases are valid. Now we can score the answers.")

    print(paint("\n3/4  Put the skill on the carousel"))
    print("One rotation checks every case once. Five rotations give each case")
    print("five attempts. Each column below shows one rotation.")
    ask("Replay the saved answers? [Enter]")
    replay(project)
    print("Each ✓ means the answer matched the rule. Each ✗ marks a mismatch.")

    print(paint("\n4/4  Diagnose the failed case"))
    print("Why did trace-at-cutoff fail five times?")
    reason = ask("[1] The model kept guessing  [2] The same recording was replayed",
                 ("1", "2"))
    print(("Exactly. " if reason == "2" else "No model ran here. ")
          + "All five attempts used the same saved answer.")
    print("  Input      In transit, 48 hours overdue, no open case")
    print("  Expected   " + paint("TRACE", "1;32") + "   (cases.yaml)")
    print("  Recorded   " + paint("WAIT 1", "1;31") + "  (responses.json)")
    print("That’s one failed case across five rotations. A consistent answer can be wrong.")

    print(paint("\nWhat did you test?", "1;35"))
    print("Offline replay scores fixed answers. It checks your tests and scoring.")
    print("Editing the prompt alone won’t change a recording.")
    print("A live run asks a model for a fresh answer on every attempt. That’s how")
    print("you can see whether a prompt change helps or a model sometimes slips.")
    print("Live runs can send inputs to a provider and cost money.")
    print("\nReplay the unchanged sample with all six correct answers using")
    print(paint("  agc eval skills/parcel-review --runs 5"))
    print("For a live run with a local model, see skills/parcel-review/README.md.\n")


if __name__ == "__main__":
    if not AGC:
        raise SystemExit("Add agc to PATH. See the two-minute walkthrough in README.md.")
    help_text = subprocess.run([AGC, "init", "--help"], capture_output=True, text=True)
    if "--skill <FILE" not in help_text.stdout + help_text.stderr:
        raise SystemExit("This tour needs agc init --skill FILE. See the README for setup.")
    try:
        with tempfile.TemporaryDirectory(prefix="agc-tour-") as folder:
            walkthrough(Path(folder))
    except (EOFError, KeyboardInterrupt):
        sys.exit("\nWalkthrough stopped.")
