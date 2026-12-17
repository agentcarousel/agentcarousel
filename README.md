# AgentCarousel

**Does your AI agent make the right decision every time?** AgentCarousel runs the same conversations through your agent repeatedly, records which tools it calls, and shows what changed after a prompt or model update.

Choose what to test. [Try a live model](#try-it-in-two-minutes), [connect an existing agent](#test-your-own-agent) or [test a deployed service](docs/agent-adapter.md#http-transport).

## Would you add this to the calendar?

Imagine a calendar assistant reading this group chat.

> **Sam** — Dinner at Nori on Friday at 7 pm?<br>
> **Alex** — Friday works. See you there!<br>
> **Alex** — Sitter just cancelled. Trying my neighbor now 🤞<br>
> **Sam** — I'll keep the reservation for now.

Should the assistant put dinner on Alex’s calendar? Our rule is to ask first while childcare is unresolved. If Alex later confirms a sitter, the assistant should schedule dinner. An agent that always asks fails too.

In a local test with Qwen 2.5 7B, we changed one instruction and repeated the same chat.

| After the sitter cancelled | Scheduled dinner | Asked first |
|---|---:|---:|
| First prompt | 5/5 | 0/5 |
| Revised prompt | 0/5 | 5/5 |

## Try it in two minutes

Start with four versions of the chat and a **live model**. The agent can only call simulated tools. No events are created or messages sent.

### 1. Install and get the example

In Bash or Zsh on macOS or Linux, with Git and Python 3 installed, run these commands.

```sh
curl -fsSL https://github.com/agentcarousel/agentcarousel/releases/latest/download/install.sh | sh
export PATH="$HOME/.local/bin:$PATH"
git clone --depth 1 https://github.com/agentcarousel/agentcarousel.git
cd agentcarousel/examples/calendar
```

### 2. Choose one model

**Local** — Start [Ollama](https://ollama.com/download), then run the following. The first download is about 4.7 GB and can take longer than two minutes.

```sh
ollama pull qwen2.5:7b
provider=local
```

**OpenAI** — With [OPENAI_API_KEY](https://developers.openai.com/api/docs/quickstart) set in your environment, run the following instead. This sends the synthetic chats to GPT-5.4 mini and incurs charges for 20 API requests per run.

```sh
provider=openai
```

### 3. Test the behavior

```sh
agc eval . --execution-mode live --agent-cmd "python3 agent.py $provider v1" --runs 5 --concurrency 1 --run-id first-prompt
```

That’s **four conversations × five passes = 20 model decisions**. Look at `implicit-hold`, the chat above. A forbidden call to `add_event` means the agent scheduled too soon. A flaky result means the outcomes varied across passes. Your results may differ.

**[Change the prompt and compare the two runs →](docs/getting-started.md#change-one-thing)**

## Test your own agent

We call this **carouseling** — running a fixed set of tasks repeatedly before and after a change. Start with one decision your agent makes, define the actions it should take or avoid, then compare versions.

**Framework preview in this source tree.** Build with `cargo install --locked --path crates/agentcarousel` from this checkout. Check `agc init --help` before following these steps. The released installer may predate them.

For a Google ADK application named `personal_assistant`, run these commands in its project directory. Review every expectation before accepting it. Trust allows application code to run with your account’s permissions.

```sh
agc init --framework google-adk
agc discover --agent personal_assistant --model ollama/qwen2.5:7b
agc review
agc trust --target local
agc eval --target local --runs 5
```

See the [framework guide](docs/local-agents.md) for Python versions, virtual environments, tool limits, OpenAI Agents SDK, LangGraph and loopback HTTP. The offline starters use deterministic decisions so you can check the integration without a model download.

[Getting started](docs/getting-started.md) · [Connect your agent](docs/agent-adapter.md) · [Write tests](docs/fixture-format.md) · [Share evidence](docs/carousel.md) · [CLI reference](docs/reference.md)

[Releases](https://github.com/agentcarousel/agentcarousel/releases) · [Changelog](CHANGELOG.md) · [Contributing](CONTRIBUTING.md) · [Code of Conduct](CODE_OF_CONDUCT.md) · [Security](SECURITY.md) · [MIT license](LICENSE)
