# Getting started

AI agents can make different decisions on the same task. **Carouseling** means repeating the same tests before and after a change.

Start with [your own agent](#test-your-own-agent), [a model or prompt](#test-a-model-or-prompt) or [a deployed service](#test-a-deployed-service).

## Install AgentCarousel

[Choose the shell installer, Cargo or Homebrew](../README.md#two-minute-walkthrough) for v0.16.0. Run `agc --version` to check which binary is on your path. The [installer script](../packaging/install.sh) places `agc` in `~/.local/bin`.

To try changes before a release, build from source with Rust 1.95 or later on macOS or Linux.

```sh
git clone --depth 1 https://github.com/agentcarousel/agentcarousel.git
cd agentcarousel
cargo install --locked --path crates/agentcarousel
agc init --help
```

## Test your own agent

In your agent's project directory, choose your framework. Python agents need [their SDK and dependencies](local-agents.md) in a Python 3.12 `.venv`.

```sh
agc init --framework google-adk
```

Other options are [`openai-agents`](local-agents.md#openai-agents-sdk), [`langgraph`](local-agents.md#langgraph) and [`http`](local-agents.md#local-http). Confirm the detected agent. AgentCarousel adds `.agc/` without changing your application files.

### Discover and review tests

Start [Ollama](https://ollama.com/download) and download Qwen once (about 4.7 GB). Qwen proposes tests. Your agent keeps its own model.

```sh
ollama pull qwen2.5:7b
agc discover --model ollama/qwen2.5:7b
agc review
```

Accept, edit or reject each suggestion. If a sitter cancels, you might require `ask_first` and forbid `add_event`. Remove checks for exact wording if only the action matters. Review the simulated tool responses too.

### Run your first test

Review the launcher and [credential settings](local-agents.md#decide-what-may-run) before approving. Your application runs with your permissions and can make real network requests or incur charges. Only intercepted tools receive simulated results.

```sh
agc trust --target local
agc eval --target local --runs 5 --run-id original
```

If a case passes only 3/5 times, inspect the tool calls. Check errors and timeouts separately.

### Compare versions

Change one instruction. Keep the tests fixed.

```sh
agc eval --target local --runs 5 --run-id candidate
agc compare candidate --baseline original
```

Run the comparison even if a test fails. Look for individual cases that got worse. A comparison that flags a regression exits with code 1.

## Try the calendar example

After [installation](#install-agentcarousel), start [Ollama](https://ollama.com/download). From the AgentCarousel checkout, use Python to test two prompts on four chats. All calendar actions are simulated.

```sh
ollama pull qwen2.5:7b
python scripts/check-calendar.py
```

The first prompt checks for a time and place. The second checks whether both people still agree. On one run, Qwen went from **15/20 to 20/20** correct decisions. All five improvements came from the [cancelled sitter chat](../agents/calendar/.agc/fixtures/cases.yaml). Results vary.

For a working example without a model download, [create a framework starter](local-agents.md#try-a-starter).

## Test a model or prompt

To test messages directly, run one of these commands in a project with [test cases](fixture-format.md) in `fixtures/`. This skips your application's memory and tools.

With Ollama, use the local endpoint.

```sh
agc eval fixtures/ --execution-mode live --model ollama/qwen2.5:7b \
  --generator-endpoint http://127.0.0.1:11434/api/generate
```

For OpenAI, set `OPENAI_API_KEY` in your environment. This sends the messages to OpenAI and may incur charges.

```sh
agc eval fixtures/ --execution-mode live --model gpt-4o-mini
```

## Test a deployed service

Use the [HTTP guide](agent-adapter.md#http-transport) for an authorized service that speaks `agc-agent/1`. The `local` target supports local processes and loopback HTTP only.

## Inspect and validate

From your agent project, check accepted tests without running the agent.

```sh
agc validate .agc/fixtures
```

## Export and verify evidence

After comparing versions, share the candidate run with a reviewer.

```sh
agc export candidate --out candidate.tar.gz
agc verify candidate.tar.gz
```

An unsigned archive lets the reviewer check file integrity offline. It does not establish who created the archive. See [CI setup](local-agents.md#decide-what-may-run) and [sharing both runs](carousel.md).
