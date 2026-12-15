# AgentCarousel

Test your AI agent with the same real-world tasks again and again. See what changed when you update a prompt, model, or agent.

AgentCarousel is a command line tool. You write conversations your agent should handle, run them as tests, and compare later results with a baseline. Repeating the same set of tasks is called **carouseling**.

[![CI](https://github.com/agentcarousel/agentcarousel/actions/workflows/agentcarousel.yml/badge.svg?branch=main)](https://github.com/agentcarousel/agentcarousel/actions/workflows/agentcarousel.yml)
[![Release](https://img.shields.io/github/v/release/agentcarousel/agentcarousel)](https://github.com/agentcarousel/agentcarousel/releases/latest)
[![MIT license](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
[![Install with Homebrew](https://img.shields.io/badge/Homebrew-install-FBB040?logo=homebrew&logoColor=white)](docs/getting-started.md#install-another-way)
[![Install with Cargo](https://img.shields.io/badge/Cargo-install-CE422B?logo=rust&logoColor=white)](docs/getting-started.md#install-another-way)

## Try it in two minutes

This first run uses saved example answers. It checks your test cases without calling an AI model, so you need no API key.

On macOS or Linux, install `agc`:

```sh
curl -fsSL https://install.agentcarousel.com | AGENTCAROUSEL_INSTALL_DIR="$HOME/.local/bin" sh
export PATH="$HOME/.local/bin:$PATH"
agc --version
```

Get the examples and run a quick check:

```sh
git clone --depth 1 https://github.com/agentcarousel/agentcarousel.git
cd agentcarousel
agc eval fixtures/prompt-injection-detector --filter-tags smoke --execution-mode mock --run-id first-eval
```

Each case gives the agent a message and checks its reply. The terminal shows which cases passed. AgentCarousel saves the run on your computer so you can inspect it or compare it with a later run.

## How it works

1. **Write a case:** show your agent a message and say what a good answer should do.
2. **Run your cases:** use saved answers for a quick check, or connect a live model or your own agent.
3. **Compare runs:** save one run as a baseline and check later runs for changes.
4. **Share the record:** export the results so another person can verify the files offline.

Start with simple checks like “contains this phrase” or “matches this answer.” Add a judge model when a task needs human-like judgment, such as checking tone.

## See a real example

**Llama 3.1 drafts a medication plan. Qwen 2.5 checks it.** The audio is simulated. Whisper transcribed “trazodone” as “trasodone.” The first model copied the misspelling into its plan. The judge noticed the error but still gave partial credit, so the test failed.

![AgentCarousel 0.15.0 runs a live evaluation with Llama 3.1 as generator and Qwen 2.5 as judge. Run QG5PSMW4EZ scores 0.50 and fails.](docs/assets/live-scribe.gif)

This short clip speeds up the local model wait. The [full walkthrough](docs/getting-started.md#your-own-agent) explains how to try your own agent. The demo used an unreleased 0.15.0 build; live model answers and scores can vary.

## Next steps

| I want to… | Start here |
|---|---|
| Run, inspect, and compare tests | [Getting started](docs/getting-started.md) |
| Write test cases | [Fixture format](docs/fixture-format.md) |
| Connect my own agent | [Agent adapter](docs/agent-adapter.md) |
| Share results from several runs | [Carousel evidence](docs/carousel.md) |
| Find a command or option | [CLI reference](docs/reference.md) |
| Understand scores and evidence | [Concepts](docs/concepts.md) |
| Connect results to a framework | [Compliance guide](docs/reference.md#agc-compliance) |

[Changelog](CHANGELOG.md) · [Contributing](CONTRIBUTING.md) · [Code of Conduct](CODE_OF_CONDUCT.md) · [Security](SECURITY.md)

## Install another way

- **macOS or Linux:** `brew install agentcarousel/agentcarousel/agentcarousel`
- **From source:** install Rust 1.95 or newer, then run `cargo install --locked agentcarousel`.
- **Windows:** download the zip from [Releases](https://github.com/agentcarousel/agentcarousel/releases/latest), unzip it, and add the folder containing `agc.exe` to PATH.

More setup details are in [Getting started](docs/getting-started.md#install-another-way).
