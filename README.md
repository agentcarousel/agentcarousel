# AgentCarousel

**Can I trust my AI agent to do what it's supposed to do, every time?**

AgentCarousel (`agc`) is a CLI for testing AI agents and skills.

![Hello World in AgentCarousel 0.19.0](docs/hello-world.gif)

## Installation

```sh
curl -fsSL https://install.agentcarousel.com | sh                   # Installer Script

cargo install agentcarousel                   # Cargo

`brew install agentcarousel/agentcarousel/agentcarousel                   # Homebrew
```

## Quick start

Set `MODEL_ENDPOINT` to your model API endpoint. Choose a model during `agc init` or pass `--model "$MODEL"`. Select **instructions** mode.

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
```

```sh
agc init --endpoint "$MODEL_ENDPOINT"                   # Project setup
agc discover --endpoint "$MODEL_ENDPOINT"                   # Turn prompts into tests
agc review --endpoint "$MODEL_ENDPOINT"                   # Check and approve tests
agc carousel --endpoint "$MODEL_ENDPOINT" --runs 3                   # Run and repeat tests, measure consistency
```

Each attempt should reply `Hello, world!`.
