# Carouseling

`kar-uh-sel-ing`  *verb*

**Continuous AI Agent Testing**

AgentCarousel is a command-line tool that runs the same tasks several times.
Change a prompt, model or tool and compare the results to see which decisions
improved, which got worse and which vary from one attempt to the next.

## Live test with a local model

A couple agrees to dinner. Then the sitter cancels. Should the calendar agent
schedule dinner or ask for confirmation?

![agc 0.16.0 tests a calendar agent with local Qwen 2.5 7B across four conversations and five attempts each.](docs/assets/calendar-live-v0.16.0.gif)

In this [calendar test](agents/calendar/), **Qwen 2.5 7B tried to schedule dinner
all five times** after the cancellation. The other three conversations passed
every time. The model ran locally through Ollama. Calendar actions were simulated.

*Recorded with agc 0.16.0. Playback is sped up during inference.*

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

[Run the live calendar test](docs/getting-started.md#try-the-calendar-example) to compare two prompts on your machine.

[Getting started](docs/getting-started.md) · [Test your agent](docs/local-agents.md) · [Test a skill](docs/projects.md) · [CLI reference](docs/reference.md) · [Share evidence](docs/carousel.md)

[Changelog](CHANGELOG.md) · [Contributing](CONTRIBUTING.md) · [Code of Conduct](CODE_OF_CONDUCT.md) · [Security](SECURITY.md) · [MIT license](LICENSE)
