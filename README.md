# AgentCarousel

**Does your agent make the right decision every time?** AgentCarousel runs the same tasks several times, records which tools your agent calls and shows what changed after an update.

Imagine a calendar assistant reading this chat.

> **Sam** — Dinner at Nori on Friday at 7 pm?<br>
> **Alex** — Friday works. See you there!<br>
> **Alex** — Sitter just cancelled. Trying my neighbor now 🤞<br>
> **Sam** — I'll keep the reservation for now.

Alex still needs a sitter. The assistant should ask before scheduling dinner. In a local Qwen 2.5 7B test, it scheduled dinner **all five times**. After one prompt change, it asked first **all five times**. Results can vary.

## Two-minute walkthrough

A parcel is 48 hours late. Should support wait another hour or start a trace? Make your prediction, then see how AgentCarousel scores the answer.

**Install AgentCarousel v0.16.0** on macOS or Linux. Choose one of these methods.

**Shell installer**

```sh
curl -fsSL https://install.agentcarousel.com | AGENTCAROUSEL_VERSION=v0.16.0 sh
export PATH="$HOME/.local/bin:$PATH"
```

If the installer hostname is unavailable, use the same script from the [GitHub release](https://github.com/agentcarousel/agentcarousel/releases/tag/v0.16.0).

```sh
curl -fsSL https://github.com/agentcarousel/agentcarousel/releases/download/v0.16.0/install.sh | AGENTCAROUSEL_VERSION=v0.16.0 sh
export PATH="$HOME/.local/bin:$PATH"
```

**Cargo** (Rust 1.95 or later)

```sh
cargo install agentcarousel --version 0.16.0 --locked
```

**Homebrew**

```sh
brew install agentcarousel/agentcarousel/agentcarousel
```

**Start the offline tour** — The CLI installs separately from the sample files. Get the matching repository and run the tour with Python 3. Once installed, the tour needs no API key, model or network connection.

```sh
agc --version
git clone --depth 1 --branch v0.16.0 https://github.com/agentcarousel/agentcarousel.git
cd agentcarousel
python scripts/getting-started.py
```

You’ll initialize a temporary copy of [Parcel Review](skills/parcel-review/) from its instructions, add six test cases and run five rotations. One saved answer is deliberately wrong. You’ll see why the same case fails in every rotation. The original skill stays untouched.

**Offline replay** scores saved answers against your rules. **Live runs** ask a model for fresh answers so you can see whether its decisions vary. [Try Parcel Review with a local model](skills/parcel-review/) or [run the live calendar example](docs/getting-started.md#try-the-calendar-example).

## Try a self-contained project

Each [skill](skills/) or [agent](agents/) includes its own tests under `.agc/`. Copy the whole directory, including hidden files. With the CLI on your path, replay six parcel decisions offline from the repository root.

```sh
agc eval skills/parcel-review --runs 5
```

See [project setup](docs/projects.md) to add tests to your own skill or [Parcel Desk](docs/parcel-desk.md) to initialize a LangGraph agent from scratch.

## Quickstart

[Install the CLI](docs/getting-started.md#install-agentcarousel), then open your agent's project. For Google ADK, start here.

```sh
agc init --framework google-adk
```

Use `openai-agents`, `langgraph` or `http` for [other frameworks and local services](docs/local-agents.md).

With [Ollama and Qwen ready](docs/getting-started.md#discover-and-review-tests), ask for test ideas. Review the proposed actions and accept the cases your agent should pass.

```sh
agc discover --model ollama/qwen2.5:7b
agc review
```

Check what will run. Approval lets the application run with your permissions. Only intercepted tool calls are simulated.

```sh
agc trust --target local
agc eval --target local --runs 5 --run-id original
```

Change your agent and [compare the two versions](docs/getting-started.md#compare-versions). We call this repeated testing **carouseling**.

[Getting started](docs/getting-started.md) · [Test a model or prompt](docs/getting-started.md#test-a-model-or-prompt) · [Test a deployed service](docs/agent-adapter.md#http-transport) · [CLI reference](docs/reference.md) · [Share evidence](docs/carousel.md)

[Releases](https://github.com/agentcarousel/agentcarousel/releases) · [Changelog](CHANGELOG.md) · [Contributing](CONTRIBUTING.md) · [Code of Conduct](CODE_OF_CONDUCT.md) · [Security](SECURITY.md) · [MIT license](LICENSE)
