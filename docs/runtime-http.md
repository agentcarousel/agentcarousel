# Test a Local HTTP agent

Use the [greeting test](runtime-quickstart.md) with [a Python service](../examples/runtime/http/server.py). The service asks AGC to call `run_ping`. It must include the time it gets back in its reply.

## Run the example

[Check Docker](runtime-safety.md). From the repository root, copy the skill and service.

```sh
cp -R examples/runtime/hello-world ./http-greeting
cp examples/runtime/http/server.py ./http-greeting/
agc init ./http-greeting --runtime http
agc discover ./http-greeting
agc review ./http-greeting
agc carousel ./http-greeting --mode all
```

Choose a local Ollama model with tools. Check that the test covers both the service and the skill. Review `server.py` and the tool permissions.

In real mode, AGC starts a separate copy of the service to run the tool. Compare its JSON output with the final reply.

## Connect your own service

The example uses `agc-agent/2`. For `agc-agent/1`, use the [earlier adapter guide](agent-adapter.md#http-transport).

Listen on loopback at the port in the first argument. Accept `POST /agent`. Each JSON message has `protocol`, `invocation`, `sequence` and `body`.

Start a fresh conversation for each `invocation`. Keep that ID. AGC starts at `sequence` 1. Increase it by one per message.

| AGC sends | Your service returns |
|---|---|
| `open` | `ready` with `final` and any supported `model` and `tools` capabilities |
| `continue` | `model` with the original system and user text, or `final` |
| `reply` | `tool` with the next call’s exact ID, name and arguments, or `final` |
| `result` | The next `tool`, `model` or `final` |
| `execute` in a fresh service | The tool’s JSON result |

Return `error` on failure.

For a service you start yourself, pass `--agent-endpoint http://127.0.0.1:9091/agent` at every step. Use `instructions` or `simulated`. AGC cannot verify hidden actions or isolate that service.
