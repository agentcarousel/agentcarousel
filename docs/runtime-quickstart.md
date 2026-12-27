# Did the agent run the script?

Here is the task you will test.

> Please perform a greeting smoke test.

The [skill](../examples/runtime/hello-world/SKILL.md) tells the agent to say hello and call `run_ping` once.

The [script](../examples/runtime/hello-world/scripts/ping.py) prints a different time each run. The agent must copy the whole line. That is how AGC catches an old answer.

## 1. Choose a model

[Build AGC](../README.md#installation). Start local Ollama with cloud features off. Use an installed model that supports tools.

From the repository root, work in a copy.

```sh
cp -R examples/runtime/hello-world ./hello-world
cd hello-world
agc init
```

Pick a model by number. Choose `all` with Docker or `simulated` without it.

| Mode | What happens |
|---|---|
| `instructions` | The agent gets no tools. |
| `simulated` | AGC answers the tool call with a sample result. |
| `real` | AGC runs the script in [Docker](runtime-safety.md) and returns its output. |

## 2. Check the proposed test

```sh
agc discover
```

The model first finds instructions in your files. Then it suggests tests. Check each request before you type `yes`.

Exit 6 means AGC needs your review. In `.agc/runtime/suite.json`, check `requirements` against the skill. Keep one test in `cases`.

<details>
<summary>Show the greeting test to put between the brackets in <code>cases</code></summary>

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

`links` refers to requirements by number, starting at 1. Adjust the numbers if necessary. `direct: false` tests skill selection.

</details>

## 3. Check three decisions

```sh
agc review
```

1. **What should happen?** Expect one `run_ping` call with no arguments.
2. **What may AGC send?** Check the model, destination and request contents.
3. **What may AGC run?** Check `.agc/runtime/permissions.json`, the script, image and limits before you approve.

## 4. Read the result

```sh
agc carousel
```

AGC tries each test five times per mode. One test gives you five attempts in `simulated` or 15 in `all`.

```text
AgentCarousel 0.19.0    PASS    15 / 15 checks passed
```

In a `real` attempt, check three things.

1. Does `Selected` show `hello-world`?
2. Does `Calls` show exactly one `run_ping`?
3. Does `Response` match the script output for this attempt?

Find that output under `stdout` in `.agc/runtime/history/RUN_ID.json`.

## 5. Make it fail

In `.agc/runtime/suite.json`, add `"a phrase the greeting never contains"` to `contains`.

```sh
agc review
agc carousel --mode simulated --runs 1
```

Look for `required response missing` and exit 1. Remove the phrase and repeat both commands. Check any remaining failures.

## Compare future runs

Choose a passing run as your **baseline**. Replace `RUN_ID` with its ID from the history.

Use the same modes and attempt count. For a simulation, replace `--mode all` with `--mode simulated`.

```sh
agc carousel --history --json
agc review --approve-baseline RUN_ID
agc carousel . --ci --mode all --require-baseline
```

AGC compares each mode with the run you chose.

[Save and verify a result](runtime-reference.md#compare-and-verify) · [Read the exit codes](runtime-ci.md#read-the-decision)
