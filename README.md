# AgentCarousel

AgentCarousel (`agc`) repeats tests on your AI skill or agent to catch inconsistent replies, missed steps and forbidden tool calls.

In a [simulated visit](https://agentcarousel.com/scribe-demo), a scribe turned an unclear phrase into the wrong medication. **Would your model flag the uncertainty or guess a name?**

## Quick start

Build 0.20.0 from the repository root with Rust 1.95 or later. Use Bash or Zsh.

```sh
cargo build --locked -p agentcarousel --bin agc
export PATH="$PWD/target/debug:$PATH"
agc --version
```

Expect `agc 0.20.0`. The first build may download the Rust toolchain and dependencies.

1. **[Test your model with Scribe](docs/quick-start.md)**. Use an installed Ollama chat model on six synthetic transcripts. Run each three times and inspect any failed repetition. No API key required.
2. **[Catch a substitution offline](docs/quick-start.md#reproduce-a-failure-offline)**. Check the same six cases with prepared answers. Change one answer, see the regression, then restore it. No model required.
3. **[Test an agent’s actions](docs/agent-testing.md)**. Check that a support agent looks up a shipment before opening an investigation and waits when it has no permission to act.

Read both **executions passed** and **tests passing every repetition**. A test that passes twice and fails once contributes 2/3 [66.7%] executions and 0/1 [0%] tests passing every repetition.

## Check what an agent did

An agent tells the customer to wait two hours. Did it open an investigation anyway? The [parcel walkthrough](docs/agent-testing.md) shows how to catch a forbidden request even when the reply passes.

```text
✓ Reply       Check again in 2 hours
✓ Required    lookup_shipment("PK-31001")
✗ Forbidden   open_trace("PK-31001")
```

This example summarizes a deliberate failure with simulated carrier tools.

## Test your project

In a directory with `SKILL.md`, run one command at a time. Review proposed tests and check the plan’s inputs, destination and permissions before running it.

```sh
agc init
agc config --local
agc discover
agc review
agc carousel --dry-run
agc carousel
```

Fresh runs default to five repetitions per test and mode. `agc run` is an alias for `agc carousel`. You can also [write tests](docs/authoring.md) or [set up a standalone agent](docs/first-visit.md#standalone-agent).

## Inspect a failure

| Goal | Command |
| --- | --- |
| Find the run ID | `agc history --limit 5` |
| Inspect one test | `agc show TEST_ID --run RUN_ID --verbose` |
| Try a fix once | `agc run --filter TEST_ID --repeat 1` |
| Repeat the full suite | `agc run` |
| Compare full runs | `agc compare AFTER --baseline BEFORE` |

## Reports and CI

See what happens in GitHub Actions when one prepared reply guesses a medication. The regression job deliberately fails. Every run verifies its evidence archive.

[Passing run](https://github.com/agentcarousel/agentcarousel/actions/runs/53272878368) · [Detected regression](https://github.com/agentcarousel/agentcarousel/actions/runs/53272880679) · [Repaired run](https://github.com/agentcarousel/agentcarousel/actions/runs/53272882895)

[Run the demo locally](docs/ci.md#run-it-locally) or [copy the workflow](docs/ci.md#check-your-own-skill) for your project.

[Run options](docs/run-planning.md) · [CLI reference](docs/cli.md) · [Read results](docs/results.md) · [Developer reference](docs/developer-model.md) · [AgentCarousel.com](https://agentcarousel.com)
