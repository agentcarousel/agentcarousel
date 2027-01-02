# AgentCarousel

AgentCarousel (`agc`) repeats tests on your AI agent or skill so you can spot inconsistent replies, missed steps and forbidden tool calls.

## Quick start

Build 0.20.0 with Rust 1.95 or later. From the repository root in Bash or Zsh, try the bundled example without a model or account.

```sh
cargo build --locked -p agentcarousel --bin agc
export PATH="$PWD/target/debug:$PATH"
agc --version
agc carousel --offline --example
```

Expect one recorded response to pass, **1/1 [100%]**, with zero model calls. [Try a failing example](docs/results.md#find-the-failure-and-check-the-fix) or [test a skill with Ollama](docs/quick-start.md).

## Test your project

In a directory with `SKILL.md`, run one command at a time to choose a model, generate tests and review them. You can also [write tests by hand](docs/authoring.md) or [set up a standalone agent](docs/first-visit.md#standalone-agent).

```sh
agc init
agc config
agc discover
agc review
agc carousel --dry-run
agc carousel
```

Check the tests, destination and permissions before you approve a run. `agc run` is an alias for `agc carousel`. Fresh runs default to five repetitions per test and mode.

## Inspect a failure

| Goal | Command |
| --- | --- |
| Find the run ID | `agc history --limit 5` |
| Inspect one test | `agc show TEST_ID --run RUN_ID --verbose` |
| Try a fix once | `agc run --filter TEST_ID --repeat 1` |
| Repeat the full suite | `agc run` |
| Compare full runs | `agc compare AFTER --baseline BEFORE` |

Check both **executions passed** and **tests passing every repetition**. A correct reply can still fail if the agent made a forbidden call.

## Reports and CI

Run this in a separate CI step from the repository root. It scores six saved answers, writes an HTML report and verifies the archive.

```sh
export AGENTCAROUSEL_WORKLOAD=synthetic
agc carousel examples/skills/parcel-review --offline --ci --html results.html --evidence original.tar.gz
agc verify original.tar.gz
```

`--ci` stops on missing approval. Use `--json` for scripts. Verification checks integrity. Read the [results](docs/results.md) for the verdict.

[Project setup](docs/first-visit.md) · [Run options](docs/run-planning.md) · [Configuration and exit codes](docs/cli.md) · [Developer reference](docs/developer-model.md) · [AgentCarousel.com](https://agentcarousel.com)
