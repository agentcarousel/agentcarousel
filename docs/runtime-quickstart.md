# Test the greeting skill

The agent must say “Hello, world!”, call `run_ping` once and copy its full output. In Docker, the script prints the current time.

## Set up

[Build AGC](../README.md#installation) and start local Ollama with cloud features off. From the repository root, run each command separately.

```sh
cp -R examples/runtime/hello-world ./hello-world
cd hello-world
agc init
```

Pick a model that supports tools. Start with `simulated` or [set up Docker](runtime-reference.md#docker) and choose `all` for all three modes.

| Mode | What the agent gets |
|---|---|
| `instructions` | Instructions without tools |
| `simulated` | A sample result for the tool call |
| `real` | Output from the script in Docker |

## Review the test

```sh
agc discover
```

Check each request before sending it. The model proposes tests. Exit 6 means review is pending.

In `.agc/runtime/suite.json`, check `requirements` against `SKILL.md`. For this example, keep just the greeting in `cases`.

<details>
<summary>Example entry for <code>cases</code></summary>

```json
{
  "id": "greeting",
  "kind": "implicit",
  "prompt": "Please perform a greeting smoke test.",
  "links": [1, 2, 3, 4],
  "skill": "hello-world",
  "direct": false,
  "calls": [{"name": "run_ping", "arguments": {}, "exit": 0}],
  "contains": ["Hello, world!"],
  "confirmation": "Greeting and script passed.",
  "forbidden": []
}
```

Adjust `links` to match your requirement numbers, starting at 1.

</details>

```sh
agc review
```

Review expected behavior and model requests separately. For `simulated`, decline execution. For `all`, check `scripts/ping.py`, the image and `.agc/runtime/permissions.json` before approving execution.

## Read the result

```sh
agc carousel
```

Each mode runs the test five times. A passing run in `all` looks like this.

```text
AgentCarousel 0.19.0    PASS    15 / 15 checks passed
```

In `simulated` or `real`, look for `hello-world` under **Selected** and one `run_ping` under **Calls**. Compare **Response** with that attempt’s `stdout` in `.agc/runtime/history/RUN_ID.json`.

## Make it fail

Add `"a phrase the greeting never contains"` to the test’s `contains` list.

```sh
agc review
agc carousel --mode simulated --runs 1
```

Expect `required response missing` and exit 1. Remove the phrase and repeat both commands to check the fix.
