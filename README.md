# AgentCarousel

AgentCarousel tests whether your agent does what you expect. Give `agc` a skill or an agent directory, choose an installed Ollama model and review the tests it proposes. Run them repeatedly to see which skill the agent chose, which tools it requested and whether its answer matches what happened.

## Test a greeting

[Build this checkout](#installation) for the 0.19.0 directory workflow. With local Ollama and a tool-capable model, start at the repository root. Real execution also needs [a local Docker engine and the pinned Python image](docs/runtime-safety.md). Work in a copy so you can change the instructions.

```sh
cp -R examples/runtime/hello-world ./hello-world
agc init ./hello-world
agc discover ./hello-world
agc review ./hello-world
agc carousel ./hello-world
```

Keep a greeting smoke test that selects `hello-world` and calls `run_ping` once. Check its arguments and review the script before approving execution. Look for the current timestamp in the recorded output and in the agent’s reply. Each case gets five attempts per mode. A perfect run describes those attempts only.

Use the same project in CI. A fresh project stops for missing decisions. Once you have approved a compatible baseline, require it on every run.

```sh
agc carousel ./hello-world --ci --mode all
agc carousel ./hello-world --ci --mode all --require-baseline
```

[Follow the greeting step by step](docs/runtime-quickstart.md) · [Google ADK](docs/runtime-adk.md) · [Local HTTP](docs/runtime-http.md) · [CI and exit codes](docs/runtime-ci.md) · [Reference and evidence](docs/runtime-reference.md)

Prefer to try AGC without a model? [Replay a saved scribe note](#quick-start) or [spot a false reservation confirmation](examples/outcomes/).

## Quick start

Try a clinical scribe with a synthetic transcript.

In a simulated visit, a door closes as the doctor says trazodone. The scribe records tramadol. Can your test catch the switch?

```text
Audio at 0:32: “Yes. Keep taking trazodone, fifty milligrams at bedtime.”
Simplified draft: Keep taking tramadol 50 mg at bedtime.
```

Use Bash or Zsh on macOS or Linux. The replay runs offline with no API key or model.

### 1. Get ready

Choose one method and stay in the same terminal.

- **From source.** [Build the CLI from this checkout](#installation). Skip the entire installer block below, including its `PATH` change.
- **From a release.** For the replay only, you can also use 0.18.0 from [GitHub Releases](https://github.com/agentcarousel/agentcarousel/releases). Run the block below. The installer needs `curl`, `tar` and either `shasum` or `sha256sum`.

```sh
curl -fsSL https://install.agentcarousel.com | AGENTCAROUSEL_VERSION=0.18.0 sh
export PATH="$HOME/.local/bin:$PATH"
agc --version
```

#### Set up the replay

Check that `agc --version` prints `agc 0.18.0` or `agc 0.19.0`. This block creates an empty directory and writes two files for the [clinical scribe demo](https://agentcarousel.com/scribe-demo). The first defines the expected line. The second holds the draft with the wrong medication.

```sh
replay=$(mktemp -d)
cd "$replay"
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

Expect one deliberate failure.

```sh
agc test --offline true
```

### 3. Read the result

An interactive terminal shows these excerpts. Timing varies. When output is redirected, AGC returns JSON.

```text
❌  FAIL  medication-name                           (0.1s)

        AGENT REPLIED ─────────────────────────────────────────
          Keep taking tramadol 50 mg at bedtime.
```

```text
Results   0 / 1 passed   1 failure
```

The draft in `mocks/clinical-scribe.json` says tramadol instead of trazodone. Exit code 1 with this failure is expected. The rule in `fixtures/clinical-scribe/cases.yaml` looks for this exact line.

```text
Keep taking trazodone 50 mg at bedtime.
```

**Human review.** Listen at 0:32 and compare the recording with the full note. [Fix the draft in a copy](docs/getting-started.md#fix-the-draft) to see the rule pass. This exact-line rule can reject a valid paraphrase or miss contradictions elsewhere in a note. Replay checks the rule against saved answers. You need fresh answers to measure observed reliability.

[Test your own agent or skill](docs/runtime-quickstart.md)

<p align="center">
  <img src="docs/assets/agc-carousel.svg" width="610" alt="Set up with agc init, propose tests with agc discover, approve them with agc review, then run and compare results with agc carousel.">
</p>

## How do you test an agent that gives different answers?

AgentCarousel brings deterministic testing to nondeterministic AI systems by keeping the test inputs and checks fixed while the agent’s behavior can vary. If a live scribe includes the required line four times and writes tramadol once, you see four passes and one failure. A single run could easily miss that failure.

Change a prompt, model or tool and run **`agc carousel`** again. Compare the results against your baseline and verify the evidence offline. Even five passes out of five can’t guarantee the next answer.

### A higher score hid a medication error

In a synthetic visit, the patient asked for a refill. In the original Qwen3.5 9B run, all five notes that passed every automatic check said “Dispensed refill.” We changed two prompts and ran the same six synthetic recordings five times each. Attempts passing the configured 70% score threshold rose from **15 to 20 out of 30**, while **5 of 30** passed all eight checks in both runs. Changing only the note writer raised the latter count to **10 of 30**, yet all ten notes with the wrong drug still cleared the threshold. When we revised the refill checker and rescored the saved notes offline, the original run fell to **0 of 30** passing all eight checks. Its weighted pass count stayed at 15.

[![Terminal recording of agc 0.17.0 running 30 live Scribe attempts. Twenty passed the threshold and the overall evaluation failed.](docs/assets/scribe-carousel.gif)](docs/scribe-assurance.md)

The recording shows the second run on the 0.17.0 source build at 12× speed. [Read the terminal output](docs/assets/scribe-terminal.txt) or [see which prompt helped and what the checker missed](docs/scribe-assurance.md).

## Installation

Build from source to use the [0.19.0 directory workflow](CHANGELOG.md). Released versions have their own command reference.

To build from source, start at the root of this checkout with Cargo and Rust 1.95 or later. If you use rustup, it selects the [repository’s pinned toolchain](rust-toolchain.toml).

```sh
cargo build --locked -p agentcarousel --bin agc
export PATH="$PWD/target/debug:$PATH"
agc --version
agc carousel --mode all --help
```

Look for `agc 0.19.0`. The `PATH` change keeps this build available in the same shell when you change directories. [Set up the replay](#set-up-the-replay), then return to the checkout root for the other examples.

<details>
<summary>Other ways to install a released version</summary>

### Installer
```sh
curl -fsSL https://install.agentcarousel.com | sh
export PATH="$HOME/.local/bin:$PATH"
```

### Cargo

```sh
cargo install agentcarousel
```

### Homebrew

```sh
brew install agentcarousel/agentcarousel/agentcarousel
```

Download binaries from [Releases](https://github.com/agentcarousel/agentcarousel/releases)

</details>

## Existing projects and adapters

The following examples describe the earlier project format with `.agc/project.toml`, its adapters and its baseline rules. For a new Ollama project with `.agc/runtime/`, use the [directory guide](docs/runtime-quickstart.md).

### Choose a model once

```sh
agc config
agc config --test  # Check an Ollama connection
```

Choose Ollama and an installed model. For a server on another machine, enter its URL, for example `http://ollama.lan:11434`. Check where your data will go with `agc config --show`. [Configure models and endpoints](docs/reference.md#agc-config).

### Test a skill

Run these four commands from the directory containing `SKILL.md`.

```sh
agc init       # Set up this project
agc discover   # Ask a model to suggest scenarios
agc review     # Decide which expectations to keep
agc carousel   # Repeat the tests, compare results and verify the evidence
```

For a single prompt, start with `agc init prompt.md`. Review what the model will see with `agc discover --preview`. Start small with `agc discover --limit 2`.

Accept an expectation only when it matches your instructions. You can also [write tests yourself](docs/fixture-format.md) in `.agc/fixtures/`.

### Test an agent

Run the same commands from your application directory. Install its dependencies in a Python 3.12 `.venv`. AGC recognizes supported LangGraph, Google ADK and OpenAI Agents SDK entries. Use `agc scan` to list projects in a larger repository.

Check tool calls and simulated results in review. Before the first run, inspect the proposed execution details. Approval lets application code run as you. Only intercepted tools receive simulated results. Your application still chooses its own model.

An agent can call the right tool and still tell a user their reservation succeeded after a timeout. [Try the library example from source](examples/outcomes/) to measure how often the report matches the evidence, including when the agent should defer or refuse.

### Read the result

Five rotations give every case five attempts. A case can consistently give the wrong answer or vary between attempts. Inspect the individual outcomes with `agc report show <run-id> --verbose`. The first complete passing run establishes a baseline. Future compatible runs compare against it and save an archive under `.agc/evidence/`. AGC verifies archive integrity. Review the test expectations and application outputs to assess correctness.

[How AGC builds confidence in a result](docs/assurance.md) · [Run in CI](docs/continuous-testing.md) · [Verify evidence](docs/carousel.md)

## Optional second example — parcel support

At 47 hours overdue, the parcel skill should wait. At 48 hours, it should open a trace. In this example, `TRACE` tells the application to open a shipment trace. Adding exclamation marks preserves the meaning for a human reader, but the application’s parser rejects the reply.

[Try the five parcel cases offline or with a live model](examples/conflicting-instructions/README.md). The replay demonstrates how a correct routing decision can still fail an exact-output check, and how to inspect the regression and verify both archives.

From the checkout root, run `python3 scripts/getting-started.py` for the [guided Parcel Review replay](docs/getting-started.md#replay-a-skill). [Run Parcel Desk with LangGraph](docs/parcel-desk.md) to try an agent.

## CLI commands

This table covers existing projects. See the [directory options](docs/runtime-reference.md) for controlled execution, separate baseline approval and runtime records.

Use `agc --help` to list commands and `agc eval --help` to see every option for a command.
Replace values in angle brackets with your own. Find run IDs with `agc report list`.

| Command | What it does | Useful flags and examples |
| --- | --- | --- |
| `agc config` | Choose your model and server. | `--show`, `--test`, `--local`, `--model`, `--endpoint` |
| `agc scan` | List skills and agent entries. | `agc scan ./examples` |
| `agc carousel` | Repeat tests, compare runs and verify evidence. | `--runs 5`, `--replay`, `--baseline stable` |
| `agc init` | Initialize a skill, prompt or agent. | `agc init prompt.md`, `--framework langgraph --dry-run` to preview setup |
| `agc doctor` | Check your environment, configuration and suite. | `--json` for scripts |
| `agc discover` | Ask a model to propose test cases. | `--limit 3`, `--preview`, `--endpoint <url>` |
| `agc review` | Decide which proposed tests to keep. | `--list`, `--accept <id>`, `--reject <id>` |
| `agc validate` | Check suite files without running tests. | `--strict` to fail on warnings |
| `agc test` | Run tests offline with recorded responses. | `--filter <pattern>`, `--filter-tags <tag>` |
| `agc trust` | Review local code before allowing it to run. | `--target local --show` to inspect, `--target local` to authorize |
| `agc eval` | Carousel an agent and score each attempt. | `--target local --runs 5` to run each case five times |
| `agc batch` | Track a batch evaluation or collect results. | `status <batch_id>`, `fetch <batch_id>` |
| `agc report` | Browse saved runs or inspect one in detail. | `list`, `show <run_id> --json` |
| `agc compare` | Check for regressions against a baseline. | `tag <run_id> --name stable`, then `--latest --baseline stable` |
| `agc promote` | Save passing outputs as expected results for future tests. | `agc promote <run_id>` |
| [`agc robots`](docs/robots.md) | Inspect commands and saved results for automation. | `agc robots results <run_id> --require-outcomes` |
| `agc metrics` | Measure drift, coverage and supported outcomes. | `--skill <name>`, `--limit 10` |
| `agc scope` | Define risks and check test coverage for each one. | `init`, `check` |
| `agc compliance` | Map results to framework controls and find gaps. | `report`, `gaps --framework eu-ai-act` |
| `agc bundle` | Package a test suite or check its file hashes. | `pack --out suite.tar.gz`, `verify` |
| `agc export` | Package run results as evidence. | `--last 1 --out evidence.tar.gz`, `--sign-key <path>` |
| `agc verify` | Check archive hashes and verify a signature with a trusted key. | `evidence.tar.gz --minisign-pubkey <path>` |
| `agc completions` | Generate a shell completion script. | `agc completions zsh` |
| `agc update` | Update the CLI. | `--check` to check without installing |

[Getting started](docs/getting-started.md) · [Test your agent](docs/local-agents.md) · [Test a skill](docs/projects.md) · [CLI reference](docs/reference.md) · [Share evidence](docs/carousel.md)
