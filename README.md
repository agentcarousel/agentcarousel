# AgentCarousel

**Can I trust my AI agent to do what it's supposed to do, every time?**

AgentCarousel (`agc`) is a CLI for testing AI agents and skills. It repeats the same tasks so you can spot inconsistent replies and missed tool calls.

[AgentCarousel.com](https://agentcarousel.com) · [Interactive demo](https://agentcarousel.com/scribe-demo) · [Quick start](#quick-start) · [CLI command reference](#cli-command-reference)

## Installation

Build 0.20.0 from this checkout with Rust. Run these commands from the repository root.

```sh
cargo build --locked -p agentcarousel --bin agc
export PATH="$PWD/target/debug:$PATH"
agc --version
```

## Quick start

**[Test a skill with your own Ollama endpoint](docs/quick-start.md)**. Run six ready-made tests, inspect a reply and verify the saved run. You only need a running Ollama server and an installed chat model after building AGC.

Try a saved greeting offline. No model or account required.

```sh
agc carousel --offline --example
```

Expect 1/1 [100%] recorded responses passed and zero model calls. [Try a failing example](docs/results.md#find-the-failure-and-check-the-fix) to inspect and compare runs.

To test your own skill, start in the directory containing `SKILL.md`. Use `agc config` to select a local model. Run one command at a time.

```sh
agc init                  # Set up the project
agc discover              # Propose tests
agc review                # Check expectations and permissions
agc carousel              # Run each test five times per mode by default
```

For local Ollama, use `agc run --verbose` to see prompts and responses. Use `agc run --dry-run` to inspect the plan without inference. Check the destination and inputs before approving the [run plan](docs/run-planning.md). Already have tests? [Validate and review them](docs/authoring.md) directly. See [setup](docs/first-visit.md) for scripted skills and standalone agents.

## CLI command reference

Use `agc --help` for commands and `agc help carousel` for run options.

| Command | What it does | Useful flags |
| --- | --- | --- |
| `agc init` | Set up a skill or agent | `--dry-run` previews files |
| `agc discover` | Propose new tests | `--include-tests --preview` shows existing tests for review |
| `agc validate PATH` | Check definitions | `--strict` fails on warnings |
| `agc review` | Review tests | `--suite tests/greetings.yaml` opens an authored suite |
| `agc carousel` (alias `agc run`) | Repeat tests | `--dry-run` checks the plan. `--filter greeting --repeat 1` debugs one pass |
| `agc history` | List saved runs | `--limit 5` shows the latest five |
| `agc show TEST_ID` | Inspect a failure | `--run RUN_ID --verbose` shows captured replies |
| `agc compare` | Check for regressions | `agc compare AFTER --baseline BEFORE` compares two run IDs |
| `agc export` | Save the latest run | `--last 1 --out evidence.tar.gz` |
| `agc verify FILE` | Check an archive | `--runtime run.json` checks a directory record |

### Reports and CI

From the repository root, score fixtures, save a report and verify the archive.

```sh
agc carousel examples/skills/parcel-review --offline --ci --html results.html --evidence original.tar.gz
agc verify original.tar.gz
```

Use `--json` for scripts. `--ci` stops if approval is missing. Verification checks integrity. Read the [results](docs/results.md) to see which tests passed.

[Example skills](examples/skills) · [Example agents](examples/agents) · [Run options](docs/run-planning.md) · [Migration and exit codes](docs/command-migration.md) · [Developer reference](docs/developer-model.md) · [Domain model](docs/domain.md)
