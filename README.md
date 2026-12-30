# AgentCarousel

**Can I trust my AI agent to do what it's supposed to do, every time?**

AgentCarousel (`agc`) is a CLI for testing AI agents and skills. It repeats the same tasks so you can spot inconsistent replies and missed tool calls.

[AgentCarousel.com](https://agentcarousel.com) · [Interactive demo](https://agentcarousel.com/scribe-demo) · [Quick start](#quick-start) · [CLI command reference](#cli-command-reference)

![Hello World in AgentCarousel 0.19.0](docs/hello-world.gif)

## Installation

Choose one method. The quick start requires `agc` 0.19.0 or later. If `agc --version` shows an older release, use the last command from the root of this checkout.

```sh
curl -fsSL https://install.agentcarousel.com | sh       # Installer script
cargo install agentcarousel                             # Cargo
brew install agentcarousel/agentcarousel/agentcarousel  # Homebrew
cargo install --locked --path crates/agentcarousel      # From source
```

## Quick start

With Ollama running and a model installed, create a skill that replies `Hello, world!` on request. Change `MODEL_ENDPOINT` if your Ollama server uses a different address.

```sh
MODEL_ENDPOINT=http://127.0.0.1:11434                   # Your Ollama server
mkdir hello-world && cd hello-world
cat > SKILL.md <<'SKILL'
---
name: hello-world
description: Respond to requests to run Hello World.
---
When asked to run Hello World, reply with exactly "Hello, world!".
Do not call any tools.
SKILL
```

Run one command at a time. Choose your model and **instructions** mode to check replies without running tools. At approval prompts, type `details` to inspect the request or `yes` to approve it.

```sh
agc init --endpoint "$MODEL_ENDPOINT"                   # Set up the project
agc discover --endpoint "$MODEL_ENDPOINT"               # Propose tests
agc review --endpoint "$MODEL_ENDPOINT" --repeat 3       # Review and approve
agc carousel --endpoint "$MODEL_ENDPOINT" --repeat 3      # Run each test 3 times
```

If `agc discover` proposes several tests, keep the **explicit** Hello World test by number. When it says the test is ready for review, exit code `6` is expected. Continue with `agc review`.

Look for `Hello, world!` in all three replies. To inspect each attempt, open the HTML report at the path printed by `agc carousel`.

## CLI command reference

Use `agc carousel` or its alias `agc run` from your project directory. See `agc run --help` and the [command migration guide](docs/command-migration.md).

| Command | What it does | Useful flags |
| --- | --- | --- |
| `agc init` | Set up a skill or agent. | `--endpoint <url>` points to your Ollama server. `--model ollama/<id>` selects an installed model. |
| `agc discover` | Turn project instructions into proposed tests. | `--preview` shows the request without sending it. |
| `agc review` | Approve expected behavior and model requests. | `--preview` shows what needs approval without saving decisions. |
| `agc carousel` | Repeat the reviewed tests. | `--repeat 3` runs each test three times per mode. The default is 5. |
| `agc carousel --history` | Inspect past runs without calling the model. | `--html history.html` saves a report. `--json` prints results for scripts. |
| `agc verify --runtime run.json` | Check a saved run offline. | `--sha256 <digest>` compares it with a digest you saved separately. |

Use `--mode instructions` to check replies, `--mode simulated` to supply sample tool results, or `--mode real` to run approved tools in isolation. Use `--mode all` to compare all three.

### Reports and CI

In the same project, use `--ci` to rerun approved tests without prompts and `--json` to print structured results. Use `--html` to save a report and `--evidence` to save a record for offline verification.

```sh
agc carousel --endpoint "$MODEL_ENDPOINT" --ci --json \
  --html report.html --evidence run.json
```

To set a baseline, choose a passing run from `agc carousel --history` and approve it with `agc review --endpoint "$MODEL_ENDPOINT" --approve-baseline <run-id>`. Add `--require-baseline` to `agc carousel` to fail if a compatible baseline is missing.

### Projects with test fixtures

From the repository root, try `agc run --offline examples/skills/parcel-review` for an offline example. See [example skills](examples/skills) and [example agents](examples/agents) for more projects.

| Command | What it does | Useful flags |
| --- | --- | --- |
| `agc validate <path>` | Check test files without running them. | `--strict` treats warnings as errors. |
| `agc run --offline <path>` | Run tests offline with recorded replies. | `--filter '<pattern>'` selects case IDs. `--fail-fast` stops at the first failure. |
| `agc carousel <path>` | Score a test suite. | Use `--preview` to review the plan. `--repeat 3` repeats each case three times. |
| `agc report list` | List recent runs. | `--limit 5` shows the five most recent runs. |
| `agc compare` | Check for regressions against a saved run. | `--latest --baseline <run-id>` compares the latest run with the one you select. |
| `agc export` | Package runs for offline verification. | `--last 1 --out evidence.tar.gz` exports the latest run. |
| `agc verify evidence.tar.gz` | Check the exported archive offline. | `--json` prints the verification result for scripts. |
