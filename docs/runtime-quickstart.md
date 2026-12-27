# Test a greeting end to end

Ask for a greeting smoke test. The [skill](../examples/runtime/hello-world/SKILL.md) tells the agent to greet you, request `run_ping` once, copy its output and confirm success only after it succeeds. The [script](../examples/runtime/hello-world/scripts/ping.py) prints the operating system and the current time. A saved timestamp from another run should fail.

## 1. Choose a model

[Build this checkout](../README.md#installation). Use a local Ollama server with an installed model that supports completion and tools. Keep the server local and disable cloud features. For real runs, [check Docker and the image](runtime-safety.md). From the repository root, use a fresh directory.

```sh
cp -R examples/runtime/hello-world ./hello-world
cd hello-world
agc init
```

Choose the installed model by number. Choose `all` for the full test, or `simulated` for the built-in runner without Docker. AGC saves the model ID, digest, generation settings and mode. It does not pull a model or image. If a model tag moves, inspect the replacement and initialize again.

## 2. Read the proposed tests

```sh
agc discover
```

Inspect the local destination, files, settings and request before typing `yes`. A second request uses the source references from the first response to propose tests. Inspect that request separately. AGC saves the proposed suite and stops for review with exit 6. It reads the source without running project code.

Open `.agc/runtime/suite.json`. Check the numbered `requirements` against the original lines. Edit `cases` using a text editor. For the first run keep one scenario. With the four skill requirements in their original order, this is a suitable entry in the `cases` array.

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

Keep the generated inventory and actual requirement records. Adjust `links` to the one-based positions in your register. If a requirement is missing, correct the register or repeat discovery before relying on the result. A direct test supplies the selected skill by name. Set `direct` to `false` to test selection.

## 3. Decide what to trust

```sh
agc review
```

Review the suite, then decide which requests AGC can send. Inspect the separate `permissions.json` mapping, the script, allowed arguments, files, Docker image and limits before granting execution. Each decision has its own digest. Correct a proposal before accepting it. Answering no leaves an unapproved request pending. Changes to a reviewed input can require a new approval.

## 4. Compare the answer with the work

```sh
agc carousel
agc carousel --history --json
```

With `all` and one case, expect 15 attempts. The instructions mode withholds tools. A simulation returns the reviewed mock. In real mode, find the invocation ID in `.agc/runtime/history/RUN_ID.json`. Compare the captured exit and stdout with the final response. Each response must quote the output from its own attempt. HTML next to the record shows the same rotations.

For a deliberate failure, add `"a phrase the greeting never contains"` to `contains`, review the changed expectations and requests, then run `agc carousel --mode simulated --runs 1`. A missing phrase causes exit 1. Remove that phrase, review again and repeat. A model that also makes other mistakes can still fail.

## 5. Protect a good result

Inspect a passing run. Substitute its actual run ID before approving it. Baselines require an explicit decision.

```sh
agc review --approve-baseline RUN_ID
agc carousel . --ci --mode all --require-baseline --evidence run.json --html report.html --json
agc verify --runtime run.json --sha256 DIGEST
agc robots runtime run.json
```

Use the digest from the second run’s report for `DIGEST`. Keep that digest separately from the record. A changed number of attempts needs a different baseline. See [CI](runtime-ci.md), [the reference](runtime-reference.md) and [what the evidence establishes](assurance.md).
