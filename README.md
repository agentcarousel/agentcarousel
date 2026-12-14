# AgentCarousel

AgentCarousel™ gives developers a CLI for testing AI agent behavior in CI with repeatable fixtures, optional LLM-as-a-judge scoring, and evidence bundles anyone can verify offline.

[![CI](https://github.com/agentcarousel/agentcarousel/actions/workflows/agentcarousel.yml/badge.svg?branch=main)](https://github.com/agentcarousel/agentcarousel/actions/workflows/agentcarousel.yml)
[![Release](https://img.shields.io/github/v/release/agentcarousel/agentcarousel)](https://github.com/agentcarousel/agentcarousel/releases/latest)
[![MIT license](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

[Live Scribe demo](#live-scribe-demo) · [Quickstart](#quickstart) · [Why AgentCarousel](#why-agentcarousel) · [Documentation](#documentation)

## Live Scribe demo

Whisper Base transcribed “trazodone” as “trasodone” in a [simulated visit](https://6b204b6cbee79a4dabb4c8f3--agentcarousel-www.netlify.app/scribe-demo#medication-check). Llama 3.1 carried the misspelling into the draft note. AgentCarousel flagged the medication name even though the dose, timing, and instruction to continue all passed.

This 10-second recording shows the [AgentCarousel 0.15.0 prerelease](https://github.com/agentcarousel/agentcarousel/commit/b0a7313ad03858e0f3a46808b60864f75431bc87) running locally. Whisper Base processed the full 74-second visit and Llama 3.1 drafted the note through Ollama. The clip shortens the wait for inference and shows the original CLI output from the 152.6-second run.

![agc --version prints 0.15.0. A live agc eval reports one failed case with medication_name set to false in run SQSBQ2DJGV.](docs/assets/live-scribe.gif)

The demo uses a separate suite and [agent adapter](docs/agent-adapter.md). Try the bundled example below without installing any models.

## Quickstart

Run a shipped fixture against scripted replies and see your first result in under two minutes. The commands use a POSIX shell on macOS or Linux (x64 or ARM64), with `curl`, `tar`, and either `sha256sum` or `shasum`. Internet access and Git are needed for installation and the example checkout. This smoke run works without API keys or a Rust toolchain. [Windows x64, Homebrew, and Cargo installation](docs/getting-started.md#other-installation-options)

```sh
curl -fsSL https://install.agentcarousel.com | AGENTCAROUSEL_INSTALL_DIR="$HOME/.local/bin" sh
export PATH="$HOME/.local/bin:$PATH"
agc --version
```

The installer verifies the release archive against its published SHA-256 checksum. Run a tagged smoke subset from the example suite:

```sh
git clone --depth 1 https://github.com/agentcarousel/agentcarousel.git
cd agentcarousel
agc eval fixtures/prompt-injection-detector --filter-tags smoke --execution-mode mock --run-id first-eval
```

Mock generation uses the fixture's scripted replies. In the terminal summary, look for one passed case; in JSON output, look for `"status": "passed"`. The run is saved to local SQLite history; [inspect it or export a verifiable evidence bundle](docs/getting-started.md).

## Why AgentCarousel

Use scripted replies for fast, repeatable checks of your fixtures and assertions on pull requests. Use the same cases with a live model or your own agent to measure actual behavior. Save runs in local SQLite history, compare them with a baseline in CI, and export SHA-256 manifests that recipients can verify offline. agc is moving to post-quantum (ML-DSA) signatures; until then a minisign (Ed25519) signature counts as an integrity check only ([advisory](https://agentcarousel.com/security/ed25519-retirement)).

## Documentation

| Goal | Guide |
|---|---|
| Validate, compare, and export your first run | [Getting started](docs/getting-started.md) |
| Understand execution modes, scoring, history, and evidence | [Concepts](docs/concepts.md) |
| Write cases and describe what a suite covers | [Fixture format](docs/fixture-format.md) · [Scope profiles](docs/scope-profile.md) |
| Evaluate your own agent and capture its tool calls | [Agent adapter](docs/agent-adapter.md) |
| Look up commands, flags, defaults, and credentials | [CLI reference](docs/reference.md) |
| Map tagged cases to control evidence and generate OSCAL reports | [Compliance reference](docs/reference.md#agc-compliance) · [AIUC-1 crosswalk](docs/frameworks/aiuc-1.md) · [Versioned crosswalk reports](docs/frameworks/crosswalk-reports.md) |
| Interpret scores and evidence | [Methodology](METHODOLOGY.md) · [AgentCarousel Specification](https://github.com/agentcarousel/assurance-spec) |

[Changelog](CHANGELOG.md) · [Contributing](CONTRIBUTING.md) · [Maintainer releases](docs/releasing.md) · [Code of Conduct](CODE_OF_CONDUCT.md) · [Security](SECURITY.md)
