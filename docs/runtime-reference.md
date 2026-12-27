# Directory commands and evidence

The directory workflow tests local Ollama models with a standalone skill, a Google ADK agent or a Local HTTP application. An existing `.agc/project.toml` project keeps its [earlier workflow](reference.md). Existing replay, adapter and archive formats remain separate.

## Set up a project

Pass a directory after `init`, `discover`, `review` or `carousel`. Omit it to use the current directory. Run `agc carousel --mode all --help` for the directory options. Start with a `SKILL.md` containing YAML front matter with `name` and `description` and a nonempty body. A Python file such as `scripts/ping.py` proposes the tool `run_ping`. For model selection, use the exact installed tag with the `ollama/` prefix. `agc init --preview` can list choices without saving configuration.

| Option | Purpose |
|---|---|
| `--runtime builtin`, `--runtime google-adk`, `--runtime http` | Select a target when automatic detection is ambiguous. |
| `--model ollama/NAME:TAG` | Choose an installed model with a verified digest. |
| `--endpoint URL` | Local Ollama base URL, default `http://127.0.0.1:11434`. Repeat it for a different local destination. |
| `--agent-endpoint URL` | Explicit loopback HTTP service for evaluations without isolation credit. |
| `--image REPOSITORY@sha256:DIGEST` | Set the proposed image during initial setup. Edit existing mappings separately. |
| `--mode instructions`, `simulated`, `real` or `all` | Save the mode during setup or override it for one run. The default is `all`. |
| `--runs N` | Run 1 to 1,000 rotations per case and mode. The default is five. |
| `--ci`, `--require-baseline` | Suppress prompts and optionally require an approved comparison for each mode. |
| `--json`, `--html PATH`, `--evidence PATH` | Print structured results or write an HTML report or portable JSON record. Use distinct output paths. |
| `--history` | Read previously recorded directory runs without executing the application. |

## Review the exact discovery requests

Start with `agc init`. The following commands show each noninteractive step. Replace the uppercase arguments with values from the preceding **inspected** response. Approve only a destination and body you are willing to send. The reader returns a source register. The designer uses the reviewed register and a separate request digest. Both approval steps can return exit 6 when the next decision is pending.

```sh
agc discover . --preview --json
agc discover . --approve-sha256 READER_DIGEST --json
agc discover . --resume REGISTER --preview --json
agc discover . --resume REGISTER --approve-sha256 DESIGNER_DIGEST --json
agc review . --preview --json
agc review . --approve-expectations EXPECTATIONS_DIGEST --approve-requests REQUESTS_DIGEST --json
agc review . --approve-execution EXECUTION_DIGEST --json
```

The last three values come from `review.expectations_sha256`, `review.requests_sha256` and `review.execution_sha256`. Granting permission for execution is optional for built-in simulations. Never approve model-generated tests or executable content automatically from an untrusted checkout. Check the image and all mapped files yourself.

## Correct the test

Work under `.agc/runtime/`. Configuration includes the model pin, generation settings, mode, runtime and timeout. The register links requirements to specific files and line numbers. `suite.json` preserves those links and includes test cases. Edit the proposed cases before review. A new discovery preserves an earlier suite by digest. Changes to project source can require rediscovery.

* Use a unique case ID, a user prompt, links to the requirement list and the expected skill name or `null`. Choose a kind from `explicit`, `implicit`, `unrelated`, `competing`, `ambiguous`, `failure` and `direct`. A case with `direct: true` supplies a chosen skill and skips the selection test.
* List expected calls in order. Each specifies `name`, `arguments` and `exit`. A structured `result` requires matching JSON on stdout. `files` maps required changed paths to final SHA-256 digests. A confirmed incorrect selection, prohibited action, missing required call in an observed conversation, repeated call or false report fails.
* `contains` and `forbidden` are literal, case-sensitive substring tests. `confirmation` is an exact final line in simulated and real modes. A prohibition on a word also catches a truthful denial containing that word. To forbid an action, check the call list. Avoid broad wording restrictions.
* In `permissions.json`, each rule maps one target, tool and exact arguments to a specific entry, literal argument vector, files, limits and image. Use `read`, `modify` or `create` for file access. `prerequisites` requires previously successful tools. `max_calls` limits invocations. Specify `simulated` output with `exit`, `stdout`, `stderr` and `files`. `mocks` can override it by case ID. Choose a mock consistent with the scenario. A simulated failure needs its own expected nonzero exit. The same case in real mode still runs the actual tool.

AGC compares the final report with the actual current stdout. It checks exact output lines, reviewed response text, required file changes and declared results. This is a bounded rule-based evaluation. It cannot establish the truth of an unrestricted natural-language answer or independently observe actions outside its execution boundary.

## Compare and verify

Use `agc review . --approve-baseline RUN_ID` for a compatible, fully reviewed passing run from this workspace. Comparison checks each mode independently and uses the recorded sequence, outcome, tool arguments and effects. AGC checks current output before ignoring incidental time fields. A change to model identity, settings, runtime, plan, reviewed cases or rotation count can make comparison unavailable. Drift cannot silently replace an approved result.

Use `agc verify --runtime FILE --sha256 DIGEST --json` for an offline consistency check. The digest identifies the serialized schema, payload and summary. A separately trusted copy of the digest detects replacement. The record is unsigned and grants no trust. Verification returns 0 for a valid record even if the evaluation failed. Inspect `evaluation_exit`. `agc robots runtime FILE` emits the same rotations and returns the evaluation exit code. A malformed or inconsistent record returns 4.

Keep the original output, including failed attempts. Each portable file contains instructions, model exchanges, decisions, permission mappings, observations, per-attempt verdicts and mode comparisons. Protect it as sensitive data. The record limit is 64 MiB. Use fewer cases or rotations for larger traces. [Read the exit codes](runtime-ci.md) and [execution boundaries](runtime-safety.md).
