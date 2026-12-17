# AgentCarousel

Test your AI agent with the same real-world tasks again and again. See what changed when you update a prompt, model, or agent.

AgentCarousel is a command line tool. You write conversations your agent should handle, run them as tests, and compare later results with a baseline. Repeating the same set of tasks is called **carouseling**.

[![CI](https://github.com/agentcarousel/agentcarousel/actions/workflows/agentcarousel.yml/badge.svg?branch=main)](https://github.com/agentcarousel/agentcarousel/actions/workflows/agentcarousel.yml)
[![Release](https://img.shields.io/github/v/release/agentcarousel/agentcarousel)](https://github.com/agentcarousel/agentcarousel/releases/latest)
[![MIT license](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
[![Install with Homebrew](https://img.shields.io/badge/Homebrew-install-FBB040?logo=homebrew&logoColor=white)](docs/getting-started.md#install-another-way)
[![Install with Cargo](https://img.shields.io/badge/Cargo-install-CE422B?logo=rust&logoColor=white)](docs/getting-started.md#install-another-way)

## Try it in two minutes

[Listen to the simulated Scribe visit](https://agentcarousel.com/scribe-demo).
The clinician says **trazodone**. One note says **trasodone**. Run a Python
adapter that returns the published excerpt and see which check catches it.
You need Python 3 and Git. No model or API key is required.

On macOS or Linux, download and review the installer, then run these commands.

```sh
curl -fsSL https://github.com/agentcarousel/agentcarousel/releases/download/v0.15.1/install.sh -o install-agc.sh
AGENTCAROUSEL_VERSION=v0.15.1 AGENTCAROUSEL_INSTALL_DIR="$HOME/.local/bin" sh install-agc.sh
export PATH="$HOME/.local/bin:$PATH"
agc --version
git clone --depth 1 https://github.com/agentcarousel/agentcarousel.git
cd agentcarousel
agc eval examples/scribe --execution-mode live --agent-cmd "python3 examples/scribe/adapter.py failing"
```

Expect one failure and exit 1. Change `failing` to `passing` to see all four
checks pass. Live mode starts the adapter. This adapter reads saved text.
[Get started](docs/getting-started.md) to compare the runs, connect your
agent and verify evidence, or [try local inference](docs/scribe-local.md).

For fixture development, replay mocks directly without starting Python.

```sh
agc eval fixtures/prompt-injection-detector --filter-tags smoke --execution-mode mock
```

## How it works

1. **Write a case:** show your agent a message and say what a good answer should do.
2. **Run your cases:** use saved answers for a quick check, or connect a live model or your own agent.
3. **Compare runs:** save one run as a baseline and check later runs for changes.
4. **Share the record:** export the results so another person can verify the files offline.

Start with simple checks like “contains this phrase” or “matches this answer.” Add a judge model when a task needs human-like judgment, such as checking tone.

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
