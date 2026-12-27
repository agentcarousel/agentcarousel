# Directory commands and evidence

Use this guide if your project has `.agc/runtime/`. For `.agc/project.toml`, see the [earlier commands](reference.md).

## Set up a project

Start with a [skill](runtime-quickstart.md), [Google ADK agent](runtime-adk.md) or [Local HTTP service](runtime-http.md). A skill needs a `SKILL.md` file with a YAML `name` and `description` followed by instructions.

```sh
agc init ./hello-world
agc discover ./hello-world
agc review ./hello-world
agc carousel ./hello-world
```

Omit the path to use the current directory. Run `agc carousel --mode all --help` for all options.

| Task | Option |
|---|---|
| List installed models without saving | `agc init --preview` |
| Select an exact tag | `--model ollama/NAME:TAG` |
| Choose a runner | `--runtime builtin`, `google-adk` or `http` |
| Change the local Ollama address | `--endpoint URL` on each command. Default `http://127.0.0.1:11434` |
| Use your own loopback service | `--agent-endpoint URL` on each command |
| Propose a Docker image | `--image REPOSITORY@sha256:DIGEST` at setup |
| Choose modes | `--mode instructions`, `simulated`, `real` or `all` (default) |
| Set attempts per case and mode | `--runs N` from 1 to 1,000. Default 5 |
| Run without prompts | [`--ci` and optionally `--require-baseline`](runtime-ci.md) |

AGC saves the model ID, digest, settings and mode. A digest identifies the exact version. If the tag points to a new model, check it before you repeat setup.

## Correct the test

In `.agc/runtime/suite.json`, `requirements` links each rule to a source line. Each entry in `cases` describes one test.

| Field | What to check |
|---|---|
| `id`, `prompt`, `links` | Unique name, user request and requirement numbers starting at 1 |
| `kind` | `explicit`, `implicit`, `unrelated`, `competing`, `ambiguous`, `failure` or `direct` |
| `skill`, `direct` | Expected skill or `null`. With `direct: true`, AGC supplies the skill and skips selection. |
| `calls` | Tool `name`, exact `arguments` and expected `exit` in order. |
| `result`, `files` on a call | Expected JSON output and final file digests by path |
| `contains`, `forbidden` | Case-sensitive text to require or reject |
| `confirmation` | Exact final line in simulated and real modes |

**Should the agent leave a tool alone?** Set `calls` to `[]` if you expect no calls. Banning the word `run_ping` also rejects “I did not call run_ping.”

If the source changes, you may need to run `agc discover` again. AGC keeps the previous suite by digest.

Edit `permissions.json` separately. Each rule limits the target, tool, arguments, entry point, files, image and resources.

- Choose `read`, `modify` or `create` for each file.
- Use `prerequisites` for earlier calls that must succeed. Set `max_calls` to limit repeats.
- Set `simulated` to the sample `exit`, `stdout`, `stderr` and `files`. Use `mocks` for individual cases. For a failure test, match the expected nonzero exit. Real runs still use the actual tool.

## Review the exact discovery requests

Use these steps to resume without prompts. Replace each uppercase value only after you inspect the previous response.

```sh
agc discover . --preview --json
agc discover . --approve-sha256 READER_DIGEST --json
agc discover . --resume REGISTER --preview --json
agc discover . --resume REGISTER --approve-sha256 DESIGNER_DIGEST --json
```

Check the destination and body before each approval. Use `sha256` from each preview and `register` from the first approved request. Exit 6 can mean another decision awaits you.

```sh
agc review . --preview --json
agc review . --approve-expectations EXPECTATIONS_DIGEST --approve-requests REQUESTS_DIGEST --json
agc review . --approve-execution EXECUTION_DIGEST --json
```

The `review` object contains `expectations_sha256`, `requests_sha256` and `execution_sha256`. [Check the files and image](runtime-safety.md) before granting execution. Built-in simulations can skip that step.

## Compare and verify

A baseline is a passing run you approve in this workspace. For `RUN_ID`, choose an `all` run from the history.

```sh
agc carousel --history --json
agc review --approve-baseline RUN_ID
agc carousel . --ci --mode all --require-baseline --evidence run.json --html report.html --json
```

AGC checks each reply against its own output before it compares behavior. A new timestamp is normal. A change in tool order, arguments or effects can fail the comparison.

Changes to the model, settings, tests, permissions or attempt count can require a new baseline.

Keep the report’s `digest` separately. Use it for `DIGEST` below.

```sh
agc verify --runtime run.json --sha256 DIGEST --json
agc robots runtime run.json
```

| Question | Answer |
|---|---|
| Is the record consistent? | `verify` returns 0 if it checks out, even for a failed test. |
| Did the agent pass? | Read `evaluation_exit` or use the exit code from `robots runtime`. |
| Does the record disagree with the digest? | Verification returns 4. |

Records are unsigned. Keep them private. They include prompts, responses and tool output. Use fewer attempts if a record exceeds 64 MiB.
