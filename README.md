# AgentCarousel

AgentCarousel (`agc`) repeats tests so you can spot inconsistent agent or skill behavior, inspect the exact failure and check a fix under matching conditions.

## Quick start

From the repository root, build this 0.20.0 checkout with Rust. These shell examples use the local binary. The build may download dependencies. The first test needs no account, model or setup.

```sh
cargo build --locked -p agentcarousel --bin agc
export PATH="$PWD/target/debug:$PATH"
agc --version
agc run --offline --example
```

The bundled synthetic recording gives this abbreviated output.

```text
Recorded responses passed   1/1 [100%]
Model calls                 0
Agent executions            0
Tool executions             0
```

That checks one saved answer. Replaying it five times would still give you one observation. Try `agc carousel --offline --example --repeat 5` to see the rejection (exit 2).

## Write down what should happen

A **Project** holds settings and history. The **Target** is the skill, agent or system you want to check. A **Suite** orders your **Tests**. A **Run** executes a selection under one plan. Each **Result** explains an outcome and the evidence behind it.

Start with a bare skill in a new directory. Save this as `SKILL.md`.

```markdown
---
name: greeter
description: Greet the user.
---
When asked to say hello, respond with exactly "Hello!".
```

Run the setup commands there. Inspect the proposed files before creating them.

```sh
agc init --dry-run
agc init --yes
mkdir -p tests
```

Save **one** of these equivalent definitions as `tests/greetings.yaml` or `tests/greetings.json`.

```yaml
tests:
  - name: Greeting
    input: Say hello.
    expect:
      response: Hello!
```

```json
{"tests":[{"name":"Greeting","input":"Say hello.","expect":{"response":"Hello!"}}]}
```

Use the matching extension below. Authored tests go directly to review.

```sh
agc validate tests/greetings.yaml
agc review --suite tests/greetings.yaml
```

Inspect the normalized check. [Sealing a suite](docs/authoring.md) saves a revision. It grants no execution rights. This checkout supports authored checks through the [offline bundle](docs/offline.md) and Rust evaluator. Fresh CLI runs need a runnable fixture or directory suite. The next exercise supplies the fixture for this same expectation.

- **Scripted greeting** — Inspect the [Hello World skill](crates/agentcarousel/tests/fixtures/runtime/hello-world/SKILL.md) and its [script](crates/agentcarousel/tests/fixtures/runtime/hello-world/scripts/ping.py). Run `agc init --dry-run` in that skill directory to count scripts without running them. Use [script assertions](docs/authoring.md#compare-a-report-to-its-source) to check the captured exit and stdout separately from the response. A success message alone proves neither.
- **Standalone agent** — From the repository root run `agc validate examples/agents/parcel-desk`. This checks the [agent's fixtures](examples/agents/parcel-desk/.agc/fixtures) without importing Python or requiring a skill. Inspect the adapter and [local trust settings](docs/first-visit.md) before allowing execution.

## Find the failure and check the fix

From the repository root, copy the [synthetic greeting](examples/greeting) into a temporary directory. Use a new temporary directory for each attempt. Its configuration keeps this exercise out of your usual history.

```sh
work=$(mktemp -d)
cp -R examples/greeting "$work/"
cd "$work/greeting"
printf '[report]\nhistory_db = "history.db"\n' > agentcarousel.toml
agc validate suite.yaml
agc carousel suite.yaml --offline --mock-dir before --repeat 5 --capture-responses --evidence before.tar.gz
```

**Expect exit 1.** The fifth execution finishes, but the third response was wrong. Capture saves individual replies locally, so use it only with safe data. Inspect the failure before running another test.

```sh
agc history --limit 1
agc show greeter/greeting --verbose
agc verify before.tar.gz
```

The abbreviated plain-text result shows why one failure matters.

```text
[FAIL] greeter/greeting Inconsistent      4/5 [80%]
  Executions passed                      4/5 [80%]
  Tests passing every repetition         0/1 [0%]
```

Repetition 3 returned `Hi!` instead of `Hello!`. Verification succeeds because the archive faithfully records the failure. Save the full run ID from history.

The `after` directory models a fix to use the exact greeting on every branch. Compare [before](examples/greeting/before/answers.json) and [after](examples/greeting/after/answers.json). The extra unnumbered answer supplies the one-pass debug check. The full rerun uses only the five numbered answers.

```sh
agc run suite.yaml --offline --mock-dir after --filter greeting --repeat 1
agc run suite.yaml --offline --mock-dir after --repeat 5 --evidence after.tar.gz
agc history
agc verify after.tar.gz
```

Replace AFTER and BEFORE with the full five-pass IDs, newest first. Skip the one-pass run.

```sh
agc compare AFTER --baseline BEFORE --json
```

Check `data.scope.full` is true. Executions passed rose from 4/5 [80%] to 5/5 [100%]. Tests passing every repetition rose from 0/1 [0%] to 1/1 [100%]. This comparison shows how scoring changes with synthetic answers. The target version is unknown. It cannot establish a live improvement.

## Check an agent repair

**Carouseling** means repeating the same ordered tests under comparable conditions. For a runnable project, use `agc run --preview` to check the selection, destinations and permissions. Fresh runs default to five repetitions per test and mode. Use `--repeat 1` to debug, then repeat the original full plan. Review each changed plan. [Run planning](docs/run-planning.md) explains approval and CI refusal.

For a working agent example, run the [Rust adapter tests](crates/agentcarousel/tests/agent_adapter.rs) from the repository root with cached dependencies.

```sh
cargo test --frozen -p agentcarousel --test agent_adapter
```

In `parcel_repair`, the synthetic agent opens a trace before checking shipment status on repetition 3. The repaired agent checks status first. AGC observes the requests and simulates the tool responses. The [full comparison](docs/results.md#compare-a-repair) checks 59/60 [98.3%] → 60/60 [100%] executions and 11/12 [91.7%] → 12/12 [100%] tests. A perfect run describes only the tested conditions. Missing observations remain unknown. An agent’s own claim cannot prove that an action occurred.

## CLI command reference

`agc carousel` and `agc run` are the same command. Use `agc --help`, `agc help run` or `agc help advanced` for the installed build.

| Goal | Guide |
| --- | --- |
| Add tests or review discovery permissions | [First visit](docs/first-visit.md) · [Assertions](docs/authoring.md) |
| Choose a run path or update automation | [Configuration, migration and exits](docs/command-migration.md) |
| Inspect a failure, compare runs or export evidence | [Results and CI](docs/results.md) · [Terminal output](docs/terminal-output.md) |
| Trace a result to Rust | [Developer model and Proving Grounds](docs/developer-model.md) · [Assurance code map](docs/assurance-code-map.md) |
