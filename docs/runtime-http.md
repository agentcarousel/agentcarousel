# Test a local HTTP agent

Use the [reference service](../examples/runtime/http/server.py) to observe which tool the application requested and what it did with the result. The service speaks `agc-agent/2`. Existing `agc-agent/1` adapters continue to use their original commands and evidence.

From the repository root, prepare an isolated example with the greeting skill. Check the [Docker prerequisites](runtime-safety.md).

```sh
cp -R examples/runtime/hello-world ./http-greeting
cp examples/runtime/http/server.py ./http-greeting/
agc init ./http-greeting --runtime http
agc discover ./http-greeting
agc review ./http-greeting
agc carousel ./http-greeting --mode all
```

Use the [greeting scenario](runtime-quickstart.md) and link the service requirements too. Inspect both mappings. The service implements `run_ping` by returning a JSON timestamp. Its own execution endpoint runs in another container. The standalone Python script is only the built-in runner’s implementation. Check the actual entry point in the manifest before approval.

## Implement the exchange

The Python service receives its port as the first argument and binds to loopback. The default route is `POST /agent`. Each JSON frame contains `protocol` set to `agc-agent/2`, one invocation string, an increasing `sequence` and a `body`. The first request is sequence 1. Reply with the same invocation, incrementing the sequence by one each time. Never reuse conversation state across invocations.

| AGC sends | Application replies |
|---|---|
| `open` with prompt, instructions and tools | `ready` with a capabilities array containing `final` and any supported `model` and `tools` |
| `continue` | `model` with system and user text, or `final` with text |
| `reply` with text and calls | `tool` with the exact next proposed ID, name and arguments, or `final` |
| `result` with ID and output | Next pending `tool`, next `model` exchange or `final` |

Preserve the prompt and system instructions for the invocation. Return an `error` frame on failure. For a controlled tool, a fresh isolated service receives a separate `execute` request with the approved tool and arguments. Return a JSON value. See the reference service for the exact frames.

For a separately started loopback service, supply `--agent-endpoint http://127.0.0.1:9091/agent` consistently to setup, review and evaluation. Use `--mode simulated` or `--mode instructions`. External HTTP cannot earn controlled execution credit. When the service only returns a final answer, AGC can check that answer. Required hidden actions prevent a pass.
