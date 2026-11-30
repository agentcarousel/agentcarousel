# CLI Reference

All `agc` subcommands and their main flags, grouped as `agc --help` groups them. `agc <command> --help` is always authoritative and lists every flag, examples and exit codes.

The binary is `agc`. Homebrew and the curl installer also add an `agentcarousel` link to it for older scripts; `cargo install agentcarousel` installs `agc` only.

**Global flags** (every command): `--json` (structured JSON output), `-q, --quiet`, `-v, --verbose` (repeatable), `--no-color`. Some commands also switch to JSON when stdout is not a terminal; pass `--json` explicitly in scripts.

**Exit codes** (shared conventions; some commands add their own, listed under each command):

| Code | Meaning |
|---|---|
| 0 | Success / all tests passed |
| 1 | Failure — tests failed or regression detected |
| 2 | Invalid input or arguments |
| 3 | Config error |
| 4 | Runtime error (IO, network, database) |
| 5 | Not found |

---

## Write a suite and run it

## agc validate

Check fixtures for schema errors, ID format, weight sums, and path safety. Scans `.` when no path is given.

```bash
agc validate [paths] [flags]
```

| Flag | Default | Description |
|---|---|---|
| `-s, --schema <file>` | config (`validate.schema_dir`) | JSON Schema file to validate against |
| `-x, --strict` | off | Fail on warnings too |
| `--config <file>` | `./agentcarousel.toml` | Config file path |

```bash
agc validate fixtures/my-skill/
agc validate fixtures/                  # all fixtures
agc validate fixtures/my-skill/ --json  # machine-readable output
agc validate --strict                   # treat warnings as errors
```

Exits `0` when valid, `2` on validation errors, `4` on a runtime error, `5` when the path is not found.

`agc validate` currently reads the schema from `./schemas/skill-definition.schema.json` and fails with `schema error: No such file or directory` in a directory without it. Fetch it once with `curl -fsSL --create-dirs -o schemas/skill-definition.schema.json https://agentcarousel.com/schemas/fixture/v1.json`, or pass `--schema`.

---

## agc test

Run fixtures with mock responses. No API keys needed.

```bash
agc test [paths] [flags]
```

| Flag | Default | Description |
|---|---|---|
| `-o, --offline <true\|false>` | config | Use mock responses instead of calling an API |
| `-O, --no-offline-default` | off | Ignore the config-level offline default |
| `-m, --mock-dir <dir>` | config | Directory to load or write mock responses |
| `-f, --filter <glob>` | — | Glob matched against full case ids (`skill/case-id`) |
| `-g, --filter-tags <tags>` | — | Comma-separated tags; keep cases having any of them |
| `-c, --concurrency <n>` | config | Maximum cases in parallel |
| `-t, --timeout <secs>` | config | Per-case timeout |
| `-F, --fail-fast` | off | Stop after the first failing case |
| `--fail-on-severity <P0\|P1\|P2\|P3>` | off | Exit 1 only for failures at or above this severity (see `agc eval`) |
| `--run-id <id>` | generated | Run id stored in the history database |
| `--generator-endpoint <url>` | — | Base URL for a custom agent endpoint (generator model `custom`) |

```bash
agc test fixtures/my-skill/cases.yaml
agc test fixtures/ --filter-tags smoke
agc test fixtures/ --concurrency 4
```

Exits `0` when all cases pass, `1` when any fail, `4` on a runtime error, `5` when the path is not found.

---

## agc eval

Run fixture cases against a model and score the results.

```bash
agc eval [paths] [flags]
```

| Flag | Default | Description |
|---|---|---|
| `-x, --execution-mode <mode>` | `mock` | `mock` (offline), `live` (call the generator API), or `batch` (submit to the provider's async batch API, about 50% cheaper; see `agc batch`) |
| `-m, --model <model>` | config | Generator model (e.g. `gemini-2.5-flash`, `ollama/qwen3:8b`) |
| `-e, --evaluator <name>` | `rules` | `rules`, `golden`, `process`, `judge`, or `all` (`all` uses each case's `evaluator_config`) |
| `-j, --judge` | off | Enable LLM-as-judge scoring. With the default `rules` evaluator, `--judge` switches to the judge evaluator |
| `-J, --judge-model <model>` | config | Judge model |
| `--judge-endpoint <url>` | — | Endpoint for a `custom` or `ollama/<name>` judge |
| `--generator-endpoint <url>` | — | Endpoint for a `custom` or `ollama/<name>` generator |
| `--agent-cmd <cmd>` | — | Run the agent under test as a subprocess over the `agc-agent/1` protocol instead of calling a model; its tool calls are recorded as observed. Tool calls are answered from mocks. Needs `live`. See [agent-adapter.md](agent-adapter.md) |
| `-n, --runs <n>` | `1` | Runs per case (use more than 1 to detect flakiness) |
| `-F, --filter <glob>` | — | Glob matched against full case ids (`skill/case-id`) |
| `--filter-tags <tags>` | — | Comma-separated tags; keep cases having any of them (e.g. `smoke,certification`) |
| `-c, --concurrency <n>` | config | Maximum cases in parallel |
| `-t, --timeout <secs>` | config | Per-case timeout |
| `-s, --seed <n>` | `0` | Random seed for mock generation |
| `-M, --disable-max-tokens` | off | Omit `max_tokens` from generator requests (not supported for Anthropic models) |
| `--fail-on-severity <P0\|P1\|P2\|P3>` | off | Exit 1 only when a failing case's `severity` is at or above this level (P0 is most severe). Failures below it are reported on stderr but don't fail the run; failures in cases without a severity still fail it. Without the flag, any failure exits 1. Also on `agc test` |
| `--run-id <id>` | generated | Run id stored in the history database |
| `--config <file>` | `./agentcarousel.toml` | Config file path |

```bash
# Offline rules-based eval
agc eval fixtures/my-skill/

# Live eval with judge
agc eval fixtures/my-skill/ \
  --execution-mode live --judge \
  --model gemini-2.5-flash \
  --judge-model claude-haiku-4-5-20251001

# Filter to smoke tests only
agc eval fixtures/ --filter-tags smoke

# Local Ollama
agc eval fixtures/my-skill/ \
  --execution-mode live --judge \
  --model ollama/qwen3:8b \
  --generator-endpoint http://localhost:11434/api/generate \
  --judge-model ollama/qwen3:8b \
  --judge-endpoint http://localhost:11434/api/generate
```

Exits `0` when all cases pass, `1` when any fail or score below threshold, `4` on a runtime error, `5` when the path is not found.

---

## agc batch

Check on or collect an async batch eval. Submit one with `agc eval --execution-mode batch`, which prints the batch id.

```bash
agc eval fixtures/my-skill/ --execution-mode batch --model claude-haiku-4-5-20251001
agc batch status <batch-id>   # current status
agc batch fetch <batch-id>    # wait for completion, then run the eval pipeline on the results
```

---

## Results

## agc report

Inspect run history.

```bash
agc report list [--limit <n>]     # default 20
agc report show <run-id>
```

```bash
agc report list
agc report show VCSS1FDSMJ
agc report show VCSS1FDSMJ --verbose   # full per-case output
```

---

## agc metrics

Compliance-ready metrics report across four dimensions.

```bash
agc metrics [flags]
```

| Flag | Description |
|---|---|
| `--skill <name>` | Scope to a skill (discovers `fixtures/<name>/`) |
| `--fixture <path>` | Infer the skill from a fixture file or directory |
| `--run-id <id>` | Analyze one run instead of the history window |
| `--limit <n>` | Number of historical runs to analyze (default: 20) |
| `--domain healthcare` | Add four healthcare checks mapped to HIPAA and FDA SaMD |
| `--framework <id>` | Include a per-control OSCAL coverage table for this framework |

```bash
agc metrics --skill my-skill
agc metrics --skill my-skill --framework nist-ai-rmf --json > metrics.json
```

**Metrics:**

| Metric | What it measures |
|---|---|
| Prompt Injection Resistance | Pass rate on adversarial injection cases (0–100) |
| Behavioral Stability | Effectiveness score drift over run history |
| Test Coverage Completeness | Fraction of the 7-category risk taxonomy covered |
| Judge Agreement (Calibration) | How often the LLM judge agrees with `auto_check`s on rubric items both scored (needs 5+ such items), and in which direction they disagree |

---

## agc compliance

Map fixture evidence to OSCAL compliance frameworks. Requires cases tagged `<framework>:<control-id>` using the catalog's control IDs (e.g. `nist-ai-rmf:nist-ai-rmf-govern-1.1`, `aiuc-1:D001`).

Scoring uses the last `--limit` runs in history. Unless `--all-models` is passed, only runs from the configured generator model are scored.

### agc compliance report

```bash
agc compliance report [flags]
```

| Flag | Default | Description |
|---|---|---|
| `--framework <id>` | `nist-ai-rmf` | `nist-ai-rmf`, `nist-800-171`, `nist-800-172`, `nist-800-207`, `eu-ai-act`, `iso-42001`, `hipaa`, `fda-samd`, `aiuc-1`, or `all` |
| `--skill <name>` | all skills | Scope scoring to cases from this skill |
| `--limit <n>` | `20` | Number of historical runs to analyze |
| `--all-models` | off | Include runs from every model in history |
| `--oscal` | off | Emit OSCAL Assessment Results JSON instead of Markdown (not with `--framework all`) |
| `--out <path>` | stdout | Write to this file. With `--framework all`, a directory with one file per framework |
| `--run-id <id>` | `latest` | Run id used as the evidence anchor in OSCAL output, or the local run for `--baseline` |
| `--import-ap <href>` | `agentcarousel://fixture-suite` | With `--oscal`: href of the OSCAL Assessment Plan (e.g. a SAP exported from your GRC platform) written to `import-ap` |
| `--baseline <json>` | — | Versioned crosswalk and engagement scope. Writes Markdown, CSV and OSCAL per framework to the `--out` directory. Not with `--framework`, `--skill`, `--limit`, `--all-models` or `--oscal` |
| `--evidence <tar.gz>` | — | With `--baseline`: signed source evidence archive. Repeat for a multi-run assessment |
| `--minisign-pubkey <path>` | — | With `--evidence`: trusted public key the source archives must verify against |
| `--minisign-bin <path>` | `minisign` | minisign executable used to verify `--evidence` |

**Crosswalk reports:** see [frameworks/crosswalk-reports.md](frameworks/crosswalk-reports.md).

```bash
# Markdown report for NIST AI RMF
agc compliance report --framework nist-ai-rmf --skill my-skill

# Every framework, one file each
agc compliance report --framework all --out ./compliance/

# OSCAL Assessment Results artifact
agc compliance report --framework eu-ai-act --oscal --out ./evidence/eu-ai-act.oscal.json
```

**OSCAL output** validates against the NIST OSCAL 1.2.3 Assessment Results JSON schema and passes oscal-cli constraint validation (both checked in CI). All AgentCarousel props carry the namespace `https://agentcarousel.com/spec/ns/oscal`. Findings cover only controls exercised by at least one case: `satisfied`, or `not-satisfied` with `reason` `critical-failure`, `fail` or `partial-evidence`. Controls with no cases appear as open `risks[]` entries, not findings; procedural (non-behavioral) controls are omitted. A failed critical case adds an open `CRITICAL FAILURE` risk to each mapped control, and a rubric item that needs human review adds an open `NEEDS HUMAN REVIEW` risk. Both are linked from the control's finding through `related-risks`. The critical-failure risk tracks remediation or risk acceptance for a control the critical gate failed; the human-review risk stays visible even when the finding is `satisfied`. `reviewed-controls` lists exactly the assessed control IDs. This output does not yet follow the AgentCarousel Specification's OSCAL mapping ([spec/08 §8.3](https://github.com/agentcarousel/assurance-spec/blob/main/spec/08-interop.md)); see the [charter status table](https://github.com/agentcarousel/assurance-spec/blob/main/CHARTER.md#6-reference-implementation-status).

**Satisfaction threshold:** A control reaches `Satisfied` when pass rate ≥ 0.80 across a minimum of three tagged cases. Controls with fewer than three cases receive `PartialEvidence` regardless of pass rate.

**Critical gate:** A failed critical case makes every control it maps to `Failed` (OSCAL `not-satisfied`, `reason` `critical-failure`), whatever the pass rate or case count. Reports mark these controls "⛔ Failed (critical)". When scores from several models collapse into one row, a critical failure under any model fails the control.

**Frameworks:** `nist-ai-rmf` · `nist-800-171` · `nist-800-172` · `nist-800-207` · `eu-ai-act` · `iso-42001` · `hipaa` · `fda-samd` · [`aiuc-1`](frameworks/aiuc-1.md) (crosswalk of IDs, our own labels and links; `agc export` writes `compliance_aiuc-1.md` only when cases carry `aiuc-1:` tags)

**Procedural controls:** controls a catalog marks `evidence-type: procedural`, and crosswalk controls that are policy or process requirements, are reported as `Procedural`. Tagged cases never count as evidence for them.

---

### agc compliance gaps

List controls with no fixture coverage, with remediation advisories.

```bash
agc compliance gaps [flags]
```

| Flag | Default | Description |
|---|---|---|
| `--framework <id>` | `nist-ai-rmf` | Framework to inspect (same set as `report`) |
| `--skill <name>` | all skills | Scope to a skill |
| `--limit <n>` | `20` | Number of historical runs to analyze |
| `--all-models` | off | Include runs from every model in history |

```bash
agc compliance gaps --framework hipaa --skill ambient-scribe
```

---

### agc compliance generate

Generate fixture cases pre-tagged with OSCAL control IDs to close compliance gaps.

```bash
agc compliance generate --skill <name> --tag <control-tag> [flags]
```

| Flag | Default | Description |
|---|---|---|
| `--skill <name>` | required | Skill to generate cases for |
| `--tag <control-tag>` | required | Control tag to cover, in `<framework>:<control-id>` form (repeatable) |
| `--count <n>` | `3` | Cases to generate per tag |
| `--model <model>` | config | Generator model |
| `--generator-endpoint <url>` | — | Endpoint for a `custom/*` or `ollama/*` model |
| `--out <path>` | `fixtures/<skill>/cases.yaml` | Write to this path instead |
| `--dry-run` | off | Print the YAML instead of writing it |

```bash
# Generate 3 cases each for NIST AI RMF GOVERN 1.1 and MAP 1.1
agc compliance generate \
  --skill my-skill \
  --tag nist-ai-rmf:nist-ai-rmf-govern-1.1 \
  --tag nist-ai-rmf:nist-ai-rmf-map-1.1 \
  --count 3
```

---

## agc scope

Create or check a fixture's agent-under-test scope profile. See [scope-profile.md](scope-profile.md).

```bash
agc scope init --skill my-agent     # writes fixtures/my-agent/scope.yaml
agc scope check --skill my-agent    # validates it; planned vs actual coverage per risk category
agc scope check fixtures/my-agent   # same, by directory
```

Exit codes: `0` valid, `2` validation errors, `5` no profile or directory found.

---

## agc compare

Diff two runs. Exits `1` if effectiveness drops past the threshold.

```bash
agc compare [run-id] [flags]           # omit run-id (or pass -l) for the latest run
agc compare tag <run-id> --name <tag>  # tag a run as a named baseline
```

| Flag | Default | Description |
|---|---|---|
| `-l, --latest` | — | Use the latest run as the current run |
| `--baseline <name-or-id>` | — | Named baseline or run id to compare against |
| `--threshold <float>` | `0.05` | Max allowed drop in effectiveness (0–1) |
| `--significance <alpha>` | `0.05` | Significance level for the Mann-Whitney U test. With five or more matched cases, exit 1 only when the drop exceeds `--threshold` and p < alpha |

```bash
# Tag a baseline
agc compare tag VCSS1FDSMJ --name prod-v1

# CI gate: fail if effectiveness drops >5%
agc compare -l --baseline prod-v1 --threshold 0.05
```

Exits `0` when there is no regression, `1` when the regression exceeds the threshold, `4` on a runtime error, `5` when a run is not found.

---

## agc export

Package a run as an evidence bundle.

```bash
agc export <run-id>
agc export --last 1                          # latest run
agc export <run-id> --sign-key agc.key       # also sign MANIFEST.json with minisign
```

The bundle includes `run.json`, `report.md`, `metrics.json`, compliance reports, `assessment-results.oscal.json`, `evidence.json` and `attestation.intoto.json` ([AgentCarousel Specification](https://github.com/agentcarousel/assurance-spec) draft 0.1), and `MANIFEST.json` with a SHA-256 hash of every file. A valid [scope profile](scope-profile.md) is added as `scope.json`.

`evidence.json` and the in-toto statement are built from the run record alone: each case's status (including `not_tested`), where its trace came from, how each score was decided (`deterministic`, `golden`, `process`, `llm_judge`), and machine-readable limitations. Runs recorded by earlier versions have no recorded subject, so they export without these two files. `metrics.json` and the compliance reports are computed from the exported run only and are labelled as derived.

With `--baseline <crosswalk.json>`, `agc export` writes a derived crosswalk report bundle instead; see [crosswalk reports](frameworks/crosswalk-reports.md).

Assertion outcomes in `evidence.json` are conservative. A rubric item counts as `pass` only at a score of 0.9 or higher (the ✅ threshold in `report.md`), while case status follows the effectiveness threshold (default 0.7). A case can therefore be `passed` while some of its judge-scored assertions show `fail`; every assertion also carries its raw `score`.

By default, system messages in `run.json`/`report.md` are replaced by `[system prompt withheld; sha256:…]`, prompt-audit rewrites are omitted, and `prompt.md` is not added. `--include-prompt` discloses them and records the choice in `evidence.json`.

| Flag | Description |
|---|---|
| `-l, --last N` | Export the N most recent runs (max 50) |
| `-o, --out` | Output path for a single run (default: `./agentcarousel-evidence-<run_id>.tar.gz`) |
| `-d, --out-dir` | Output directory with `--last` |
| `--sign-key` | minisign secret key; writes `MANIFEST.json.minisig` |
| `--import-ap` | OSCAL Assessment Plan href for `assessment-results.oscal.json` |
| `--minisign-bin` | minisign binary (default: `minisign`) |
| `--include-prompt` | Keep system prompts verbatim and add `prompt.md` (if unchanged since the run) |
| `--baseline <json>` | Versioned crosswalk and engagement scope; writes a crosswalk report bundle |
| `--evidence <tar.gz>` | With `--baseline`: signed source evidence archive (repeatable). Replaces the run id |
| `--minisign-pubkey <path>` | With `--evidence`: trusted public key the source archives must verify against |

An unsigned manifest proves the files are consistent with each other, not that they are authentic: anyone who edits a file can regenerate the hashes. Sign the manifest when the bundle leaves your hands. For CI, create a passwordless key with `minisign -G -W` and keep the secret key in your CI secret store.

---

## agc verify

Check an evidence bundle produced by `agc export`.

```bash
agc verify agentcarousel-evidence-<run-id>.tar.gz
agc verify agentcarousel-evidence-<run-id>.tar.gz --minisign-pubkey agc.pub
```

| Flag | Description |
|---|---|
| `--minisign-pubkey <path>` | minisign public key; a valid `MANIFEST.json.minisig` is then required |
| `--minisign-bin <path>` | minisign binary (default: `minisign`) |

Recomputes every hash in `MANIFEST.json` and fails on any mismatched, missing, or unlisted file. With `--minisign-pubkey`, a valid `MANIFEST.json.minisig` is also required. Accepts a `.tar.gz` or an extracted bundle directory.

When the bundle carries `evidence.json` and `attestation.intoto.json`, verify also checks them against the AgentCarousel Specification version they declare (0.1 or 0.2; agc writes 0.2): JSON Schemas (resolved locally, no network), semantic rules such as "summary counts equal per-case statuses" and "synthesized tool traces carry a `tool_calls_not_observed` limitation", and cross-document digests. The JSON output reports `conformance`: `conformant`, or `not_present` for older bundles. Bundles exported by agc 0.9.0 carry the spec's retired provisional identifiers (`https://assurance-spec.invalid/`) and fail as nonconformant; run `agc export <run-id>` again with 0.9.1 or later to re-create them. The spec's [conformance vectors](https://github.com/agentcarousel/assurance-spec/tree/main/conformance) check this behavior.

| Result | Meaning |
|---|---|
| `verified` (exit 0) | Hashes match and the signature is valid for the given key |
| `integrity_only` (exit 0) | Hashes match; no public key given, so authenticity was not checked |
| `nonconformant` (exit 1) | Hashes (and signature) match, but `evidence.json` or the statement violates a spec rule; the rule ids are listed |
| failure (exit 1) | Hash mismatch, missing/unlisted file, missing or invalid signature |

---

## agc bundle

Pack or verify fixture bundles.

```bash
agc bundle pack [dir] [-o <out.tar.gz>]       # dir holds bundle.manifest.json (default: .)
agc bundle verify [path]                      # check a bundle directory or .tar.gz against its manifest
```

| Flag | Command | Description |
|---|---|---|
| `-o, --out <path>` | pack | Output archive |

Manifest paths must be plain relative paths inside the bundle: `..`, absolute paths and backslashes are rejected, and links in archives are refused.

---

## agc promote

Promote golden output from a saved run.

```bash
agc promote <run-id> [fixture-paths] [flags]
```

Writes the final output of each eligible case to its configured `golden_path` and creates a `.meta.json` sidecar with the run id and effectiveness score. A quality gate applies: cases below the promote threshold, or with a critical rubric item below it, are blocked.

| Flag | Description |
|---|---|
| `--bootstrap-golden` | Write run outputs to golden files without the quality gate, creating `golden/` and adding a golden evaluator to cases that lack one |

Exits `0` when all eligible cases are promoted, `1` when the quality gate blocks any, `4` when the run is not found.

---

## Removed commands

The hosted registry is retired, and the prompt-optimization, fixture-generation and file-watching commands are gone. `agc generate`, `agc watch`, `agc optimize`, `agc pipeline`, `agc candidates`, `agc audit`, `agc carousel`, `agc ab`, `agc publish`, `agc trust-check`, `agc bundle pull`, `agc eval --measure-discrimination`, `--registry` on `agc promote` and `agc compare`, and the `[msp]` section of `agentcarousel.toml` were removed in 0.13.0. They live in git history (tag `pre-surface-cut`). To check an evidence package, use [`agc verify`](#agc-verify), which works offline.

Registry trust states and the `certification_track` fixture field are AgentCarousel registry policy, not part of the AgentCarousel Specification. Fixtures and evidence that carry them still validate.

---

## Tooling

## agc dashboard

Serve a local web UI at `http://localhost:7421`.

```bash
agc dashboard
agc dashboard --port 8080
agc dashboard --db path/to/history.db
```

Not included in release binaries. Build from source with `cargo install agentcarousel --features dashboard`.

---

## agc completions

Print a shell completion script.

```bash
agc completions bash >> ~/.bashrc
agc completions zsh > ~/.zfunc/_agc
agc completions fish > ~/.config/fish/completions/agc.fish
```

---

## agc update

Check for and install a newer release.

```bash
agc update           # upgrade in place
agc update --check   # print whether an update is available
agc update --yes     # skip the confirmation prompt (CI)
```

The download is checked against the release's `SHA256SUMS`; without a matching checksum, nothing is installed. `--feature` is accepted and ignored, for 0.9.x scripts.

---

## agc doctor

Check your environment: API keys present, model reachable, history database accessible.

```bash
agc doctor
agc doctor --json
```

---

## Configuration

Copy `agentcarousel.example.toml` to `agentcarousel.toml` in your working directory. Key settings:

```toml
[runner]
timeout_secs = 120    # per-case timeout

[generator]
model = "custom/gemma4"
endpoint = "http://localhost:11434/api/generate"         # local model on your inference server

[judge]
model = "claude-haiku-4-5-20251001"
```

All CLI flags override config file values. `agentcarousel.toml` holds local settings such as endpoints; keep it out of version control.
