# AgentCarousel

**Can I trust my AI agent to do what it’s supposed to do, every time?**

AgentCarousel (`agc`) reads your agent or skill instructions and proposes tests. You review the scenarios, edit the expected outcomes and approve the tests. Then `agc` runs each test repeatedly to measure how often your agent gets it right.

<p align="center">
  <img src="docs/assets/agc-carousel.svg" width="610" alt="Set up with agc init, propose tests with agc discover, approve them with agc review, then run and compare results with agc carousel.">
</p>

## How do you test an agent that gives different answers?

AgentCarousel brings deterministic testing to nondeterministic AI systems by keeping the test inputs and checks fixed while the agent’s behavior can vary. Suppose your application requires exactly `TRACE`. If the agent returns `TRACE` four times and `TRACE!!!` once, you see four passes and one failure. A single run could easily miss that failure.

Change a prompt, model or tool and run **`agc carousel`** again. Compare the results against your baseline and verify the evidence offline. Even five passes out of five can’t guarantee the next answer.

## A correct decision can still break your application

In the parcel example, `TRACE` tells the application to open a shipment trace. Adding exclamation marks preserves the meaning for a human reader, but the application’s parser rejects the reply.

[Try the five parcel cases offline or with a live model](examples/conflicting-instructions/README.md). In the two-rotation replay below, 8 of 10 decisions are correct and only 2 replies match exactly. The second recording shows how to inspect the failures and verify the evidence.

![Replaying five parcel cases before and after changing the recorded answers](docs/assets/parcel-conflict.gif)

<details>
<summary>Investigate the regression and verify both archives</summary>

![Inspecting the failed run and verifying both archives](docs/assets/parcel-investigation.gif)

</details>

## See the workflow

These [parcel examples](docs/getting-started.md#try-a-skill-and-an-agent) use a local Ollama model for discovery. Each recording skips a proposal and runs the checked-in tests twice. Playback timing is shortened.

<details>
<summary>Skill · Parcel Review passes 9 of 12 attempts</summary>

The live model fails both attempts on the duplicate ticket and gives two different answers when data is missing. Your results may vary.

![Parcel Review with local Ollama](docs/assets/parcel-review-workflow.gif)

</details>

<details>
<summary>LangGraph agent · Parcel Desk passes all 16 attempts</summary>

The rules agent uses simulated tools. All eight cases pass on both rotations, so AgentCarousel saves a baseline.

![Parcel Desk with simulated tools](docs/assets/parcel-desk-workflow.gif)

</details>

## Installation

The four-command workflow requires **AgentCarousel 0.17.0** or later. Check `agc --version` before starting. To build [this version](CHANGELOG.md) from source, run these commands at the root of the checkout with Rust 1.95 or later.

```sh
cargo build --locked --bin agc
export PATH="$PWD/target/debug:$PATH"
agc --version
agc carousel --help
```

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

## Quick start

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

For example, a parcel support skill should wait at 47 hours overdue and open a trace at 48. Check both cases in review. Accept an expectation only when it matches the policy. You can also [write tests yourself](docs/fixture-format.md) in `.agc/fixtures/`.

### Test an agent

Run the same commands from your application directory. Install its dependencies in a Python 3.12 `.venv`. AGC recognizes supported LangGraph, Google ADK and OpenAI Agents SDK entries. Use `agc scan` to list projects in a larger repository.

Check tool calls and simulated results in review. Before the first run, inspect the proposed execution details. Approval lets application code run as you. Only intercepted tools receive simulated results. Your application still chooses its own model.

### Read the result

Five rotations give every case five attempts. A case can consistently give the wrong answer or vary between attempts. Inspect the individual outcomes with `agc report show <run-id> --verbose`. The first complete passing run establishes a baseline. Future runs compare against it and save a verified archive under `.agc/evidence/`.

[How AGC builds confidence in a result](docs/assurance.md) · [Try both parcel examples](docs/getting-started.md) · [Run in CI](docs/continuous-testing.md) · [Verify evidence](docs/carousel.md)

### Try it in two minutes

For a guided exercise with saved responses, run `python3 scripts/getting-started.py` from this checkout. No model or API key is needed. Replay checks scoring against fixed responses. Use live generation to measure model behavior.


## CLI commands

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
| `agc metrics` | Measure drift and coverage. | `--skill <name>`, `--limit 10` |
| `agc scope` | Define risks and check test coverage for each one. | `init`, `check` |
| `agc compliance` | Map results to framework controls and find gaps. | `report`, `gaps --framework eu-ai-act` |
| `agc bundle` | Package a test suite or check its file hashes. | `pack --out suite.tar.gz`, `verify` |
| `agc export` | Package run results as evidence. | `--last 1 --out evidence.tar.gz`, `--sign-key <path>` |
| `agc verify` | Check archive hashes and verify a signature with a trusted key. | `evidence.tar.gz --minisign-pubkey <path>` |
| `agc completions` | Generate a shell completion script. | `agc completions zsh` |
| `agc update` | Update the CLI. | `--check` to check without installing |

[Run the live LangGraph example](docs/parcel-desk.md) to test Parcel Desk on your machine.

[Getting started](docs/getting-started.md) · [Test your agent](docs/local-agents.md) · [Test a skill](docs/projects.md) · [CLI reference](docs/reference.md) · [Share evidence](docs/carousel.md)
