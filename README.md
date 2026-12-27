# AgentCarousel

AgentCarousel (`agc`) is a CLI for testing AI agents and skills. It repeats tasks to catch skipped tool calls and inconsistent answers that a single run can miss.

![Hello World in AgentCarousel 0.19.0](docs/hello-world.gif)

## Installation

- **Script** `curl -fsSL https://install.agentcarousel.com | sh`
- **Cargo** `cargo install agentcarousel`
- **Homebrew** `brew install agentcarousel/agentcarousel/agentcarousel`

This example needs 0.19.0. Until release, run `cargo install --locked --path crates/agentcarousel` from this checkout.

## Quick start — Hello World

Set `MODEL_ENDPOINT` to a supported local endpoint. Select a model during setup.

```sh
mkdir hello-world && cd hello-world
cat > SKILL.md <<'SKILL'
---
name: hello-world
description: Respond to requests to run Hello World.
---
When asked to run Hello World, reply with exactly "Hello, world!".
Do not call any tools.
SKILL

agc init --endpoint "$MODEL_ENDPOINT" --mode instructions
agc discover --endpoint "$MODEL_ENDPOINT"
```

Discovery exits with code 6 for review. In `.agc/runtime/suite.json`, keep the `Hello, world!` case and set `direct` to `false`.

```sh
agc review --endpoint "$MODEL_ENDPOINT"
agc carousel --endpoint "$MODEL_ENDPOINT" --runs 3
```

Each attempt should select `hello-world` and reply `Hello, world!`.
