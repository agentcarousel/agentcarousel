# AgentCarousel

**Can I trust my AI agent to do what it’s supposed to do, every time?**

AgentCarousel (`agc`) helps you test an agent or skill. You can [ask a model to suggest tests](docs/reference.md#generate-tests-from-instructions) or [write your own](docs/reference.md#write-a-test). You decide what counts as a correct answer and which tools the agent may use. Then `agc` runs each test repeatedly and shows you how often the agent gets it right.

<p align="center">
  <img src="docs/assets/agc-carousel.svg" width="610" alt="Set up your project with agc init, suggest tests with agc discover, approve them with agc review, then run and compare results with agc carousel.">
</p>

## How do you test an agent that gives different answers?

Keep the question and the checks the same. Suppose your application expects exactly `Hello!`. The agent says `Hello!` four times and `Hi!` once. If you only tried it once, you might never see the failure.

Change the prompt, model or tool and run **`agc carousel`** again. Compare the results with the first run. Even five passes out of five can’t guarantee the next answer.

## What if the agent says the right thing but does the wrong thing?

A package is 46 hours overdue. The agent tells the customer to wait two more hours. That’s the right answer. But what if it also opens an investigation?

In this [LangGraph example](docs/reference.md#test-a-standalone-agent), the Parcel Desk agent should look up the shipment and stop there. At 48 hours, it should look up the shipment and open an investigation. AgentCarousel checks both the reply and the calls the agent made, in order.

## Installation

Build 0.20.0 from this checkout or [download the source and examples](https://github.com/agentcarousel/agentcarousel/archive/54270956c079e7a2aa219da323324061337d0c6b.zip). You’ll need [Rust](https://rustup.rs/) and a C compiler. From the repository root, open Bash or Zsh and run these commands.

```sh
cargo build --locked -p agentcarousel --bin agc
repo="$PWD"
export PATH="$repo/target/debug:$PATH"
agc --version
```

## Quick start

Use the shell from [Installation](#installation) for these examples only. Try a built-in test with a saved reply. You don’t need a model or an API key.

```sh
export AGENTCAROUSEL_WORKLOAD=synthetic
agc run --offline --example
```

You should see **1/1 [100%]**. Now try the [greeting test](examples/greeting/suite.yaml) with five saved replies.

### Find the failure and check the fix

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

```text
[FAIL] greeter/greeting Inconsistent      4/5 [80%]
    Repetition 3  At least one check failed.
  Executions passed                 4/5 [80%]
  Tests passing every repetition    0/1 [0%]
  Inconsistent tests                1
```

Four replies passed. Why does the next line say **0/1**? There’s only one test, and it failed on the third try. That’s why the command exits with code 1.

<details>
<summary>See the third reply and compare the fix</summary>

```sh
agc history --limit 1
agc show greeter/greeting --verbose
agc verify before.tar.gz
```

Look for `Hi!` on repetition 3. The archive passes verification because it accurately records the failure.

Now run the same test with the [corrected replies](examples/greeting/after/answers.json).

```sh
agc run suite.yaml --offline --mock-dir after --repeat 5 --run-id fixed --evidence after.tar.gz
agc history
agc verify after.tar.gz
agc compare fixed --baseline original
```

The corrected replies pass **5/5 [100%]**. Swap `fixed` and `original` in the comparison to see a regression.

</details>

## Test a local model

What should a scribe do when it can’t make out a medication name? In this [simulated visit](https://agentcarousel.com/scribe-demo), the transcript says “transit room.” The [Scribe skill](examples/skills/scribe-quickstart) should flag those words for review instead of guessing the name.

<details>
<summary>Try the same transcript three times with Ollama</summary>

Start Ollama locally. In the same shell you used for the greeting test, run `ollama list`. Replace `llama3.2:3b` with an installed chat model. Keep the `ollama/` prefix.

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

Check the server address and [transcript](examples/skills/scribe-quickstart/.agc/fixtures/cases.yaml). The preview should show three planned executions and zero starts. The next command sends the instructions and transcript to your server and saves the replies locally. Keep the history private.

```sh
agc run --model "$model" --endpoint "$endpoint" --filter unclear-name --repeat 3 --capture-responses
agc show scribe-quickstart/unclear-name --verbose
```

Did the model ask for review all three times? The expected answer is `REVIEW | transit room | 50 mg | bedtime`. Remove `--filter unclear-name` from both run commands to try all six cases.

</details>

## Test your own skill or agent

Open a fresh shell so your own runs won’t be labeled synthetic. Make sure `agc` is on your path.

[Set up your project](docs/reference.md#project-setup) and start with one case. Check the expected reply and any tool calls you want to require or forbid. Preview the run before you let the agent act.

| Command | What it does |
| --- | --- |
| `agc init --dry-run` | Show which files setup would create. |
| `agc discover --include-tests --preview` | Show what the model would receive when suggesting tests. |
| `agc review` | Choose which proposed tests to keep. |
| `agc run --dry-run` | Show what will run and where. |
| `agc run` or `agc carousel` | Run the tests. |
| `agc history` | Find a previous run. |
| `agc compare fixed --baseline original` | Compare the two greeting runs. |

## Catch a regression in CI

[See how GitHub Actions catches a guessed medication](docs/ci.md). The example changes one saved reply, then checks the repair against the original run.

[Passing run](https://github.com/agentcarousel/agentcarousel/actions/runs/53272878368) · [Intentional failure](https://github.com/agentcarousel/agentcarousel/actions/runs/53272880679) · [Repaired run](https://github.com/agentcarousel/agentcarousel/actions/runs/53272882895)

<details>
<summary>Run the demo locally or add it to your project</summary>

In the shell you used for the quick start, run the demo with Bash and `jq`.

```sh
bash "$repo/scripts/scribe-demo.sh"
```

For a skill with synthetic fixtures and saved replies, copy [skill-ci.yml](examples/skill-ci.yml) to `.github/workflows/skill.yml`. To run the same check locally, use this command from the skill root.

```sh
agc run --offline --suite fixtures --ci
```

</details>

[CLI, configuration and troubleshooting](docs/reference.md) · [Report an issue](https://github.com/agentcarousel/agentcarousel/issues/new/choose) · [Contribute](.github/CONTRIBUTING.md) · [Security](.github/SECURITY.md) · [Changelog](CHANGELOG.md) · [AgentCarousel](https://agentcarousel.com)
