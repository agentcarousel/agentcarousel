# AgentCarousel

AgentCarousel tests your AI agent. Give it a question and the answer you expect. Run the test again after you change your code, prompt or model to see what broke.

## Try it in two minutes

Meet Pizza Bot. Each pizza has **8 slices**. If you need **9 slices**, will the bot order a second pizza?

You’ll test a tiny Python program that does the math. You don’t need an AI account, an API key or a model.

### 1. Install AgentCarousel

On a Mac or Linux computer with Git and Python 3, open Terminal and paste these lines. `agc` is short for AgentCarousel.

```sh
curl -fsSL https://github.com/agentcarousel/agentcarousel/releases/latest/download/install.sh | sh
export PATH="$HOME/.local/bin:$PATH"
agc --version
```

See a version number? You’re ready. [Windows and other install options](docs/getting-started.md#install-another-way)

### 2. Test Pizza Bot

Paste these lines into the same terminal.

```sh
git clone --depth 1 https://github.com/agentcarousel/agentcarousel.git
cd agentcarousel/examples/pizza
agc eval . --execution-mode live --agent-cmd "python3 bot.py"
```

Look for **2 / 2 passed**. AgentCarousel asked the bot two questions and checked both answers.

| Slices needed | Expected answer |
|---|---|
| 8 | Order 1 pizza. |
| 9 | Order 2 pizzas. |

**[Now break the bot with one edit and watch the test catch it.](docs/getting-started.md#break-the-bot)**

## Test your own agent

Replace Pizza Bot with your app and write questions your users actually ask. Running the same tasks several times helps you spot answers that change between runs. We call this **carouseling**.

[Connect your agent](docs/agent-adapter.md) · [Write tests](docs/fixture-format.md) · [Compare runs](docs/reference.md#agc-compare) · [Share evidence](docs/carousel.md) · [CLI reference](docs/reference.md)

[Releases](https://github.com/agentcarousel/agentcarousel/releases) · [Changelog](CHANGELOG.md) · [Contributing](CONTRIBUTING.md) · [Code of Conduct](CODE_OF_CONDUCT.md) · [Security](SECURITY.md) · [MIT license](LICENSE)
