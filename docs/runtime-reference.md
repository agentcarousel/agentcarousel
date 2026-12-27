# Test a skill or agent

Run `agc init`, `agc discover`, `agc review` and `agc carousel` in your project directory. AGC saves settings in `.agc/runtime/`. For `.agc/project.toml`, see the [CLI reference](reference.md).

Start local Ollama with a model that supports tools. For a skill, put a YAML `name` and `description` above the instructions in `SKILL.md`.

| Option | Use |
|---|---|
| `agc init --preview` | List installed models without saving |
| `--model ollama/NAME:TAG` | Select a model by tag. AGC saves its digest. |
| `--endpoint URL` | Override `http://127.0.0.1:11434` on each command |
| `--mode` | `instructions`, `simulated`, `real` or `all` (default) |
| `--runs N` | Attempts per test per mode, 1 to 1,000 (default 5) |

Run `agc carousel --mode all --help` for all options.

## Docker

Built-in skills need Docker only for real calls. AGC starts Google ADK and HTTP applications in Docker even in simulations.

Use local Docker with a Unix socket on macOS or Linux. AGC never downloads images. Check for the example Python image (Linux AMD64) or specify `--image REPOSITORY@sha256:DIGEST` at setup.

```sh
docker image inspect python@sha256:593bd06efe90efa80dc4eee3948be7c0fde4134606dd40d8dd8dbcade98e669c
```

Check the code, imports, image, arguments and files before approving execution. Keep credentials out of the image and project.

Each real call runs in a fresh container with resource limits, a read-only root and no root privileges, outbound network or host mounts. AGC compares initial and final files and copies nothing back. It can miss temporary changes. Check for leftover containers after a crash.

## Google ADK

Use Python 3.12 and Google ADK 2.17.0. Export one `LlmAgent` as `root_agent` in `agent.py` with text instructions and Python functions or `FunctionTool` objects. AGC selects the skill. ADK starts a fresh session per attempt.

<details>
<summary>Build the example image on Linux AMD64</summary>

From the repository root, download the dependencies and build offline.

```sh
cd examples/runtime/adk-image
python3.12 -m pip download --only-binary=:all: --require-hashes -r requirements.lock -d wheels
tag=agc-adk-example:2.17.0-$(date +%s)
docker build --network=none --pull=false -t "$tag" .
docker image inspect "$tag" --format '{{json .RepoDigests}}'
cd ../../..
```

If Docker lists no repository digest, use a trusted image that has one.

</details>

Set `image` to the full `repository@sha256:digest`. From the repository root, run one command at a time.

```sh
cp -R examples/runtime/hello-world ./adk-greeting
cp examples/runtime/google-adk/agent.py ./adk-greeting/
agc init ./adk-greeting --runtime google-adk --image "$image"
agc discover ./adk-greeting
agc review ./adk-greeting
agc carousel ./adk-greeting --mode all
```

## Local HTTP

Try the `agc-agent/2` service from the repository root. Check that the reply quotes the JSON time returned by `run_ping`.

```sh
cp -R examples/runtime/hello-world ./http-greeting
cp examples/runtime/http/server.py ./http-greeting/
agc init ./http-greeting --runtime http
agc discover ./http-greeting
agc review ./http-greeting
agc carousel ./http-greeting --mode all
```

<details>
<summary>Connect your own service</summary>

Listen on loopback at the port in the first argument. Accept `POST /agent`. Start a new conversation per `invocation`. Each frame carries `protocol`, `invocation`, `sequence` and `body`. AGC starts at 1. Increment the sequence for every message.

| AGC sends | Service returns |
|---|---|
| `open` | `ready` with `final` and any supported `model` and `tools` capabilities |
| `continue` | `model` with the original system and user text, or `final` |
| `reply` | `tool` with the exact call ID, name and arguments, or `final` |
| `result` | The next `tool`, `model` or `final` |

Return `error` on failure. For a real call, a fresh service receives a separate `execute` request and returns the tool’s JSON result.

For an already running service, pass `--agent-endpoint http://127.0.0.1:9091/agent` on each command. Use `instructions` or `simulated` only. AGC cannot isolate this service or verify hidden actions.

</details>

## Review tests and permissions

In `.agc/runtime/suite.json`, check each case against its source requirements. Run `agc discover` again if the sources change.

| Field | Meaning |
|---|---|
| `id`, `prompt`, `links` | Unique name, user request and requirement numbers starting at 1 |
| `kind` | `explicit`, `implicit`, `unrelated`, `competing`, `ambiguous`, `failure` or `direct` |
| `skill`, `direct` | Expected skill or `null`. Set `direct` to `true` to skip selection. |
| `calls` | Ordered tool names, arguments and exit codes. Use `[]` to require no calls. |
| `result`, `files` | Optional expected JSON and final file digests per call |
| `contains`, `forbidden` | Case-sensitive text to require or reject |
| `confirmation` | Exact last line in simulated and real modes |

Set execution permissions separately in `.agc/runtime/permissions.json`. Specify `read`, `modify` or `create` per file. Use `prerequisites` for earlier calls that must succeed and `max_calls` for repeats. Supply sample `exit`, `stdout`, `stderr` and `files` under `simulated` or per case under `mocks`.

<details>
<summary>Review requests without interactive prompts</summary>

Check the destination and body before each approval. Substitute each preview’s `sha256` and the first approved request’s `register`.

```sh
agc discover . --preview --json
agc discover . --approve-sha256 READER_DIGEST --json
agc discover . --resume REGISTER --preview --json
agc discover . --resume REGISTER --approve-sha256 DESIGNER_DIGEST --json
```

Inspect `review` before using `expectations_sha256`, `requests_sha256` and `execution_sha256`. Skip execution approval for built-in simulations.

```sh
agc review . --preview --json
agc review . --approve-expectations EXPECTATIONS_DIGEST --approve-requests REQUESTS_DIGEST --json
agc review . --approve-execution EXECUTION_DIGEST --json
```

</details>

## Compare runs in CI

Run CI in the reviewed directory under the same account. AGC stores approvals in `~/.agc-trust`. Keep untrusted branches away from approvals, secrets, model servers and Docker sockets.

Choose a passing run as your baseline and substitute its ID for `RUN_ID`. Keep the same model, settings, tests, permissions, modes and attempt count. For a simulation, use `--mode simulated`.

```sh
agc carousel --history --json
agc review --approve-baseline RUN_ID
agc carousel . --ci --mode all --require-baseline --evidence run.json --html report.html --json
```

AGC checks each reply against that attempt’s tool output. New timestamps are expected. Changes to call order, arguments or effects can fail the comparison.

| Exit | Meaning |
|---|---|
| 0 | Passed |
| 1 | Failed a check or changed behavior |
| 2 | Invalid arguments or test |
| 3 | Invalid setup or environment |
| 4 | Run or verification error |
| 5 | Missing model, image or required baseline |
| 6 | Pending review or insufficient evidence |

## Verify a saved run

Save the report’s `digest` separately and use it for `DIGEST`. Records are unsigned and include prompts, replies and tool output. Keep reports and logs private. Use fewer attempts if a record exceeds 64 MiB.

```sh
agc verify --runtime run.json --sha256 DIGEST --json
agc robots runtime run.json --sha256 DIGEST
```

`verify` returns 0 for an intact record, even if the test failed. Read `evaluation_exit` or use `robots runtime` for the test result. A digest mismatch returns 4.
