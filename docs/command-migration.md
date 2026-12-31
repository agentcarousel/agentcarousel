# Update scripts for 0.20.0

Use `agc carousel` or its alias `agc run`. Check installed options with `agc help run`.

| Removed | Use instead |
| --- | --- |
| `agc test PATH` or mock `agc eval PATH` | `agc run PATH --offline` |
| Live `agc eval` | `agc run PATH --preview`, then replace `--preview` with `--approve-plan DIGEST` after review |
| `--runs N` or `-n N` | `--repeat N` total passes per selected test and mode |
| `--replay` | `agc carousel --offline --suite fixtures` in a skill project |

Fresh runs default to five repetitions. Zero exits 2. [Offline](offline.md) uses saved observations. Keep existing records unchanged.

## Configuration precedence

| Setting | Highest priority first |
| --- | --- |
| [Project discovery and generation](../crates/agentcarousel/src/cli/profile.rs) | Flags, `AGC_MODEL` and `AGC_ENDPOINT`, `agentcarousel.local.toml`, `agentcarousel.toml`, user configuration. Within a file the role overrides the shared model. Judges use separate settings. |
| Repetitions | `--repeat`, project `carousel.runs`, default |
| [Base configuration](../crates/agentcarousel/src/cli/config.rs) | Load one file over defaults. Explicit `--config FILE` must exist. Otherwise use `agentcarousel.toml` here or `~/.config/agentcarousel/config.toml`. Local generator and judge settings override base values. Flags win. |
| [History](../crates/agentcarousel/src/reporters/history.rs) | `[report].history_db`, `AGENTCAROUSEL_HISTORY_DB`, user default |

Use `agc config --show` to inspect project settings. Project profiles honor an absolute `XDG_CONFIG_HOME`. Changing provider clears the inherited endpoint. Fix invalid TOML before retrying.

## Advanced fixtures

[EvalArgs](../crates/agentcarousel/src/cli/eval.rs) selects a generator, `--agent-cmd PROGRAM` (inherits the environment) or `--agent-url URL` (HTTPS unless explicitly allowing loopback). Use `--agent-token-env NAME` for credentials. Review code and destinations first.

- `--evaluator` selects rules, golden, process, judge or all. `--judge-recordings` sends answers to a judge and requires separate approval.
- `--timeout` uses seconds. `--concurrency` limits parallel single passes. Repeated and fail-fast runs follow plan order.
- Preview batch generation with `agc run PATH --batch --repeat 1 --preview`. Each repetition submits a job on approval. Check each returned ID with `agc batch status ID` before retrying. Collect with `agc batch fetch ID`.

### Ollama fixture URLs

Ollama base URLs now select `/api/chat` for discovery, design, generation and judging. To keep single-prompt behavior, specify `/api/generate` explicitly. Existing saved request paths remain in effect.

For `ollama/<model>`, set `--generator-endpoint` and, when judging, `--judge-endpoint`. Each flag overrides the corresponding `[generator]` or `[judge]` endpoint string. Supply each active server explicitly in flags or configuration.

| Example | POST body |
| --- | --- |
| `http://localhost:11434` or `http://localhost:11434/` | `/api/chat` with messages |
| `http://localhost:11434/api/generate` | `/api/generate` with a prompt |
| `http://localhost:11434/api/chat` | `/api/chat` with messages |

Chat preserves message roles. Ollama generation and judging request `think: false` to reserve the token budget for the answer. The generator supplies missing system instructions and appends fixture context to the last user turn, adding a user turn if needed. The judge separates its instructions from the material being scored. Changing either protocol changes the comparison conditions.

One trailing slash is optional. Use HTTP(S) with localhost, loopback or a private IP. Remove credentials, queries, fragments and other paths such as `/api`. Review both resolved URLs with `--preview` and approve the new digest after changing routes. For `custom/<model>`, keep the full provider request URL. Redirects are disabled for both roles. Native discovery still takes a server base.

## Exit codes

| Exit | Action |
| --- | --- |
| 0 | Command succeeded. Check [results](results.md) for behavioral outcomes. |
| 1 | Inspect failures, regressions or failed integrity checks. |
| 2 | Correct arguments, definitions or incompatible selections. |
| 3 | Fix configuration. |
| 4 | Check permissions, runtime errors, evidence or output paths. |
| 5 | Supply missing inputs or an unambiguous run ID. |
| 6 | Complete review or supply missing observations. |
