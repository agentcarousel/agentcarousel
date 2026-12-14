# AgentCarousel

AgentCarousel™ gives developers a CLI for testing AI agent behavior in CI with repeatable fixtures, optional LLM-as-a-judge scoring, and evidence bundles anyone can verify offline.

[![CI](https://github.com/agentcarousel/agentcarousel/actions/workflows/agentcarousel.yml/badge.svg?branch=main)](https://github.com/agentcarousel/agentcarousel/actions/workflows/agentcarousel.yml)
[![Release](https://img.shields.io/github/v/release/agentcarousel/agentcarousel)](https://github.com/agentcarousel/agentcarousel/releases/latest)
[![MIT license](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

[Quickstart](#quickstart) · [Why AgentCarousel](#why-agentcarousel) · [Documentation](#documentation)

## Quickstart

**Ambient Scribe in 10 seconds.** Watch AgentCarousel check scripted clinical notes for details like medication changes, allergy documentation, and alerts that need clinician review. The demo runs offline without an API key.

![Terminal recording of agc eval running the four Ambient Scribe smoke cases in mock mode. All four pass.](docs/assets/scribe.gif)

### Install the CLI

On macOS or Linux (x64 or ARM64), use a POSIX shell with `curl`, `tar`, and either `sha256sum` or `shasum`. The installer verifies the release archive against its published SHA-256 checksum. [Windows x64, Homebrew, and Cargo installation](docs/getting-started.md#other-installation-options)

```sh
curl -fsSL https://install.agentcarousel.com | AGENTCAROUSEL_INSTALL_DIR="$HOME/.local/bin" sh
export PATH="$HOME/.local/bin:$PATH"
agc --version
```

### Run the Scribe demo

Clone the repository and run the four [Ambient Scribe cases](fixtures/ambient-scribe/cases.yaml) tagged `smoke`. If you already have a checkout, run just the last command from the repository root.

```sh
git clone --depth 1 https://github.com/agentcarousel/agentcarousel.git
cd agentcarousel
agc eval fixtures/ambient-scribe --filter-tags smoke --execution-mode mock
```

**Expect four PASS lines.** The summary shows `4 / 13 passed` because the tag filter skips the other nine cases. Mock mode uses [scripted replies](mocks/ambient-scribe.json), so this run checks the evaluation rules without calling a live model.

To inspect the results, copy the `agc report show` command printed next to `Next`. You can also [export a verifiable evidence bundle](docs/getting-started.md).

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
