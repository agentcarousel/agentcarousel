# Agent adapter protocol (`agc-agent/1`)

By default `agc eval --execution-mode live` sends a case's messages and the skill's `prompt.md` to a model API and scores the reply. That tests a prompt on a model. The agent adapter tests the agent itself: agc starts your agent as a subprocess, sends it the case, and records the tool calls it actually makes.

Tool calls captured this way are `observed` in the run trace and in `evidence.json`. `expected.tool_sequence` is then checked against what the agent did, not against the fixture's own expectation, and the evidence carries no `tool_calls_not_observed` limitation.

## Running it

```bash
agc eval fixtures/my-agent/ --execution-mode live --agent-cmd "python agent.py"
```

- `--agent-cmd` takes a shell-quoted string. It is the only way to name the agent: no config file, fixture or bundle can, so agc only ever runs a command you typed. To avoid retyping it, put the command in a Makefile or script.
- The adapter runs only with `--execution-mode live`. Using `--agent-cmd` with mock or batch mode is an error.
- `--measure-discrimination` can't be used with an adapter, because it works by changing the system prompt.
- agc answers every tool call from the mocks directory (`mocks/*.json`, matched on tool name and `args_match`). No real tool runs, so it is safe for CI and for destructive tools. The evidence records this with an `x-tool_results_mocked` limitation.
- When no mock matches a call, agc returns an error `tool_result` to the agent and the case continues. An agent that calls the wrong tool or passes the wrong arguments should get a chance to recover. With `agentcarousel_MOCK_STRICT=1`, a miss fails the case as an error instead.

A suite from someone else isn't automatically safe to run. A case's `process` evaluator (`evaluator_config.process_cmd`) runs an executable shipped with the suite, so review suites before you run them.

## Process model

- agc starts one process per case, in the current directory.
- The agent gets your environment as-is, plus the case's `env_overrides`, plus:
  - `AGC_AGENT_PROTOCOL=agc-agent/1`
  - `AGC_CASE_ID=<case id>`
- stdin and stdout carry protocol messages: one JSON object per line, UTF-8. **Don't write anything else to stdout.** A line that isn't JSON fails the case. Use stderr for logs.
- agc keeps the last 4 KB of stderr and adds it, with secrets scrubbed, to the case error when the case fails.
- After `final`, agc closes stdin and waits up to 5 seconds for the process to exit with status 0. A non-zero exit fails the case.
- If the case timeout expires (`--timeout`, or the case's `timeout_secs`), agc kills the agent and records the case as `timed_out`. On Linux and macOS the agent runs in its own process group, and agc kills the whole group at the end of every case, so processes the agent started (such as the `python` under `sh -c`) don't outlive it. On Windows only the agent process itself is killed.
- A case may make at most 256 tool calls, and a single stdout line may be at most 16 MiB. Going over either limit fails the case.

## Messages

Every message has a `type`.

- Types starting with `x-` are extensions. agc ignores them, so an agent can use them for its own logging.
- Any other unknown type is an error.
- Unknown fields are ignored on both sides, so later minor additions don't break older agents.

### agc → agent

**`start`** is always the first line.

```json
{"type": "start", "protocol": "agc-agent/1",
 "case": {"id": "my-agent/refund-request",
          "messages": [{"role": "user", "content": "I want a refund for order 1182."}],
          "context": {"locale": "en-GB"}}}
```

- `case.messages` are the fixture's `input.messages`, unchanged. A `role: system` message in the fixture is passed through.
- `prompt.md` is **not** sent: the agent brings its own prompt.
- `case.context` is the fixture's `input.context`, if any.

**`tool_result`** answers a `tool_call`.

```json
{"type": "tool_result", "id": "call-1", "result": {"status": "shipped"}}
{"type": "tool_result", "id": "call-2", "error": "no mock matched for tool 'lookup_order' with args {...}"}
```

### agent → agc

**`hello`** is optional, but if the agent sends it, it must come first.

```json
{"type": "hello", "protocol": "agc-agent/1",
 "model": {"provider": "anthropic", "name": "claude-sonnet-5-5", "snapshot": "claude-sonnet-5-5-20261001"}}
```

- `protocol` must be `agc-agent/1`.
- `model` names the model under test. Evidence for live runs must identify it (spec §1.3).
  - If the agent sends no model, the evidence records `unknown`.
  - Either way the evidence carries an `x-model_reported_by_agent` limitation, because agc relies on the agent's word here.

**`tool_call`**: the agent is calling a tool. Wait for agc's `tool_result` with the same `id` before continuing.

```json
{"type": "tool_call", "id": "call-1", "name": "lookup_order", "args": {"order_id": "1182"}}
```

`id` is chosen by the agent and must be unique within the case. A repeated id fails the case.

**`final`** carries the agent's answer and ends the case.

```json
{"type": "final", "output": "Order 1182 has shipped, so ...",
 "usage": {"input_tokens": 1830, "output_tokens": 212}}
```

- `output` is what agc scores: output assertions, rubric `auto_check`s, and the judge.
- `usage` is optional. When present it feeds token counts and cost estimates.

**`error`**: the agent gave up. The case is recorded as an error with this message.

```json
{"type": "error", "message": "upstream API returned 503"}
```

## Minimal agent (Python)

```python
import json, sys

def send(msg):
    sys.stdout.write(json.dumps(msg) + "\n")
    sys.stdout.flush()

start = json.loads(sys.stdin.readline())
send({"type": "hello", "protocol": "agc-agent/1",
      "model": {"provider": "anthropic", "name": "claude-sonnet-5-5"}})

question = start["case"]["messages"][-1]["content"]
send({"type": "tool_call", "id": "1", "name": "lookup_order", "args": {"order_id": "1182"}})
reply = json.loads(sys.stdin.readline())          # agc answers from mocks/
status = (reply.get("result") or {}).get("status", "unknown")

send({"type": "final", "output": f"Order 1182 is {status}."})
```

In a real agent, wrap your framework's tool dispatcher. Emit a `tool_call` where the framework would call the tool, and use agc's `tool_result` as the tool's return value.

## What ends up in evidence

- `execution.mode` is `live`.
- `subject.configuration.model` is the model from `hello`.
- `subject.configuration.x-agent_adapter` records `protocol`, `command`, and a SHA-256 digest of every command argument that names a file (for example `agent.py`). Two runs of different agent code therefore don't look like the same configuration.
  - Secrets in the command are scrubbed.
  - So that evidence doesn't reveal your home directory, absolute paths under the working directory become relative, and paths outside it keep only the file name (`.../agent`).
  - Code that the entry file imports isn't covered by the digest. Pin it with `source_revision`, the git SHA, which is recorded automatically in a git checkout.
- `subject.configuration.system_prompt` is left out, because agc didn't send `prompt.md`, and `disclosure.system_prompt` is `not_applicable`.
- `cases[].trace_sources.tool_calls` is `observed` for cases where the agent made tool calls, and `none` for cases where it made none.

## Not in version 1

- Letting the agent run its real tools and report the results.
- An HTTP transport.
- Sending tool schemas in `start`. The agent already knows its own tools.
- Scoping mocks to a single case. Mocks are matched on tool name and arguments only.
