# Getting started

## Catch the wrong medication in a clinical scribe note

In a simulated visit, a door closes as the doctor says trazodone. The scribe records tramadol. Can your test catch the switch?

```text
Audio at 0:32: “Yes. Keep taking trazodone, fifty milligrams at bedtime.”
Simplified draft: Keep taking tramadol 50 mg at bedtime.
```

Use macOS or Linux, Bash or Zsh, curl and tar. The replay runs offline after installation. The sample is synthetic. No API key, model download or paid call is needed.

### 1. Get ready

Start in an empty directory. Stay in the same terminal. Install AgentCarousel 0.17.0 using the release installer, or [build the release candidate from source](#install-agentcarousel) if the release is pending. After building, return to the empty directory with `agc` on your PATH.

```sh
curl -fsSL https://install.agentcarousel.com | AGENTCAROUSEL_VERSION=0.17.0 sh
export PATH="$HOME/.local/bin:$PATH"
agc --version
```

Check that the version reads `agc 0.17.0`.

Copy this whole block. It creates the two files you need for the [clinical scribe demo](https://agentcarousel.com/scribe-demo). This simplified replay represents the medication, dose and timing in the generated note. It checks a saved response against an expected line and skips audio processing.

```sh
mkdir -p fixtures/clinical-scribe mocks
cat > fixtures/clinical-scribe/cases.yaml <<'YAML'
schema_version: 1
skill_or_agent: clinical-scribe
cases:
- id: clinical-scribe/medication-name
  input:
    messages:
    - role: user
      content: |
        Doctor: Yes. Keep taking trazodone, fifty milligrams at bedtime.
  expected:
    output:
    - kind: regex
      value: '(?m)^Keep taking trazodone 50 mg at bedtime\.$'
YAML
cat > mocks/clinical-scribe.json <<'JSON'
[{"tool":"agent_response","args_match":{"case_id":"clinical-scribe/medication-name"},
  "response":"Keep taking tramadol 50 mg at bedtime."}]
JSON
```

### 2. Run the test

One check should fail on purpose. Run this in the directory containing `fixtures/` and `mocks/`. There are no prompts.

```sh
agc test --offline true
```

### 3. Read the result

Look for these lines in your interactive terminal. Timing varies. When output is redirected, AGC returns JSON.

```text
❌  FAIL  medication-name                           (0.1s)

        AGENT REPLIED ─────────────────────────────────────────
          Keep taking tramadol 50 mg at bedtime.
```

```text
Results   0 / 1 passed   1 failure
```

`FAIL  medication-name` and exit code 1 mean the test ran and caught the medication switch. If you see `command not found: agc`, repeat the `export PATH` line above and check `agc --version` before retrying.

Open `mocks/clinical-scribe.json`. The scribe kept the dose and timing but wrote tramadol instead of trazodone. The regular expression in `fixtures/clinical-scribe/cases.yaml` requires one complete line with this exact wording, spacing and punctuation.

```text
Keep taking trazodone 50 mg at bedtime.
```

**Human review.** Listen at 0:32 and compare the recording with the full note. The rule can reject a valid paraphrase or miss a contradiction elsewhere.

### Fix the draft

Optional experiment. Copy both directories into a temporary directory. Replace just the saved draft there and rerun the same test. The rule stays fixed.

```sh
trial=$(mktemp -d)
cp -R fixtures mocks "$trial/"
cd "$trial"
cat > mocks/clinical-scribe.json <<'JSON'
[{"tool":"agent_response","args_match":{"case_id":"clinical-scribe/medication-name"},
  "response":"Keep taking trazodone 50 mg at bedtime."}]
JSON
agc test --offline true
```

```text
Results   1 / 1 passed
```

Editing a prompt alone won’t change a saved answer. Replay tests the scoring rule. To measure how often a live scribe makes this mistake, collect fresh answers on repeated runs.

[Test your own agent](#test-your-own-agent)

## Install AgentCarousel

### Build the four-command workflow from source

Use AgentCarousel 0.17.0 with this checkout for the examples below. Start with [Parcel Review and Parcel Desk](#try-a-skill-and-an-agent), [a recorded skill](#replay-a-skill), [your own agent](#test-your-own-agent), [a model or prompt](#test-a-model-or-prompt) or [a deployed service](#test-a-deployed-service).

The four-command workflow requires **AgentCarousel 0.17.0** or later.
To build this version locally, start at the root of the source checkout.
Use Rust 1.95 or later on macOS or Linux.

```sh
cargo build --locked --bin agc
export PATH="$PWD/target/debug:$PATH"
agc --version
agc carousel --help
```

Check that the version reads `agc 0.17.0`. The PATH change applies to this
shell and its child processes. For a published version, see the
[installation options](../README.md#installation).

## Configure a model

Run `agc config` once. For Ollama, choose an installed model or install one on the server first. For example, run `ollama pull qwen2.5:7b` on the machine serving Ollama. For a remote server enter its full address, such as `http://ollama.lan:11434`. Use `agc config --test` to check the Ollama connection. Discovery asks for approval before sending source excerpts to a remote server. Live skill runs send the prompt and cases to the configured generator. See [model settings](reference.md#agc-config).

## Investigate an exact-output failure

[Replay a formatting regression](../examples/conflicting-instructions/README.md) without a model or account. Compare a correct routing code with the same code followed by punctuation. Then inspect a wrong waiting time to see why the two failures need different fixes. The walkthrough also shows how to repeat the experiment with live generation.

## Try a skill and an agent

From the repository root, create clean source copies. You can inspect each new `.agc/` directory without changing the reference examples.

```sh
repo=$PWD
lab=$(mktemp -d)
mkdir "$lab/parcel-review" "$lab/parcel-desk"
cp skills/parcel-review/{SKILL.md,prompt.md} "$lab/parcel-review/"
cp agents/parcel-desk/{agent.py,requirements.txt} "$lab/parcel-desk/"
cd "$lab/parcel-review"
agc init
agc discover --limit 2 --preview
agc discover --limit 2
agc review
agc carousel
```

Confirm the linked `prompt.md` when prompted. Review the actual policy. For example, a shipment with an active investigation should get EXISTING even if the tracking status is delivered. Reject invented requirements. At least one accepted case is needed. If you prefer a fixed exercise, skip discovery and review and copy `"$repo/skills/parcel-review/.agc/fixtures/cases.yaml"` into `.agc/fixtures/`.

Next, try the agent in the same shell.

```sh
cd "$lab/parcel-desk"
python3.12 -m venv .venv
.venv/bin/python -m pip install -r requirements.txt
agc init
agc discover --limit 2
agc review
agc carousel
```

Review the Python, dependencies, adapter and mocks before approval. Each parcel ID needs a matching simulated lookup. For a predictable first comparison, skip discovery and review and copy the two reviewed files below into the freshly initialized project before carouseling.

```sh
cp "$repo/agents/parcel-desk/.agc/fixtures/parcel.yaml" .agc/fixtures/
cp "$repo/agents/parcel-desk/.agc/mocks/carrier.json" .agc/mocks/
agc carousel
```

Change `hours < 48` to `hours <= 48` in the disposable agent. Run `agc carousel` again. Inspect the cutoff case and the comparison archive. Restore the condition and repeat. This intentionally introduced regression tests the rule-based example. [Try the model-driven version](parcel-desk.md#run-parcel-desk-with-a-local-model) separately.

## Replay a skill

From the repository root, run the guided Parcel Review exercise with Python 3 and the installed CLI.

```sh
python3 scripts/getting-started.py
```

The exercise initializes a temporary copy, replays six saved decisions five times each and asks you to diagnose one failure. At 48 hours the rule expects `TRACE`, but the recording says `WAIT 1`. Editing the prompt alone cannot change that recording.

To check the original project, run these commands from the same repository root.

```sh
agc validate skills/parcel-review
agc eval skills/parcel-review --runs 5
```

Expect six passing cases and 30 passing attempts. For fresh answers, [run the prompt with Ollama](../skills/parcel-review/). To test your own instructions, [set up a skill project](projects.md#add-a-skill).

## Test your own agent

Run `agc scan` in your agent's directory to find available entries. Use `agc init --dry-run` to preview setup. For an existing Google ADK application, follow the example below. Python agents need [their SDK and dependencies](local-agents.md) in a Python 3.12 `.venv`.

```sh
agc init --framework google-adk
```

Other options are [`openai-agents`](local-agents.md#openai-agents-sdk), [`langgraph`](local-agents.md#langgraph) and [`http`](local-agents.md#local-http). Confirm the detected agent. AgentCarousel adds `.agc/` without changing your application files.

### Discover and review tests

```sh
agc discover --preview
agc discover
agc review
agc carousel
```

For manual cases, put [fixtures](fixture-format.md) in `.agc/fixtures/` and simulated responses in `.agc/mocks/`. Run `agc validate`, then `agc carousel`. Run discovery again when the behavior you want to cover changes.

### Run your first test with explicit options

Review the launcher and [credential settings](local-agents.md#decide-what-may-run) before approving. Your application runs with your permissions and can make real network requests or incur charges. Only intercepted tools receive simulated results.

```sh
agc trust --target local
agc eval --target local --runs 5 --run-id original
```

If a case passes only 3/5 times, inspect the tool calls. Check errors and timeouts separately.

### Compare versions

Change one instruction. Keep the tests fixed.

```sh
agc eval --target local --runs 5 --run-id candidate
agc compare candidate --baseline original
```

Run the comparison even if a test fails. Look for individual cases that got worse. A comparison that flags a regression exits with code 1.

## Try the calendar example

After [installation](#install-agentcarousel), start [Ollama](https://ollama.com/download). From the AgentCarousel checkout, use Python to test two prompts on four chats. All calendar actions are simulated.

```sh
ollama pull qwen2.5:7b
python scripts/check-calendar.py
```

The first prompt checks for a time and place. The second checks whether both people still agree. On one run, Qwen went from **15/20 to 20/20** correct decisions. All five improvements came from the [cancelled sitter chat](../agents/calendar/.agc/fixtures/cases.yaml). Results vary.

For a working example without a model download, [create a framework starter](local-agents.md#try-a-starter).

## Test a model or prompt

To test messages directly, run one of these commands from a directory containing [test cases](fixture-format.md) in `fixtures/`. For a skill project, run from its root and omit `fixtures/` so agc uses the project instructions and cases. This skips your application's memory and tools.

With Ollama, use the local endpoint.

```sh
agc eval fixtures/ --execution-mode live --model ollama/qwen2.5:7b \
  --generator-endpoint http://127.0.0.1:11434/api/generate
```

For OpenAI, set `OPENAI_API_KEY` in your environment. This sends the messages to OpenAI and may incur charges.

```sh
agc eval fixtures/ --execution-mode live --model gpt-4o-mini
```

## Test a deployed service

Use the [HTTP guide](agent-adapter.md#http-transport) for an authorized service that speaks `agc-agent/1`. The `local` target supports local processes and loopback HTTP only.

## Inspect and validate

From your agent project, check accepted tests without running the agent.

```sh
agc validate
```

## Export and verify evidence

After comparing versions, share the candidate run with a reviewer.

```sh
agc export candidate --out candidate.tar.gz
agc verify candidate.tar.gz
```

An unsigned archive lets the reviewer check file integrity offline. It does not establish who created the archive. See [CI setup](local-agents.md#decide-what-may-run) and [sharing both runs](carousel.md).
