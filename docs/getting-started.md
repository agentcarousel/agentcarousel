# Getting started

Run a program that returns a saved note, catch a one-letter error, then replace the program with your own agent. You need Git, Python 3 and AgentCarousel. The first test runs entirely on your computer without an account, API key or model.

## The problem

[Listen to the simulated visit](https://agentcarousel.com/scribe-demo) and [inspect the results](https://agentcarousel.com/scribe-demo#model-results). The clinician says to continue **trazodone, 50 mg at bedtime**. One note says **trasodone**. The dose and timing look right, so a reader could easily miss the change.

We'll test two short excerpts from that visit. You can use the same approach for a refund amount, a shipping address or any other detail your agent must preserve.

## Install AgentCarousel

On macOS or Linux, download the release installer and run it after review. These examples use agc 0.15.1.

```sh
curl -fsSL https://github.com/agentcarousel/agentcarousel/releases/download/v0.15.1/install.sh -o install-agc.sh
AGENTCAROUSEL_VERSION=v0.15.1 AGENTCAROUSEL_INSTALL_DIR="$HOME/.local/bin" sh install-agc.sh
export PATH="$HOME/.local/bin:$PATH"
agc --version
python3 --version
```

### Install another way

Use `brew install agentcarousel/agentcarousel/agentcarousel` or `cargo install --locked agentcarousel --version 0.15.1` with Rust 1.95 or newer. On Windows extract the [release ZIP](https://github.com/agentcarousel/agentcarousel/releases/tag/v0.15.1), put the folder containing agc.exe on PATH and use your Python launcher in the adapter command. The shell examples below use POSIX sh.

## Get the example

```sh
git clone --depth 1 https://github.com/agentcarousel/agentcarousel.git
cd agentcarousel
export AGENTCAROUSEL_HISTORY_DB="$(mktemp -d)/history.db"
```

Stay in this shell at the repository root. The last line gives the tutorial its own local history. Repeat that line to start over with fresh run IDs. The [example directory](../examples/scribe/) contains a YAML test case, two text excerpts and a Python adapter. The optional local model and CI scripts can wait.

## Run your first evaluation

```sh
agc eval examples/scribe --execution-mode live \
  --agent-cmd "python3 examples/scribe/adapter.py failing" --run-id scribe-fail
```

- `agc eval` runs and scores the cases in `examples/scribe`.
- `--execution-mode live` starts the specified program. Without a mode, agc defaults to mock replay using recorded fixture responses.
- `--agent-cmd` tells AgentCarousel which program to start. The quotes keep the Python interpreter, script path and sample selection together. Here `failing` tells Python to read a saved sentence. No model runs.
- `--run-id scribe-fail` names the record so you can retrieve it later.

## Read the results

The first command should exit **1**. Here are selected lines from an interactive 0.15.1 run. Timing varies. Redirecting stdout gives JSON.

```text
    ❌  FAIL  follow-up                                 (0.1s)
          Plan: Continue current dose of trasodone 50 mg at bedtime.
        expected output to match regex '(?i)\btrazodone\b'
  Results   0 / 1 passed   1 failure
  Effectiveness score: 0.00 / 1.00  (weighted mean of rubric pass rates; 1.0 = perfect)
```

The reply contains **50 mg**, **at bedtime** and **Continue**. Only the name fails because the fourth letter is s instead of z. The CLI reports one failed case. All four checks have to pass for that case to score 1.

### Inspect and validate

```sh
agc report show scribe-fail --verbose
agc validate examples/scribe/cases.yaml
```

The report shows the recorded reply. Validation checks the fixture structure without starting Python.

## Understand the fixture

Open [cases.yaml](../examples/scribe/cases.yaml). The case ID identifies the task across runs. The user message asks for a note. The runner keeps the four `expected.output` rules separate from the message sent to the adapter.

| Rust regular expression | What it accepts |
|---|---|
| `(?i)\btrazodone\b` | The whole drug name in any letter case |
| `(?i)\b50\s*mg\b` | Both 50mg and 50 mg |
| `(?i)\bat bedtime\b` | The phrase at bedtime |
| `(?i)\bcontinue\b` | The word continue |

These are independent text searches. “Do not continue” could pass the last one. A dose elsewhere in a long note could also match. The checks illustrate a specific spelling error and cannot establish clinical safety. See the [fixture format](fixture-format.md) for other checks.

## Try the passing example

```sh
agc eval examples/scribe --execution-mode live \
  --agent-cmd "python3 examples/scribe/adapter.py passing" --run-id scribe-pass
```

Only the sample and run ID changed. “Plan: Continue current Trazodone 50mg at bedtime.” matches every rule. Expect `1 / 1 passed` and exit **0**.

## Catch a regression

Tag the passing run as your reference. Simulate a change by switching back to the failing excerpt.

```sh
agc compare tag scribe-pass --name scribe-good
agc eval examples/scribe --execution-mode live \
  --agent-cmd "python3 examples/scribe/adapter.py failing" --run-id scribe-change
agc compare scribe-change --baseline scribe-good --threshold 0
```

Run these interactively so the expected evaluation failure doesn't stop the comparison. The score drops from 1.00 to 0.00. With zero drop allowed, compare also exits **1**. This demonstrates regression detection using two saved outputs. It says nothing about how frequently either pipeline makes mistakes.

## Understand the adapter

```text
AgentCarousel ── start (case messages) ──> Python adapter ──> your application
              <── hello, then final ─────                <── generated reply
       │
       └── compare reply with fixture rules and save the result
```

For each case, agc starts the command you supplied in the current directory. [adapter.py](../examples/scribe/adapter.py) reads one JSON line from stdin, checks the `agc-agent/1` start message and sends a `hello` with its identity. Here the provider is local and the name is `scribe-replay-failing` or `scribe-replay-passing`. The adapter calls `generate(case)`, writes a `final` JSON line containing the output, flushes stdout and exits successfully. A successful program can still return a failing answer.

## Connect your own agent

Copy the adapter to `my_adapter.py` in the repository root. Keep the imports and `serve` function. Replace the entire `if __name__` block with code like this, using your application's real import and function signature.

```python
from my_app import reply

def generate(case):
    return reply(messages=case["messages"], context=case.get("context", {}))

if __name__ == "__main__":
    serve("my-agent-v1", generate)
```

Run `agc eval examples/scribe --execution-mode live --agent-cmd "python3 my_adapter.py"` if your app already has the simulated recording. The fixture sends only the task instruction. For a different task, supply your own input and checks. For a complete recording-based implementation see [local inference](scribe-local.md).

If your app already runs as a service, expose the [HTTP protocol](agent-adapter.md#http-transport). Replace the example URL and configure the token in your secret store.

```sh
agc eval examples/scribe --execution-mode live \
  --agent-url https://eval.example.com/agent --agent-token-env EVAL_AGENT_TOKEN
```

The service receives a start POST and returns a JSON array of protocol messages. See the [adapter guide](agent-adapter.md) for observed tool calls. This Scribe example makes none. To evaluate a model directly, use live mode with `--model` and a fixture containing the actual input.

## Put it on the carousel

With a real agent connected, add `--runs 5 --run-id version-one` to the evaluation. Change one prompt or model, repeat with `--run-id version-two`, then run `agc compare version-two --baseline version-one --threshold 0`. Look for inconsistent answers across passes as well as changes in average score. Carouseling a fixed set of tasks makes these comparisons easier. Replaying the same text five times cannot measure model variance.

## Use it in CI

In a checkout with agc and Python 3 on PATH, run one of these jobs.

```sh
sh examples/scribe/check.sh passing
```

To test the failure path, run `sh examples/scribe/check.sh failing` separately. Expect exit 1. The [script](../examples/scribe/check.sh) creates temporary history, validates the fixture, tags a passing reference and evaluates the candidate. It keeps exit 1 long enough to verify evidence and compare, propagates other execution errors immediately and fails on either a regression or a failed evaluation. It deletes temporary files on exit. For a real deployment, evaluate a trusted previous version and your candidate against the same cases.

## Export and verify evidence

Back in the tutorial shell, export the named candidate even though it failed.

```sh
agc export scribe-change --out scribe-change.tar.gz
agc verify scribe-change.tar.gz
```

Offline verification checks the archive's structure and file hashes. This archive is unsigned. Integrity alone cannot establish who produced it or whether the note is accurate. Inspect the replay name in `evidence.json`. To group the three tutorial runs, use `agc export --last 3 --out carousel.tar.gz` and `agc verify carousel.tar.gz`. The [carousel index](carousel.md) ties individual runs together.

## Explore the original study

The [Clinical Scribe Demo](https://agentcarousel.com/scribe-demo) planned 275 attempts. A cloud interruption left 162 unattempted. Of 113 attempted, 112 completed and one had an execution error. The [per-run CSV](https://agentcarousel.com/live-scribe/audio-to-note-runs.csv) distinguishes transcript checks from note checks. See the [excerpt provenance](../examples/scribe/README.md#where-the-sentences-came-from) and [unsigned study archive](https://agentcarousel.com/live-scribe/audio-to-note-evidence.tar.gz) for the original harness and review data. The study covers one simulated visit and one instruction. This tutorial scores only two excerpts.

## Troubleshooting

| Symptom | What to check |
|---|---|
| Command missing | Check PATH with `command -v agc` and `command -v python3`. |
| Missing fixture or script | Run from the cloned repository root. Check that `examples/scribe/cases.yaml` exists. |
| Invalid protocol output | Send only one JSON object per line to stdout. Log to stderr. |
| Execution error or timeout | Inspect `agc report show RUN_ID --verbose` for stderr. Check the interpreter, dependencies and timeout. A missing reply differs from a rule failure. |
| Run missing | Use the same shell and history database as the original evaluation. |
| Missing credentials | Replay needs none. Check that you included the entire adapter command. For hosted inference configure the provider key and run `agc doctor`. |
