# Agent adapter protocol (`agc-agent/1`)

For Google ADK, OpenAI Agents SDK, LangGraph or local HTTP, [start with your framework](local-agents.md). This reference describes the messages exchanged with custom programs and services.

AgentCarousel marks calls it receives as `observed` in the trace and `evidence.json`. It checks those calls against `expected.tool_sequence`. A call to a [forbidden tool](fixture-format.md#forbidden_tools) causes a critical failure.

## Running it

For a local project, follow [Getting Started](getting-started.md#test-your-own-agent) to select a framework, review tests and approve execution. For a deployed service, see [HTTP transport](#http-transport). For the [Calendar example](../agents/calendar/), start Ollama with `qwen2.5:7b` available. From `agents/calendar/`, specify the command that speaks the protocol.

```sh
agc eval --execution-mode live --agent-cmd "python3 agent.py local v1" --runs 5
```

- agc answers intercepted calls from `.agc/mocks/` for local targets. Explicit transports use the mocks directory (`mocks/*.json` by default; choose another with `--mock-dir` or `runner.mock_dir`), matched on tool name and `args_match` ([mock files](fixture-format.md#mock-files)). A stub can answer with a result or, with `error`, a tool error. agc supplies mock results through the protocol. Run a trusted adapter that routes its tool calls through that protocol. The evidence records this with an `x-tool_results_mocked` limitation.
- When no mock matches a call, agc returns an error `tool_result` to the agent and the case continues. An agent that calls the wrong tool or passes the wrong arguments should get a chance to recover. With `agentcarousel_MOCK_STRICT=1`, a miss fails the case as an error instead. A miss on a tool the case lists in `forbidden_tools` is the exception: the agent still gets the error and the case continues, so it fails as a forbidden-tool call rather than as a missing mock.

A suite from someone else isn't automatically safe to run. A case's `process` evaluator (`evaluator_config.process_cmd`) runs an executable shipped with the suite, so review suites before you run them.

## Subprocess transport

- agc starts a fresh process for each attempt. The working directory is the selected project root or, for explicit fixture paths, the directory where you invoke agc.
- A custom subprocess inherits your environment and the case's `env_overrides`. Built-in Python integrations pass only approved credentials. Both receive these protocol variables.
  - `AGC_AGENT_PROTOCOL=agc-agent/1`
  - `AGC_CASE_ID=<case id>`
- stdin and stdout carry protocol messages: one JSON object per line, UTF-8. **Don't write anything else to stdout.** A line that isn't JSON fails the case. Use stderr for logs.
- agc keeps the last 4 KB of stderr and adds it, with secrets scrubbed, to the case error when the case fails.
- After `final`, agc closes stdin and waits up to 5 seconds for the process to exit with status 0. A non-zero exit fails the case.
- If the case timeout expires (`--timeout`, or the case's `timeout_secs`), agc kills the agent and records the case as `timed_out`. On Linux and macOS the agent runs in its own process group, and agc kills the whole group at the end of every case, so processes the agent started (such as the `python` under `sh -c`) don't outlive it. On Windows only the agent process itself is killed.
- A case may make at most 256 tool calls, and a single stdout line may be at most 16 MiB. Going over either limit fails the case.

## HTTP transport

Put the bearer token in the runner environment through your secret manager or CI secret configuration. Pass the variable name to agc.

```bash
agc eval fixtures/my-agent/ --execution-mode live \
  --agent-url https://eval.example.com/agent \
  --agent-token-env EVAL_AGENT_TOKEN
```

- The runner selects the exact destination and optional bearer token reference through these flags. Suite and bundle metadata and case environment overrides cannot select either. Keep credentials in the runner secret store. The URL accepts a host and path and rejects userinfo, query parameters, and fragments.
- The endpoint must be reachable from the machine or container running agc. Configure outbound network policy to allow the endpoint as needed. The client connects directly, skips environment proxies, and rejects every HTTP redirect. The configured host is resolved by the runner's network. Use its egress controls for IP or DNS restrictions.
- HTTPS uses the regular agc certificate and post-quantum key exchange policy. A trusted endpoint that needs classical key exchange can use `--allow-classical-tls`. For a local development server, `--allow-loopback-agent-http` permits cleartext HTTP to a literal loopback IP such as `127.0.0.1` or `[::1]`. Use HTTPS for remote endpoints.
- Each turn is a `POST` to the same endpoint with `Content-Type: application/json` and `Accept: application/json`. agc also sends `Agc-Invocation-Id` and, when configured, `Authorization: Bearer <token>`. The invocation ID is unique per case execution and stays the same through all of its turns. Use it to correlate concurrent invocations.
- The first request body is a `start` object. Each successful response has a 2xx status and an `application/json` body containing an array of messages. Send an optional `hello` at the start of the first response and one `tool_call`, `final`, or `error` per response. When an agent requests a tool, it waits for the next POST, whose body is the corresponding `tool_result` object. The endpoint retains its conversation state between turns.
- The case deadline covers all requests and response bodies. Expiry yields `timed_out`. Connection failures, non-2xx statuses, and invalid or incomplete responses yield bounded execution errors. agc discards error bodies. A case accepts at most 16 MiB of response bodies in total and 256 tool calls.
- agc makes one attempt per turn. A timed-out or disconnected request may already have reached the endpoint. The invocation ID correlates turns. agc does not automatically replay them. An explicit rerun starts a new invocation.
- The bearer value is resolved from the runner environment and is kept out of run configuration and evidence. Exact echoes of the token in the agent's output and trace data are redacted. Protocol errors use fixed diagnostics or a numeric HTTP status.

Example first POST body

```json
{"type":"start","protocol":"agc-agent/1","case":{"id":"my-agent/refund-request","messages":[{"role":"user","content":"Where is order 1182?"}],"context":{"locale":"en-GB"}}}
```

Example first response body

```json
[
  {"type":"hello","protocol":"agc-agent/1","model":{"provider":"example","name":"order-agent"}},
  {"type":"tool_call","id":"call-1","name":"lookup_order","args":{"order_id":"1182"}}
]
```

agc POSTs the mock result under the same invocation ID.

```json
{"type":"tool_result","id":"call-1","result":{"status":"shipped"}}
```

The endpoint finishes the invocation with a final response.

```json
[{"type":"final","output":"Order 1182 has shipped."}]
```

OpenAI-compatible and Ollama model endpoints continue to use `--generator-endpoint` or `--judge-endpoint` with their respective custom model settings.

## Messages

Every message has a `type`. The examples below show individual messages.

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

## Runnable Python example

Use the [calendar starter](local-agents.md#google-adk) to run a subprocess locally. To wire in tool mocks, emit `tool_call` from your agent's tool dispatcher, wait for the corresponding `tool_result`, and return the result or error to the dispatcher.

## What ends up in evidence

- `execution.mode` is `live`.
- `subject.configuration.model` is the model from `hello`.
- `subject.configuration.x-agent_adapter` records the protocol. For HTTP it also records the transport and a SHA-256 digest of the canonical endpoint URL. For subprocesses it records the command and a SHA-256 digest of every command argument that names a file (for example `agent.py`).
  - Secrets in the command are scrubbed.
  - So that evidence doesn't reveal your home directory, absolute paths under the working directory become relative, and paths outside it keep only the file name (`.../agent`).
  - Code that the entry file imports isn't covered by the digest. Pin it with `source_revision`, the git SHA, which is recorded automatically in a git checkout.
- `subject.configuration.system_prompt` is left out, because agc didn't send `prompt.md`, and `disclosure.system_prompt` is `not_applicable`.
- `cases[].trace_sources.tool_calls` is `observed` for cases where the agent made tool calls, and `none` for cases where it made none.
- A case with `forbidden_tools` is critical. Its `forbidden_tools` assertion has kind `x-forbidden-tools`, is `deterministic` and `critical`, and fails when the agent called a forbidden tool.

## Not in version 1

- Letting the agent run its real tools and report the results.
- Sending tool schemas in `start`. The agent already knows its own tools.
- Scoping mocks to a single case. Mocks are matched on tool name and arguments only.

[Fixture tool sequences](fixture-format.md#tool_sequence) · [CLI reference](reference.md#agc-eval)
