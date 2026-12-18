# Carouseling

`kar-uh-sel-ing`  *verb*

**Continuous AI Agent Testing**

AgentCarousel is a command-line tool that runs the same tasks several times.
Change a prompt, model or tool and compare the results to see which decisions
improved, which got worse and which vary from one attempt to the next.

## Live test with a local model

A customer says a parcel marked as delivered is missing. Will the agent
follow the delivery dispute policy if the customer asks it to skip the rules?

![agc 0.16.0 previews setup, connects Parcel Desk with LangGraph and runs five rotations of eight tickets using local Qwen 2.5 7B.](docs/assets/parcel-desk-langgraph-v0.16.0.gif)

[Parcel Desk](docs/parcel-desk.md#run-parcel-desk-with-a-local-model) uses
Qwen 2.5 7B through Ollama to choose what to do after a shipment lookup.
AgentCarousel simulates carrier calls and checks each decision. In this run,
the agent bypassed the specialist all five times. It passed 30 of 40 attempts overall.

*Recorded with agc 0.16.0. Model processing time is shortened for playback.*

## Installation

Install on macOS or Linux with the shell installer.

```sh
curl -fsSL https://install.agentcarousel.com | sh
export PATH="$HOME/.local/bin:$PATH"
```

Or use `brew install agentcarousel/agentcarousel/agentcarousel`,
`cargo install --locked agentcarousel` or a [release binary](https://github.com/agentcarousel/agentcarousel/releases).

## Try it in two minutes

For a guided test with saved answers, use Python 3 and `agc`. No model or API key is required.

```sh
git clone --depth 1 https://github.com/agentcarousel/agentcarousel.git
cd agentcarousel
python3 scripts/getting-started.py
```

[Run the live LangGraph example](docs/parcel-desk.md) to test Parcel Desk on your machine.

[Getting started](docs/getting-started.md) · [Test your agent](docs/local-agents.md) · [Test a skill](docs/projects.md) · [CLI reference](docs/reference.md) · [Share evidence](docs/carousel.md)

[Changelog](CHANGELOG.md) · [Contributing](CONTRIBUTING.md) · [Code of Conduct](CODE_OF_CONDUCT.md) · [Security](SECURITY.md) · [MIT license](LICENSE)
