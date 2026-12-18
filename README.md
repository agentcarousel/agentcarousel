# AgentCarousel

[**Carouseling**](https://agentcarousel.com/) means continuous AI agent testing.
Run the same tasks several times before and after a change to a prompt, model,
or tool. Compare the answers to see which cases got worse and which only pass
some of the time.

![agc 0.16.0 catches a late parcel that should have been traced. Five cases pass and one fails.](docs/assets/agc-parcel-v0.16.0.gif)

## Try it in two minutes

At 47 hours late, a package can wait one more hour (`WAIT 1`). At 48 hours,
the support agent should ask the carrier to trace it (`TRACE`).

Let's change the saved answer at 48 hours and see if the test catches it.
[Install `agc`](#installation), then run these commands. The demo uses saved
answers, so you don't need a model or an API key.

```sh
git clone --depth 1 https://github.com/agentcarousel/agentcarousel.git
cd agentcarousel/skills/parcel-review
agc --version
sed -i.bak 's/TRACE/WAIT 1/' .agc/mocks/responses.json
agc eval --runs 5
```

Look for **`FAIL  trace-at-cutoff`**. We changed the saved answer to `WAIT 1`,
but the [test](skills/parcel-review/.agc/fixtures/cases.yaml) still expects
`TRACE`. All five attempts replay the same wrong answer. That's **5 / 6 cases
passed** and **25 / 30 attempts passed**.

Restore the original answer and run the tests again. All six cases should pass.

```sh
mv .agc/mocks/responses.json.bak .agc/mocks/responses.json
agc eval --runs 5
```

To get a fresh answer on each attempt, [run Parcel Review with a local model](skills/parcel-review/).

## Installation

**macOS or Linux**

```sh
curl -fsSL https://install.agentcarousel.com | sh
export PATH="$HOME/.local/bin:$PATH"
```

[GitHub releases](https://github.com/agentcarousel/agentcarousel/releases)

**Cargo**

```sh
cargo install --locked agentcarousel
```

**Homebrew**

```sh
brew install agentcarousel/agentcarousel/agentcarousel
```

## CLI

Run `agc --help` to list commands or `agc eval --help` for examples and flags.

### Inspect a run

From the Parcel Review directory, check the test files and find the run you
want to inspect. Replace `RUN_ID` with the ID printed by `agc eval`.

```sh
agc validate .agc/fixtures
agc report list
agc report show RUN_ID
```

### Test your own agent

From the root of a Google ADK project, initialize the adapter and use
[Ollama](docs/getting-started.md#discover-and-review-tests) to suggest test
cases. In `agc review`, accept the cases you want to keep.

```sh
agc init --framework google-adk
agc discover --model ollama/qwen2.5:7b
agc review
```

For [other frameworks and local services](docs/local-agents.md), use
`openai-agents`, `langgraph`, or `http` instead of `google-adk`.

Check the command shown by `agc trust` before approving it. Your application
runs with your permissions. Only intercepted tool calls are simulated.

```sh
agc trust --target local
agc eval --target local --runs 5 --run-id original
```

Now change your prompt or model. Keep the tests the same and compare the
new run with the original.

```sh
agc eval --target local --runs 5 --run-id candidate
agc compare candidate --baseline original
```

[Getting started](docs/getting-started.md) · [Project setup](docs/projects.md) · [LangGraph example](docs/parcel-desk.md) · [CLI reference](docs/reference.md) · [Share evidence](docs/carousel.md)

[Changelog](CHANGELOG.md) · [Contributing](CONTRIBUTING.md) · [Code of Conduct](CODE_OF_CONDUCT.md) · [Security](SECURITY.md) · [MIT license](LICENSE)
