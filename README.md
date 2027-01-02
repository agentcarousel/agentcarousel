# AgentCarousel

[![Main branch CI](https://github.com/agentcarousel/agentcarousel/actions/workflows/agentcarousel.yml/badge.svg?branch=main)](https://github.com/agentcarousel/agentcarousel/actions/workflows/agentcarousel.yml) [![MIT license](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

**Your agent passed once. Will it pass again?**

AgentCarousel (`agc`) is a Rust CLI for testing AI agents and skills. Repeat the same inputs, check replies and tool calls, and catch regressions in CI.

One [greeting test](examples/greeting/suite.yaml) expects `Hello!`. Run it against five prepared replies and the third says `Hi!`. Here’s the terminal output from that offline run.

```text
[FAIL] greeter/greeting Inconsistent      4/5 [80%]
    Repetition 3  At least one check failed.
  Executions passed                 4/5 [80%]
  Tests passing every repetition    0/1 [0%]
  Inconsistent tests                1
```

Four replies passed. The only test failed at least once. A perfect score describes the runs you observed and can’t guarantee the next one.

## Quick start

Build 0.20.0 from this checkout or [download the source with examples](https://github.com/agentcarousel/agentcarousel/archive/54270956c079e7a2aa219da323324061337d0c6b.zip). From the repository root, use Bash or Zsh with [Rust](https://rustup.rs/) and a C compiler. The first build may download dependencies.

```sh
cargo build --locked -p agentcarousel --bin agc
repo="$PWD"
export PATH="$repo/target/debug:$PATH"
export AGENTCAROUSEL_WORKLOAD=synthetic
agc --version
agc run --offline --example
```

Expect `agc 0.20.0` and **1/1 [100%]** on a built-in recording. No model, API key or running agent is needed. Offline runs score existing responses.

### Find the failure and check the fix

Use a fresh temporary copy so you can repeat the demo. Keep this shell for the examples only.

```sh
work=$(mktemp -d)
cp -R "$repo/examples/greeting" "$work/"
cd "$work/greeting"
cat > agentcarousel.toml <<'TOML'
[report]
history_db = "history.db"
TOML
agc validate suite.yaml
agc run suite.yaml --offline --mock-dir before --repeat 5 --run-id original --capture-responses --evidence before.tar.gz
```

**Exit 1 is expected.** Inspect repetition 3, then check the archive. Verification succeeds because the archive faithfully records the failure.

```sh
agc history --limit 1
agc show greeter/greeting --verbose
agc verify before.tar.gz
agc run suite.yaml --offline --mock-dir after --repeat 5 --run-id fixed --evidence after.tar.gz
agc history
agc verify after.tar.gz
agc compare fixed --baseline original
```

The [corrected replies](examples/greeting/after/answers.json) pass **5/5 [100%]**. Only the third reply changed. Swap `fixed` and `original` in the comparison to see a regression.

## Test a local model

Can a scribe flag an unclear name without guessing? The [Scribe skill](examples/skills/scribe-quickstart) checks synthetic text from a [simulated visit](https://agentcarousel.com/scribe-demo). It never updates a chart.

Start Ollama locally. In the same shell, run `ollama list` and replace `llama3.2:3b` below with an installed chat model. Keep the `ollama/` prefix.

```sh
cp -R "$repo/examples/skills/scribe-quickstart" "$work/"
cd "$work/scribe-quickstart"
cat > agentcarousel.toml <<'TOML'
[report]
history_db = "history.db"
TOML
endpoint=http://127.0.0.1:11434
model=ollama/llama3.2:3b
agc run --model "$model" --endpoint "$endpoint" --filter unclear-name --repeat 3 --capture-responses --dry-run
```

Check the destination, [input](examples/skills/scribe-quickstart/.agc/fixtures/cases.yaml) and **three planned executions, zero starts**. The next command sends the instructions and transcript to your server and saves replies locally. Keep the history private.

```sh
agc run --model "$model" --endpoint "$endpoint" --filter unclear-name --repeat 3 --capture-responses
agc show scribe-quickstart/unclear-name --verbose
```

If the run fails, use the repetition numbers in the detailed output to find the reply that differed. The expected line is `REVIEW | transit room | 50 mg | bedtime`. Even a correct transcription fails if it skips review. Results can vary. Remove `--filter unclear-name` from both commands to try all six cases.

## Check what an agent did

A parcel agent tells a customer to wait two hours. Did it also open an investigation? The [LangGraph example](docs/reference.md#test-a-standalone-agent) checks tool names, arguments and order against [eight cases](examples/agents/parcel-desk/.agc/fixtures/parcel.yaml). At 46 hours overdue, `open_trace` fails the test even if the reply passes. At 48 hours, it’s required after `lookup_shipment`.

## Add a check to your project

Start with one input and an observable expectation. Copy the [greeting suite](examples/greeting/suite.yaml) and its [answers](examples/greeting/before/answers.json), or [set up your skill or agent](docs/reference.md#project-setup). Use `agc validate` to check definitions and `agc run --dry-run` to review a runnable project before execution.

For a skill with fixtures and prepared replies, [copy the GitHub Actions workflow](examples/skill-ci.yml) to `.github/workflows/skill.yml`. It checks replies on pull requests and preserves reports on failure. Run the same check locally from the skill root.

```sh
agc run --offline --suite fixtures --ci
```

Try the [repository’s CI demonstration](docs/ci.md) with Bash and `jq`. It changes one Scribe reply and verifies the repair against the original baseline.

```sh
bash "$repo/scripts/scribe-demo.sh"
```

[Passing run](https://github.com/agentcarousel/agentcarousel/actions/runs/53272878368) · [Intentional failure](https://github.com/agentcarousel/agentcarousel/actions/runs/53272880679) · [Repaired run](https://github.com/agentcarousel/agentcarousel/actions/runs/53272882895)

## Reference and support

[CLI, configuration and troubleshooting](docs/reference.md) · [Report an issue](https://github.com/agentcarousel/agentcarousel/issues/new/choose) · [Contribute](.github/CONTRIBUTING.md) · [Security](.github/SECURITY.md) · [Changelog](CHANGELOG.md) · [AgentCarousel](https://agentcarousel.com)
