# CLI reference

Run `agc --help` to list commands or `agc help run` for all [run options](run-planning.md). Use `agc config --local` to save settings for this project, `agc config` for your user defaults and `agc config --show` to check them.

## Configuration

AGC uses the first applicable setting in each row.

| Setting | Precedence |
| --- | --- |
| [Project model and endpoint](../crates/agentcarousel/src/cli/profile.rs) | Flags, `AGC_MODEL` and `AGC_ENDPOINT`, `agentcarousel.local.toml`, `agentcarousel.toml`, user configuration. A role overrides shared settings within a file. |
| Repetitions | `--repeat`, `carousel.runs`, default of five for fresh runs. |
| [Base file](../crates/agentcarousel/src/cli/config.rs) | Explicit `--config FILE` must exist. Otherwise use `./agentcarousel.toml` or `~/.config/agentcarousel/config.toml`. Local generator and judge settings override the base. Flags win. |
| [History](../crates/agentcarousel/src/reporters/history.rs) | `report.history_db`, `AGENTCAROUSEL_HISTORY_DB`, user default. |

Project profiles honor an absolute `XDG_CONFIG_HOME`. Changing provider clears the inherited endpoint. Configure the judge separately.

## Ollama fixture URLs

Use `ollama/MODEL` with the exact installed name. For discovery and skills, pass the server base to `--endpoint`. For fixture files, set `--generator-endpoint` and, if judging, `--judge-endpoint`. These override the respective TOML endpoints.

| URL | Request |
| --- | --- |
| `http://localhost:11434/api/chat` | Messages with roles. A base URL also selects chat. |
| `http://localhost:11434/api/generate` | One prompt. |

Use HTTP(S) on localhost, loopback or a private IP. Omit credentials, queries and fragments. A path such as `/api` fails. For `custom/MODEL`, supply the full request URL. Redirects are disabled. Review both routes with `--preview` after any change.

AGC sets `think: false` for Ollama generation and judging. The server controls how long a model stays loaded. Set `OLLAMA_KEEP_ALIVE=0` on the server to unload after each request.

## Fixture files

- Choose a generator, `--agent-cmd PROGRAM` (inherits the environment) or `--agent-url URL` (HTTPS unless you explicitly allow loopback). Use `--agent-token-env NAME` for credentials.
- `--evaluator` accepts `rules`, `golden`, `process`, `judge` or `all`. `--judge-recordings` sends saved answers to a judge and requires approval.
- `--timeout` uses seconds. `--concurrency` limits parallel single passes. Repeated and fail-fast runs follow plan order.
- Preview with `agc run PATH --batch --repeat 1 --preview`. Each approved repetition submits one job. Check `agc batch status ID` before retrying. Collect with `agc batch fetch ID`.

## Exit codes

| Code | Next step |
| --- | --- |
| 0 | Read [results](results.md) for the behavioral verdict. |
| 1 | Inspect failed checks, regressions or archive integrity. |
| 2 | Fix arguments, definitions or incompatible selections. |
| 3 | Check configuration. |
| 4 | Check permissions, runtime errors and file paths. |
| 5 | Supply missing inputs or an unambiguous ID. |
| 6 | Complete review or supply missing observations. |
