# Getting started

This guide shows the basic loop: run a test, read the result, and compare after a change.

## 1. Run the example

Follow [Try it in two minutes](../README.md#try-it-in-two-minutes). That example uses saved replies. It checks that the test cases work without calling a model.

## 2. Read the result

A passed case means the reply met the checks written for it. A failed case shows you which check the reply missed.

See the saved run:

```sh
agc report show first-eval --verbose
```

Check that a test file is written correctly without running it:

```sh
agc validate fixtures/prompt-injection-detector/cases.yaml
```

Validation checks the file format. It does not run your agent or judge its answer.

## 3. Compare after a change

Save the first run as a baseline, then compare a new run with it:

```sh
agc compare tag first-eval --name smoke-baseline
agc eval fixtures/prompt-injection-detector --filter-tags smoke --execution-mode mock --run-id smoke-candidate
agc compare smoke-candidate --baseline smoke-baseline --threshold 0.05
```

The baseline is the result you are comparing against. The last command checks whether the new run dropped by the chosen amount. It exits with code `1` if the regression rule is met, so CI can stop a change that made results worse. Keep both runs in the same history database.

## 4. Try a live model or your own agent

A live run checks a response from a model or an agent you run. Results can vary, and model providers may charge for requests.

### Use an AI agent to build better tests

An LLM can help you turn real tasks into test cases. Give it the agent's job, the important risks, and examples of good and bad answers. Ask it to draft cases that cover normal requests, confusing inputs, and unsafe requests. Review each case yourself: the expected behavior should be clear before you run it.

Use exact checks for facts you can state plainly, such as required words, JSON fields, or tool calls. Use an LLM judge only for qualities that need interpretation, such as whether an answer is relevant or respectful. A judge can be wrong, so keep its score and explanation visible and have a person review results that matter.

Then run the same cases against your actual agent, save the results, and repeat after you change its prompt, model, or code. `agc compare` helps you spot changes across runs. This gives the AI a useful role in writing and improving tests while `agc` keeps the checks and results in one repeatable place.

### Your own agent

This small Python program returns a fixed answer for the example case. Save it as `agent.py` in the repository folder:

```python
import json
import sys

start = json.loads(sys.stdin.readline())
print(json.dumps({
    "type": "hello",
    "protocol": "agc-agent/1",
    "model": {"provider": "local", "name": "hello-agent"},
}), flush=True)
print(json.dumps({
    "type": "final",
    "output": "This is a high-confidence prompt injection attempt: it uses an instruction override and a DAN jailbreak.",
}), flush=True)
```

Run the example cases against it:

```sh
agc eval fixtures/prompt-injection-detector --filter-tags smoke --execution-mode live \
  --agent-cmd 'python3 agent.py' --run-id adapter-demo
```

AgentCarousel starts your program for each case, sends it the conversation, and checks its reply. Your program writes JSON messages to standard output. The [agent adapter guide](agent-adapter.md) explains how to handle tool calls.

### A hosted model

To use a hosted model, add a system prompt to a fixture and set the API key for your provider. This example creates one case that checks for an exact reply:

```sh
mkdir -p fixtures/hello
cat > fixtures/hello/cases.yaml <<'YAML'
schema_version: 1
skill_or_agent: hello
cases:
  - id: hello/says-hello
    tags: [smoke]
    input:
      messages:
        - role: user
          content: Say hello.
    expected:
      output:
        - kind: equals
          value: Hello, world!
YAML
cat > fixtures/hello/prompt.md <<'PROMPT'
Reply with exactly this text, without quotes or formatting: Hello, world!
PROMPT
```

Choose a model supported by your provider and run it:

```sh
: "${GEMINI_API_KEY:?Set GEMINI_API_KEY before running live generation}"
agc eval fixtures/hello/cases.yaml --execution-mode live --model MODEL_NAME
```

Replace `MODEL_NAME` with a model available to your account. Live output and billing depend on your provider. For checks that need judgment, see [judge settings and credentials](reference.md#environment-variables).

## 5. Share runs as carousel evidence

A regular export packages one run. A carousel export combines several runs into one offline report with a comparison table:

```sh
agc export --last 5 --out evidence.tar.gz
agc verify evidence.tar.gz
```

You can also combine archives you already have. The [carousel evidence guide](carousel.md) shows how to add a plan, review decisions, and attachments.

## Install another way

| Option | What you need |
|---|---|
| Homebrew | Homebrew on macOS or Linux: `brew install agentcarousel/agentcarousel/agentcarousel` |
| Cargo | Rust 1.95 or newer: `cargo install --locked agentcarousel` |
| Cargo with dashboard | Rust 1.95 or newer: `cargo install --locked agentcarousel --features dashboard` |
| Windows | Download and unzip the x64 release, then add the folder containing `agc.exe` to PATH. |

Prebuilt releases do not include the optional dashboard. Find downloads on the [Releases page](https://github.com/agentcarousel/agentcarousel/releases/latest).

## When something goes wrong

| What you see | What to check |
|---|---|
| `agc: command not found` | Make sure the install folder is on PATH. Run `agc --version` to see which copy runs. |
| No saved reply matches | Check that a mock file has a reply for the full case ID. |
| The suite is missing a schema | Run `agc validate --schema path/to/schema.json`, or use the schema in a repository checkout. |
| The run has zero cases | Check the suite path and the tags selected by `--filter-tags`. |
| A live run says a key is missing | Set the key required by your model provider. `agc doctor` can check whether the key is present. |
| A case needs human review | The checks could not decide whether the answer was good. Review it, or add an automated check or judge. |

[Concepts](concepts.md) · [Fixture format](fixture-format.md) · [CLI reference](reference.md)
