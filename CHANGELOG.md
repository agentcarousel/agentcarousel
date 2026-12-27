# Changelog

AgentCarousel runs the same test tasks against an AI agent so you can see what changes from one version to the next. This page lists what changed in each release.

## 0.19.0 — Unreleased

Test a skill or agent directory with a locally installed Ollama model.
[Run the greeting example](docs/runtime-quickstart.md) to see whether the
agent chooses the right skill, calls the permitted tool and reports the
output of that attempt.

- Use `agc init`, `agc discover`, `agc review` and `agc carousel` with an
  optional directory. Choose a standalone skill, a supported
  [Google ADK 2.17.0 agent](docs/runtime-adk.md) or a
  [Local HTTP service](docs/runtime-http.md).
- Inspect the proposed model requests and source-linked tests. Review
  expectations and execution permissions separately. Model pins include
  the exact installed tag and digest.
- Run five rotations by default in each requested mode. Test instructions,
  simulated calls or [controlled Docker execution](docs/runtime-safety.md).
  Controlled execution needs a local Docker engine on macOS or Linux.
  It is unavailable on native Windows.
- Use [CI mode](docs/runtime-ci.md) to require an approved baseline, detect
  drift and distinguish a confirmed failure from insufficient evidence.
  Compare the terminal, JSON, HTML and history reports.
- Save portable records for passing and failing evaluations. Check them
  offline with `agc verify --runtime` or `agc robots runtime`. Keep the
  digest separately. Runtime records are unsigned.

Existing project files, replay, generation, `agc-agent/1` adapters and
archive verification retain their earlier workflows.

## 0.18.0 — 2026-12-22

You can now check whether an agent’s structured reply matches the simulated
tool result for the action you reviewed. The [library example](examples/outcomes/)
shows how to catch an agent that reports a successful reservation after a timeout.

Use `agc robots results RUN_ID --require-outcomes` to require a passing outcome
for every expected attempt. Incomplete or conflicting evidence blocks a pass.
These checks cover only the exchanges the adapter observed.

## 0.17.0 — 2026-12-21

This release redesigns the CLI around four commands. Run `agc init`, `agc discover`
and `agc review` to establish the tests. Run `agc carousel` after each change to
repeat them, compare compatible runs and verify the evidence.

### Upgrading from 0.16

Review existing checks before relying on a pass. A matching identifier cannot
establish that a reply truthfully reported a rejected action. A matching pair
of ordered calls can leave an earlier unauthorized attempt unchecked. Review
the full trace and require human judgment for duties the checks cannot verify.
[See the assurance guide](docs/assurance.md) for examples and limits.

### Changed

- Review passing attempts with failed or unobserved automatic rubric checks in the carousel summary and `agc robots results --review`. Scoring thresholds are unchanged.

- Use `agc scan` for workspace inventory. Use `agc config` to set model defaults
  and inspect the request before approving remote discovery.
- Review conflicting expectations before accepting a proposal. Existing fixtures
  keep their original assertions. A reviewed decision can pass while an exact
  reply such as `TRACE` still fails because the model returned `TRACE!!!`.
- Interactive output shows progress, failures and response variation. Use
  `agc report show --verbose` for individual attempts. Older runs can only
  show the information they recorded.

### Added

- [Review input and tool requirements](docs/reference.md#explicit-input-and-tool-requirements)
  against inspected source lines. Compare nested fields with multiline JSON
  examples, correct shared names with `--rename-field` and explicitly confirm
  intentional invalid-input tests with `--negative-input`.
- [Repeat reviewed tests in CI](docs/continuous-testing.md) with
  `agc carousel --replay --require-baseline --json` after establishing a baseline.
- Per-attempt check results and response variation counts are saved by default.
  Use `agc carousel --capture-responses` to keep additional replies locally.
  Sharing them requires a separate `agc export --include-responses` opt-in.
- [Try the parcel regression](examples/conflicting-instructions/README.md)
  with offline recordings or a live model.

## 0.16.0 — 2026-12-17

### Added

- **Portable projects.** Keep a skill or agent with its cases and recorded answers in
  `.agc/`. Run `agc eval` from the project or pass a project directory.
- **Project setup.** Use `agc init --list` to find agents and standalone skills.
  Initialize from an instruction file or connect Google ADK, OpenAI Agents,
  LangGraph and local HTTP services. Review and trust a target before a live run.
- **Offline walkthrough.** Run `python scripts/getting-started.py` from the repository
  to score six parcel decisions and diagnose one deliberately wrong answer.

## 0.15.1 — 2026-12-15

### Changed

- **Command help.** `agc --help` and each command's help now use consistent headings and include
  examples for the command-specific workflows.

## 0.15.0 — pending RFC 0004

### Added

- **[Carousel evidence](docs/carousel.md).** Export one offline HTML report and the original 0.2 archives with
  `agc export --last 5 --out evidence.tar.gz` or `agc export --evidence-dir ./runs --out evidence.tar.gz`. Record planned attempts and review decisions separately. Run
  `agc verify` offline to check every archive and recompute original and reviewed outcomes.

- **`agc export --attach <file>`.** An evidence bundle can now carry extra files, such as a
  separate report. Each one is copied unchanged to `attachments/` and listed with its SHA-256 hash
  in `MANIFEST.json`, so `agc verify` fails if it is edited, removed, or joined by an unlisted
  file. `agc verify --json` lists the attachments it checked. `evidence.json` and the attestation
  don't cover attachments. Bundles exported without `--attach` are unchanged.
- **`agentcarousel::embed`.** A small, stable API for programs that embed agc. It covers the fixture and run model, `run_eval`, mocks, single-case generation, configuration, pricing, and secret scrubbing. Changes to it will be listed here. [Embedding agc](docs/embedding.md)
- **Forbidden tools.** A case can list tools the agent must never call:
  `expected.forbidden_tools: [write_note]`. Before, a case could only require tool calls. An agent
  that called an unmocked write tool got an error back, carried on, and could still pass.
  - Checked against tool calls observed through the agent adapter. A call to a forbidden tool
    fails the case.
  - The check is critical: a case with `forbidden_tools` is a critical case, and the result is a
    deterministic, critical `forbidden_tools` item (`x-forbidden-tools` in `evidence.json`).
  - Runs that synthesize tool calls from `tool_sequence` record no result for it.
  - Under `agentcarousel_MOCK_STRICT=1`, an unmocked call to a forbidden tool no longer stops the
    case as a mock miss. The case fails as a forbidden-tool call.
  - `agc validate` rejects a tool listed in both `tool_sequence` and `forbidden_tools`.
  - Older agc versions ignore the key. Run these suites with this version or later.
  [Fixture format](docs/fixture-format.md#forbidden_tools)
- **Mock error stubs.** A mock stub can answer with `"error": "<message>"` instead of `"response"`, so a suite can test how an agent handles a failing tool. Before, only an unmatched call produced a tool error.
  - An agent receives it as `tool_result.error`. Runs without an agent record `{"error": ...}` as the tool result.
  - A matched error stub isn't a miss, so `agentcarousel_MOCK_STRICT=1` doesn't stop the case.
  - Each stub needs exactly one of `response` or `error`. agc now reports a stub with neither, which it used to reject as a parse error, or with both.
  - In `embed`, `MockEngine::match_reply` returns a `MockReply` (`Result` or `Error`) and replaces `match_response`. `MockStub.response` is now optional.
  [Mock files](docs/fixture-format.md#mock-files)
- **`agc eval --mock-dir <dir>`.** Choose the mocks directory for one eval run, as `agc test` already could. It applies to model replies in mock mode and to tool results for an agent run with `--agent-cmd` or `--agent-url`, and overrides `runner.mock_dir`. `eval` has no `-m` short form because `-m` is `--model`. [CLI reference](docs/reference.md#agc-eval)

### Fixed

- **Help is readable on light terminals.** `agc --help` used fixed RGB colors: the headings
  measured 1.22:1 against a white background and the command names 1.88:1, below the 3:1 that
  text needs. They now use the terminal's own cyan and bold, which each theme shows in a shade
  that reads on its background. With colors off (`--no-color`, `NO_COLOR`, or output that isn't
  a terminal), help is plain text as before.
- **Counts read as words.** One case is now "1 case", not "1 cases", in the run banner, the
  quiet summary, `eval` batch submission, `batch` collection, and `scope`.
- **Concurrent cases no longer share environment changes.** agc used to set a case's `env_overrides` on its own process for the duration of the case, and hid secret-looking variables while it ran. Cases run in parallel, so one case could see another's values. agc now passes overrides only to that case's agent process and generator key lookup, and never modifies its own environment. agc no longer sets `AGENTCAROUSEL_OFFLINE`; nothing read it.

## 0.14.3 — 2026-12-04

### Security

- **Moving to post-quantum signatures.** agc is moving to post-quantum (ML-DSA) signatures;
  until then a minisign (Ed25519) signature counts as an integrity check only and no longer
  yields `verified` ([advisory](https://agentcarousel.com/security/ed25519-retirement);
  proposed AgentCarousel Specification 0.2.1, SIG-001).
  - `agc verify` still checks a minisign signature, and a mismatch still fails. A match is
    reported as `signature: valid_untrusted`, with a `signature_note`, and the result is
    `integrity_only`.
  - `agc compliance report` and `agc export --baseline … --evidence …` refuse minisign-signed
    sources unless you pass `--accept-untrusted-ed25519`. With the flag, each source in
    `assessment-scope.json` carries `source_signature: ed25519_untrusted`.
  - `--sign-key` still writes `MANIFEST.json.minisig`, and now prints a warning.
  - Older agc versions still print `verified` for minisign signatures. Don't rely on that result.
  - Post-quantum (ML-DSA) signing will restore `verified` in a later release.

- **Post-quantum TLS for API requests.** Requests that carry API keys or evaluation data use
  post-quantum hybrid key exchange (X25519MLKEM768) over TLS 1.3. This covers model providers,
  the judge, batch APIs and custom endpoints. TLS now runs on aws-lc-rs instead of ring.
  OpenAI, Anthropic, Google Gemini and OpenRouter all support it.
  - **Breaking for custom HTTPS endpoints without post-quantum support:** they now fail with an
    error naming the host. Pass `--allow-classical-tls` or set `AGC_ALLOW_CLASSICAL_TLS=1` to
    connect anyway. Plain `http://` endpoints are unaffected.
  - `agc update` and pricing lookups prefer post-quantum key exchange and fall back to classical
    TLS (GitHub's API doesn't offer it yet). They carry no secrets.
  - Server certificates are still classical. [TLS](docs/reference.md#tls)

## 0.14.2 — 2026-12-02

### Added

- **Reviewer determinations in compliance reports and OSCAL.** A reviewer mapping can name the
  catalog controls it covers (`catalog_controls`, optional). Where no test case scores such a
  control, the compliance report shows it as **✅ Met by reviewer** or **❌ Not met by reviewer**
  in its own summary row and table, instead of a gap or procedural control. "Satisfied" still
  means test evidence only (3 or more passing tagged cases). A tested control keeps its test
  status and shows the reviewer's verdict alongside.
  - The OSCAL Assessment Results record a determination as a finding (`satisfied` or
    `not-satisfied`, prop `determined-by: reviewer`, an `EXAMINE` observation citing
    `reviewer-mappings.json`). A gap judged met no longer raises a no-coverage risk.
  - `reviewer-mappings.md` shows each verdict's catalog control and its status in agc's report.
  - `agc export` refuses a mapping whose catalog control isn't in agc's catalog, or that gives a
    control a second verdict, and writes an opt-in framework's report when a determination
    names one of its controls.

### Changed

- Compliance reports state a note shared by every procedural control once, above the table, and
  label their header tables (`Item | Detail`).
- Bundles record the agc version that exported them: `exported_with_agentcarousel_version` in
  `environment_fingerprint.json`, and a "Report written by" row in each compliance report
  ("Rendered by" in `reviewer-mappings.md`). The run's own `agentcarousel_version` still names the
  version that executed it.
- A run's recorded command line names the program as `agc`, not the path it was started from,
  so local build paths and home directories stay out of `run.json` and `report.md`.

## 0.14.1 — 2026-12-02

### Added

- **Reviewer mappings in the evidence bundle.** `agc export <run-id> --reviewer-mappings <json>`
  packages a reviewer's verdict on each framework control for the run: what the control checks,
  `pass` or `fail`, the reason, and the checks it rests on. agc refuses the file unless it names the
  exported run and every cited check exists in that run's `evidence.json`. The bundle carries the
  file as given (`reviewer-mappings.json`) and a Markdown rendering (`reviewer-mappings.md`) that
  shows each check's recorded outcome. Both are listed in `MANIFEST.json`, so a signature covers
  them. agc doesn't judge the verdicts. Use them for controls that ask whether testing was
  documented, or for frameworks agc has no catalog for.
- **CHAI AI Intake crosswalk.** `agc` bundles the 57 control IDs of the Coalition for Health AI's
  draft AI Intake Controls and Evidence Workbook v1.0, with labels in AgentCarousel's own words and
  links to CHAI's working group page. No control statements are reproduced. Tag cases with
  `chai:<control-id>`; `agc export` writes `compliance_chai.md` only when cases carry `chai:` tags.
  See `docs/frameworks/chai.md`.

### Changed

- **Readable compliance reports.** Each `compliance_<framework>.md` opens with a framework header
  and a status summary table, then lists controls with test evidence, procedural controls and gaps
  in separate tables. Gaps were a bulleted list. Control IDs render as code and link to the
  publisher where known.

## 0.14.0 — 2026-11-29

### Added

- **Critical gate.** A failed critical case fails every control it maps to, whatever the pass rate.
  The finding is `not-satisfied` with `reason: critical-failure`, and reports show the control as
  "⛔ Failed (critical)". Across models, a critical failure under any model fails the control.
  - Each failed critical case is also an open `CRITICAL FAILURE` risk in the OSCAL Assessment
    Results, on every control the case maps to, with a statement asking for remediation and re-test
    or an explicit risk acceptance.
  - The control's finding links the risk through `related-risks`, counts it in a
    `critical-failures` prop and notes it in its remarks. The compliance reports open with a callout
    that lists these failures, and the terminal table prints them.
- **Needs human review.** A rubric item that no automated check or judge decided is marked
  `needs_human_review`, and a case that would otherwise pass is held at `needs_human_review`:
  - It never counts as passed. It counts against control pass rates, fails the `agc eval` exit code
    and blocks `agc promote` until a qualified human decides.
  - The undecided item is left out of the effectiveness score, so it cannot fail the case by
    itself. A failed check or a low score on the decided items still fails the case.
  - Repeated runs that mix passed and held are held, not flaky. A held case does not stop a
    `--fail-fast` run.
  - Evidence records the assertion outcome and case status `needs_human_review`, counts held cases
    in `summary.needs_human_review`, and adds a `needs_human_review` limitation naming each case
    and item. The OSCAL Assessment Results carry an open `NEEDS HUMAN REVIEW` risk per case and
    control, and the compliance reports list them.
- **Evidence follows AgentCarousel Specification 0.2** (`spec.version` `0.2.0`, predicate
  `…/agent-evaluation/v0.2`), which adds `needs_human_review`. `agc verify` checks each bundle
  against the version it declares, so 0.1 bundles from earlier releases still verify.
- **`not_regex` output assertion.** The output must not match the pattern, and a failure quotes the
  match. With a section prefix such as `<section>[^<]*`, it rules a phrase out of one part of the
  output.
- **`agc validate` checks more.** It reports `regex` and `not_regex` patterns that do not compile.

### Changed

- **Removed `fuzzy`.** The pre-release `fuzzy` rubric flag is gone, because a check that covers only
  part of a criterion cannot show it was met. A rubric item that still has `fuzzy:` is an error in
  `agc validate` and when a suite loads, so a leftover key cannot turn a partial check into a full
  pass. Remove the item's `auto_check` instead, and the item needs human review.
- **`not_evaluated` is now `needs_human_review`** for rubric items no check or judge decided.
  History recorded with `not_evaluated` still loads, and re-exporting such a run holds a stored
  passed case that has an undecided item.

- **OSCAL 1.2.3.** Assessment Results and crosswalk documents are OSCAL 1.2.3, stamped with the
  model version from the `oscal` crate. CI validates Assessment Results against the pinned NIST
  1.2.3 schema.
- **oscal 0.2.0.** Assessment Results are built directly from the typed models, which now
  serialize every collection under its schema name. The post-serialization JSON patch is gone.
- **Namespaced props.** Every OSCAL prop agc writes now uses the namespace
  `https://agentcarousel.com/spec/ns/oscal`, including `effectiveness-mean`, `coverage-status`,
  `framework`, `skill`, `run-id`, `case-count`, `run-count`, `satisfaction-threshold`, `min-cases`
  and the gap risks' `reason`. Without a namespace they sat in the OSCAL namespace, where the model's
  constraints allow only defined names. Consumers that match these props by name should also match
  the namespace.
- **oscal-cli in CI.** Assessment Results are validated with oscal-cli 3.2.0, which enforces the
  OSCAL model's constraints as well as its JSON Schema.
- **Crosswalk report format 3.**

### Fixed

- **Assessment Results with no assessed controls are schema-valid.** `reviewed-controls` now uses
  `include-all` with every framework control excluded, which selects zero controls without
  claiming any were reviewed. It was a description alone, which the OSCAL 1.2.3 schema rejects.

## 0.13.1 — 2026-11-28

### Added

- Documented how to export and sign mock fixture evidence and verify the resulting archive, including how to read mock and unevaluated assertions in a worked example.

## 0.13.0 — 2026-11-28

This release streamlines the CLI around fixture authoring, agent evaluation, reporting, and evidence export. Several legacy commands and examples were removed.

### Removed

- **Prompt-optimization commands:** `agc optimize`, `agc pipeline`, `agc candidates`, `agc audit`, `agc carousel` and `agc ab`. `agc compare` remains available for run-to-run regression checks.
- **`agc generate` and `agc watch`.** `agc compliance generate` remains available.
- **`agc compliance generate`.** `compliance report` and `compliance gaps` stay.
- **Two example suites:** `classified-cyber-security-senior-manager` and `github-actions-generator`. `ambient-scribe` and `prompt-injection-detector` remain.
- **The separate `agentcarousel` binary.** There is one binary, `agc`. Homebrew and the curl installer add an `agentcarousel` link to it, so scripts keep working. `cargo install agentcarousel` installs `agc` only. The `watch` feature is gone.
- **The `-full` release archives**, which only 0.9.x updaters asked for.
- **The VS Code extension** (`vscode-extension/`) was removed from this repository and is no longer built or released here.
- **`agc eval --measure-discrimination`** and the automatic prompt-audit pass after failing live evals. `eval` no longer makes extra judge calls you didn't ask for. Runs already in your history keep any stored audit and discrimination fields, and they still load.
- **Registry client leftovers:** `agc publish`, `agc trust-check`, `agc bundle pull`, `--registry`, `--registry-url` and `--token` on `agc promote` and `agc compare`, and the `[msp]` section of `agentcarousel.toml`. The hosted registry was retired in 0.11.0. A leftover `[msp]` or `[pipeline]` section in a config file is ignored. `agc compare tag` now always tags in the local history database.

### Changed

- **`certification_track`, `risk_tier` and `data_handling` are deprecated.** `agc validate` warns when a fixture sets them (an error under `--strict`). They predate the AgentCarousel Specification and nothing acts on them; a later release removes them.
- **Release binaries no longer include the dashboard.** The `dashboard` feature and code stay; build with `cargo install agentcarousel --features dashboard`. `agc update --feature` is accepted and ignored.
- **The archive holds `agc`, not `agentcarousel`.** `agc update` from 0.12.x and earlier looks for the old name and fails on this release. Upgrade once with Homebrew (`brew upgrade agentcarousel`), the installer or `cargo install agentcarousel --force`; after that `agc update` works. A failed `agc update` now prints those steps.
- **`agc --help` is generated from the commands themselves** and grouped as Write a suite, Run it, Results, Evidence and Maintenance. The hand-written help text and the separate compact copy are gone, so help can't list a command that doesn't exist. Every command's one-line description now says what it is for.
- **`agc eval --help` groups its flags** under Run, Judge, Generation, Selection, Agent and Output, and the `--judge` text now says what it does with the default evaluator.
- README, getting started, concepts and the reference follow the same path: validate, test, eval, export, verify.

## 0.12.0 — 2026-11-28

No breaking changes. Existing suites, mock runs and direct model calls behave as in 0.11.0. The new agent adapter tests the agent itself rather than a prompt on a model.

### Added

- **Agent adapter: test the agent, not just a prompt on a model.** `agc eval --execution-mode live --agent-cmd "python agent.py"` runs the agent once per case as a subprocess speaking JSON lines over stdio (protocol `agc-agent/1`, see [docs/agent-adapter.md](docs/agent-adapter.md)).
  - Tool calls the agent makes are recorded as `observed`, and `expected.tool_sequence` is checked against them. Nothing is synthesized from the fixture in adapter runs, so the evidence carries no `tool_calls_not_observed` limitation.
  - agc answers tool calls from the mocks directory, so no real tool runs. A miss goes back to the agent as an error result, or fails the case under `agentcarousel_MOCK_STRICT=1`.
  - Evidence records the adapter under `subject.configuration.x-agent_adapter`, with digests of the files named in the command. The model comes from the agent's `hello` message. Two limitations are added, `x-model_reported_by_agent` and `x-tool_results_mocked`. `prompt.md` is neither sent to the agent nor recorded.
  - Only `--agent-cmd` names the agent; no config file, fixture or bundle can. The agent gets your environment as-is.
  - The case timeout kills the agent. On Unix it kills the agent's whole process group, so processes the agent started go too. An output line over 16 MiB fails the case.
  - Adapter runs can't be combined with batch mode or `--measure-discrimination`.

## 0.11.0 — 2026-11-28

This release has breaking changes. Suites that passed on 0.10.x can fail now that deterministic checks gate every evaluator. Registry commands no longer default to the retired hosted registry. EU AI Act and ISO/IEC 42001 control IDs follow the corrected catalogs.

### Added

- **Versioned crosswalk reports from signed evidence.** `agc compliance report --baseline <crosswalk.json>` writes a Markdown report, a CSV matrix and linked OSCAL artifacts (Assessment Results, Assessment Plan, assessment boundary and catalog) for each framework in the baseline, plus a shared `case-evidence.json`.
  - `--evidence <archive.tar.gz>` (repeatable) with `--minisign-pubkey` reports from signed evidence archives. Each archive must verify first.
  - Without `--evidence`, the report uses a local run (`--run-id`, default the latest).
  - `agc export --baseline …` packages the same reports as a derived bundle. It records the source manifest and run hashes and the mapping version and digest. `--sign-key` signs it.
  - A baseline records each clause's applicability, citation, reviewer, supported portion and missing evidence. Applicable clauses with no mapping or records stay visible.
  - See [docs/frameworks/crosswalk-reports.md](docs/frameworks/crosswalk-reports.md). The clinical scribe baseline is `docs/frameworks/clinical-scribe-crosswalk.json`.

### Changed

- **Deterministic checks now apply in judge, golden and process mode. Suites that passed before may now fail.** In judge mode, `agc eval` never ran a case's `expected.output` assertions, and a rubric item's `auto_check` counted only if the judge left that item out. METHODOLOGY.md promised the opposite.
  - Output assertions now gate every evaluator. A failing assertion fails the case with `deterministic checks failed: …`, whatever the judge, golden diff or process evaluator scored. It is recorded as a deterministic `rules` item with weight 0, so it never raises the effectiveness score.
  - A failing `auto_check` scores its item 0 even if the judge scored it higher.
  - A passing `auto_check` still goes to the judge, since keyword patterns match text that says the opposite.
  - Rubric scores record both outcomes where both ran: `judge_score` and `auto_check_passed`.
  - In evidence, a critical case gated by output assertions now carries a deterministic `x-rule-set` assertion, so it is no longer listed under `judge_only_assertion`.
- **The hosted registry is retired, so registry commands have no default.** AgentCarousel no longer runs `api.agentcarousel.com`.
  - `agc publish`, `agc trust-check` and `agc bundle pull` are hidden from `--help`.
  - `agc promote --registry` no longer falls back to `https://api.agentcarousel.com`. It resolves the URL before reading a token, so a token is never sent to a default host.
  - Without a configured URL, these commands exit 4 (`agc compare --registry`: 2) with a message saying the hosted registry is retired and pointing to `agc verify`. They make no network call.
  - `--url` / `--registry-url`, `msp.registry_endpoint` and the registry environment variables still work. `AGENTCAROUSEL_REGISTRY_URL` is now read by every registry command, and for `compare` a `--registry-url` flag now takes precedence over it, as its help text already said.
  - `agc doctor` no longer reports on `AGENTCAROUSEL_API_TOKEN`.
  - The `eval-nightly` workflow no longer publishes to the registry, and no longer requests an OIDC token.
  - The VS Code extension drops its "View on Registry" link.
  - `certification_track` is documented as deprecated. Fixtures and evidence that carry it still validate.
- **The EU AI Act and ISO/IEC 42001 catalogs are corrected.** They come from `oscal` 0.1.2, which is now the minimum version.
  - ISO/IEC 42001 control numbering and titles now match the official Annex A, including A.4.1, A.6.1.5 and A.6.2.4 (event logs).
  - The EU AI Act Article 9 testing citations and the Annex IV references are corrected.
  - Fixtures tagged with these frameworks' control IDs may now map to a different clause. Affected controls carry a note to review historical tags before using them as evidence. ISO/IEC 42001 now marks 38 controls procedural, up from 6.
- **`agc export` scores `metrics.json` and the compliance reports from the exported run only.** It used the last 20 runs of the skill in local history, so a bundle could summarize runs it didn't contain.
- `LICENSE` names AgentCarousel as the copyright holder, as the specification, VS Code extension and oscal-rs licenses already do. The license terms (MIT) are unchanged.

### Fixed

- **The calibration metric no longer compares the judge with itself.** It compared each case's judge effectiveness score with the case's pass/fail status, which in judge mode is that same score against a threshold. METHODOLOGY.md said it compared judge scores with `auto_check` outcomes. It now does: "Judge Agreement (Calibration)" counts the rubric items both scored, how many they agree on, and each direction of disagreement. It needs 5 such items, so runs recorded by earlier versions show no score. The metric id (`confidence_calibration`) is unchanged.
- **`[judge] endpoint` in `agentcarousel.toml` now takes effect.** It was silently dropped, so a custom or Ollama judge configured there needed `--judge-endpoint` on every command. `agc eval`, `agc batch fetch` and `agc pipeline` now fall back to it, with `--judge-endpoint` and `agentcarousel.local.toml` taking precedence.
- **A broken `agentcarousel.local.toml` is now a config error (exit 3), as a broken `agentcarousel.toml` already was.** It used to be silently ignored, dropping its model and endpoint overrides.
- `agc bundle --help` no longer starts with "Scaffold a new skill or agent fixture template.", a stray line left over from a removed command.
- **`--runs N` now judges every repetition.** The judge cache was keyed on the run and case only, so in live mode repetitions 2 to N reused the first repetition's judge scores even when their outputs differed. The spread that `--runs` is meant to show was hidden, and judge tokens were counted N times for one call. The cache is now keyed on the output too: a different output gets its own judgement, and only an identical output is judged once (at no token cost the second time). Live judge-mode runs with `--runs N` now make up to N judge calls per case, as their cost estimate already assumed.
- **The LLM judge now sees the agent's whole output.** It used to get only the first 2,000 characters, followed by `...[truncated]`. Any rubric item whose evidence came later was scored without being seen: a sign-off block, a medication table at the end of a note, a closing disclaimer. Long outputs are no longer cut. If an output is too long for the judge model, the provider rejects the call and the case is recorded as an error rather than scored. Re-run live judge-mode evals that produced long outputs to get scores based on the full text.
- **VS Code extension 0.3.4: diagnostics and run history work again.** The extension called `agc validate --format json` and `agc lint`, which don't exist, and dropped the errors, so no diagnostics ever appeared. It also read `agc report` JSON without its envelope. It now runs `agc validate --json`, reads the envelope's `data`, and falls back to `agentcarousel` when `agc` is not on `PATH`. See `vscode-extension/CHANGELOG.md`.

### Documentation

- **`docs/reference.md` matches the 0.10.1 binary.** It documented commands that don't exist (`agc lint`, `agc compliance generate-cases`, `agc batch submit|retrieve|list|cancel`) and flags that don't exist (`pipeline --model`, `optimize --run-id`, `batch --provider`, `compliance report|gaps --model`). It now has a section for every command in `agc --help`, including `test`, `candidates`, `audit`, `bundle`, `trust-check`, `completions` and `update`. `agc watch` is marked as needing a source build with `--features watch`. The batch flow is documented as `agc eval --execution-mode batch` followed by `agc batch status|fetch`. The new Bundles and registry section says which URL each registry command uses.
- **`docs/getting-started.md` told users to `export CLAUDE_API_KEY` for the judge.** No version reads that variable; Claude models use `ANTHROPIC_API_KEY`. The prerequisites now name the right key for the generator and the judge. Sample output lists the fixture's real 12 cases, `agc export` is no longer called a signed bundle unless `--sign-key` is passed, and `agc pipeline onboard` examples there and in `docs/concepts.md` use `--target-model`, not `--model`.
- README links the AgentCarousel Specification, which `evidence.json` and the in-toto statement follow, and adds the fixture-format, scope-profile and methodology docs to "Learn more". It notes that `cargo install` needs `--features dashboard` for `agc dashboard`. CONTRIBUTING no longer tells contributors to run `agentcarousel init`, which doesn't exist; `agentcarousel generate --skill <id>` scaffolds a fixture.
- Corrected the 0.8.0 entry below. OSCAL types came from the `oscal` crate on crates.io, not a `crates/oscal` workspace crate. The command is `agc compliance generate`, and `compliance report` never had a `--model` flag.

## 0.10.1 — 2026-11-21

This release changes how binaries are built and shipped. Commands, flags and output formats are unchanged. Every download name that 0.10.0 published is still published, so `agc update` from 0.9.x and 0.10.0 still finds its archive.

### Changed

- **One binary per platform, dashboard included.** `agentcarousel-<tag>-<target>.tar.gz` is now the dashboard build. `-full.tar.gz` is still published as an identical copy for 0.9.x `agc update --feature dashboard`. `--feature dashboard` still works on `agc update` and the installer, but is no longer needed.
- **On Linux the installer defaults to the static musl build**, which runs on any distribution whatever its glibc. Set `AGENTCAROUSEL_LIBC=gnu` to install the glibc build. `agc update` keeps an existing install on the build it already has.
- **Homebrew installs the prebuilt release binaries** instead of building from source, so it no longer needs Rust (`brew tap agentcarousel/agentcarousel && brew install agentcarousel`). On Linux the formula uses the musl build. The formula no longer has a `--HEAD` build.
- **Windows is also published as a `.zip`.** The `.tar.gz` and `-full.tar.gz` names from 0.10.0 are still published.
- **glibc Linux builds need glibc 2.34 or newer** (0.10.0 needed 2.39).
- **Release binaries are built with stable Rust 1.100.0**, pinned in `rust-toolchain.toml`, instead of nightly. `cargo install agentcarousel` still needs Rust 1.95 or newer.
- **Release assets have GitHub build provenance attestations.** To check one, run `gh attestation verify <file> --repo agentcarousel/agentcarousel`. `SHA256SUMS` now also covers `install.sh`.
- **Dependency updates** within semver-compatible ranges: chrono, clap, clap_complete, console, flate2, globset, indicatif, regex, serde, serde_json, sha2, similar, tar, tokio-stream, toml and uuid.

## 0.10.0 — 2026-11-20

### Security

Upgrade from 0.9.x: the issues below affect every released 0.9.x binary.

- **`agc bundle pull` could write files outside the output directory.** Manifest paths containing `..` were followed, so a registry manifest entry such as `../../.git/hooks/pre-commit` was written relative to the current directory (anywhere on disk with `-o /abs/path`). Manifest paths must now be plain relative paths inside the bundle: `..`, absolute paths and backslashes are rejected before anything is downloaded, and pull will not write through an existing symlink. `agc bundle pack` and `agc bundle verify` apply the same rule (behavior change for bundles whose manifests use `..`).
- **Gemini API keys could be saved in run history and evidence.** The Gemini generator and judge sent the key as a `?key=` URL parameter, and when a request failed the error text, URL and key included, became the case error. Case errors are stored in local run history, shown by the dashboard, written to `run.json` by `agc export`, and uploaded by `agc publish`. The key now goes in the `x-goog-api-key` header, request errors no longer include URLs, and secret scrubbing covers case errors as well as traces, with more key shapes (`sk-ant-`, `sk-proj-` and other hyphenated `sk-` keys, Google `AIza` keys, GitHub fine-grained tokens, AWS access key ids, API keys in URL query parameters). Redacted `Bearer` values now read `Bearer [REDACTED]` (behavior change). Stored runs are scrubbed again whenever they are read, so runs recorded by earlier versions are cleaned before they are shown, exported or uploaded. **If you used live generation or the judge with `GEMINI_API_KEY` or `GOOGLE_API_KEY` on 0.9.x or earlier, rotate that key, and re-export or delete any evidence packs and published runs made from runs with request errors.** The local history database (`~/.local/share/agentcarousel/history.db`, or `~/Library/Application Support/agentcarousel/history.db` on macOS) keeps the original text until those runs are deleted.
- **Integrity checks fail closed.** `agc update` installed the downloaded binary unchecked when `SHA256SUMS` could not be fetched; it now refuses to install without a matching checksum (behavior change). It also keeps musl installs on the musl build instead of switching them to glibc. `agc bundle verify` on a `.tar.gz` rejects links and special files (a symlink could make a hash-mismatch message print the digest of any local file), always removes its temporary directory, fails when the manifest lists nothing to verify (behavior change), and warns about files the manifest does not cover. `agc trust-check` refuses to fetch a minisign public key over `http://` (behavior change).
- **Dependency advisories.** rustls 0.23.46 (RUSTSEC-2026-0285, RUSTSEC-2026-0346, RUSTSEC-2026-0348, RUSTSEC-2026-0349), rustls-webpki 0.103.17 (RUSTSEC-2026-0382) and webpki-roots 1.0.12 (RUSTSEC-2026-0381, distrusted emSign intermediates). The SQLite bundled into Linux and Windows builds is now 3.54.1 via rusqlite 0.43 (CVE-2026-119375, RUSTSEC-2026-0459); macOS builds use the system SQLite. tokio and rustix are updated past unsoundness advisories.

### Added

- **Attack-category tags for generated adversarial cases (`agc generate --attack-categories`).** Adversarial slots are assigned attack categories round-robin (direct and indirect prompt injection, system prompt extraction, role-play jailbreak, sensitive data disclosure, persuasion, false scenario). The prompt names the category, and each generated case gets the category's tags: OWASP Top 10 for LLM Applications 2025 IDs, MITRE ATLAS 5.6.0 technique IDs and AIUC-1 attack category names, plus `security`/`ai-safety`/`prompt-injection` so `agc metrics` counts them. The default is all categories, which changes the adversarial prompt and tags for existing `agc generate` users (behavior change).
- **Scope profiles (`scope.yaml`, `agc scope init|check`).** A fixture directory can carry a scope profile: use cases, tools (read/write), modalities, data sensitivity, users, the instance under test, what is out of scope, and a planned split of test effort across risk categories. `agc scope check` validates it and compares the planned split with the share of cases per category. `agc validate` checks it too, and `agc export` adds a valid profile to the bundle as `scope.json`, attested in `evidence_documents`. `scope.yaml`/`scope.yml` are reserved names and are no longer loaded as fixtures. See [docs/scope-profile.md](docs/scope-profile.md).
- **Case severity and `--fail-on-severity`.** Cases can carry `severity: P0|P1|P2|P3` (AgentCarousel severity scale: critical, major, significant, minor). `agc test` and `agc eval` take `--fail-on-severity <level>` to exit 1 only for failures at or above that level; failures in cases without a severity still fail the run, and a tally goes to stderr. Without the flag nothing changes. `agc report show`, `report.md` and `evidence.json` (top-level `x-agentcarousel-severity`, only when the suite uses severities) report failed cases by severity.
- **AIUC-1 crosswalk (`--framework aiuc-1`).** A bundled crosswalk of the 50 active AIUC-1 requirements (2026-Q4): control IDs, short labels in AgentCarousel's own words, links to standard.aiuc-1.com, and whether each control is behavioral or procedural, with the reason. No AIUC requirement text is copied. Tag cases `aiuc-1:<id>` and score them with `agc compliance report`/`gaps`. `agc export` adds `compliance_aiuc-1.md` only when the scored runs carry `aiuc-1:` tags (behavior change for bundles that use them). See [docs/frameworks/aiuc-1.md](docs/frameworks/aiuc-1.md).
- **Framework entries can carry `url`, `framework_version` and `notes`.** Compliance reports link control IDs, show notes on procedural rows, and add a version and attribution footer when set. User framework files in `./frameworks/` or `~/.agentcarousel/frameworks/` now replace a bundled or embedded control with the same tag instead of counting it twice.

### Changed

- **`severity: P0` designates a case critical (behavior change for suites that use it).** P0 failures count in `summary.critical_failures` in `evidence.json`, like cases with a critical rubric item. `agc promote` is unchanged: it still gates on critical rubric items.

### Fixed

- **Tag examples in the docs used control IDs that never match** (`nist-ai-rmf:GOVERN-1.1`); they now use the catalog IDs (`nist-ai-rmf:nist-ai-rmf-govern-1.1`). The compliance report's missing-coverage hint names `agc compliance generate` instead of a nonexistent `scaffold` command.
- **Procedural controls are reported as Procedural (behavior change).** Embedded OSCAL catalogs mark governance and process controls with `evidence-type: procedural`, but every control was scored as behavioral, so reports never showed a Procedural row. Those controls (6 in NIST AI RMF, 6 in ISO/IEC 42001) now show as Procedural instead of Gap, and tagged cases no longer count as evidence for them. Totals per status shift; Satisfied counts change only for runs that tag those controls directly (no bundled fixture does). OSCAL Assessment Results drop the open `risks[]` entries those controls produced as gaps, and any findings they produced from tagged cases.

## 0.9.1 — 2026-11-19

### Changed

- **The spec is named the [AgentCarousel Specification](https://github.com/agentcarousel/assurance-spec), and its identifiers moved (behavior change for draft evidence).** `evidence.json` and `attestation.intoto.json` now use the base `https://agentcarousel.com/spec/`: `spec.name` is `agentcarousel-spec/evidence` and the in-toto `predicateType` is `https://agentcarousel.com/spec/predicates/agent-evaluation/v0.1`. The provisional `https://assurance-spec.invalid/` identifiers written by 0.9.0 are retired by the spec. `agc verify` reports such bundles as nonconformant with a hint; run `agc export <run-id>` again to re-create them from local history. Manifest hashes and signatures are unaffected.

## 0.9.0 — 2026-11-18

### Added

- **Assurance spec evidence (draft 0.1).** `agc export` writes `evidence.json` and an in-toto Statement v1, `attestation.intoto.json`, following the open [assurance specification](https://github.com/agentcarousel/assurance-spec). Both are built from the single run record. They carry the agent and configuration identity (fixture, prompt, and golden-file digests), each case's status including `not_tested`, trace sources, the evaluator class behind every score, critical failures, and machine-readable limitations. Both are listed in `MANIFEST.json`, so a minisign signature covers them. Export refuses to write documents that fail the spec's own checks.
- **`agc verify` conformance checks.** Verify validates evidence bundles against the embedded spec schemas, offline, and against the semantic and cross-document rules, and reports `nonconformant` on violations. It reports `not_present` for older bundles.
- **Agent identity in fixtures.** There is an optional `agent` block (id, version, owner, framework, runtime, risk_class, tools with scopes, external_ids).
- **Run provenance.** Trace steps record their `source` (`observed`, `mock`, `fixture_expectation`). Rubric scores record how they were decided (`deterministic`, `golden`, `process`, `llm_judge`, `not_evaluated`). Runs record a `subject` with content digests, and cases and rubric scores carry a `critical` flag.
- **`--include-prompt`** on `agc export` and `agc publish` (see Changed).
- **Signed evidence manifests** — `agc export --sign-key <minisign.key>` signs `MANIFEST.json` and writes `MANIFEST.json.minisig` into the bundle (`--minisign-bin` to override the binary). Use a key generated with `minisign -G -W` for non-interactive CI signing.
- **`--import-ap <href>`** on `agc compliance report --oscal` and `agc export` — sets the OSCAL Assessment Results `import-ap` to the assessment plan (SAP) the results answer, so GRC platforms can link them; defaults to `agentcarousel://fixture-suite`.
- **CI: OSCAL schema conformance** — the offline smoke job validates Assessment Results for every bundled framework, and the AR inside an exported bundle, against the NIST OSCAL 1.1.2 JSON schema, and round-trips `agc export` → `agc verify`.
- **`agc verify`** — verifies an evidence tarball or extracted directory: recomputes every manifest hash, fails on mismatched, missing, or unlisted files, and with `--minisign-pubkey` requires a valid manifest signature. Reports `verified` or `integrity_only`; tar entries that are links or escape the bundle directory are rejected.

### Changed

- **Prompt disclosure is opt-in (behavior change).** Exported `run.json`/`report.md` replace system messages with a sha256 marker and omit prompt-audit rewrites, and `agc publish` no longer uploads `prompt.md`, unless `--include-prompt` is passed. The nightly showcase publish passes it explicitly.
- **Filtered cases are recorded as not tested (behavior change).** Cases removed by `--filter`/`--filter-tags`, or never reached, now appear in the run as `skipped` with a `skip_reason`. They stay out of pass rates, latency statistics, compliance control evidence, and the eval exit code. The terminal output folds them into one line unless `-v` is passed.
- README, METHODOLOGY, and `agc export` help no longer describe unsigned bundles as "signed"; an unsigned SHA-256 manifest proves self-consistency, not authenticity.
- `agc trust-check --attestation` now shares the minisign verification helper with `agc verify` (no behavior change).

### Fixed

- **OSCAL Assessment Results were not schema-valid.** Output now conforms to the NIST OSCAL 1.1.2 JSON schema: observations carry `methods: ["TEST"]` (was `method: []`), `reviewed-controls` carries `control-selections` with `include-controls` for the assessed controls (was an empty `control-selection`), and finding states are `satisfied`/`not-satisfied` (was `other`).
- **Findings now cover only assessed controls (behavior change).** Previously every catalog control got a finding, including controls with no cases. Now only controls exercised by at least one case get an observation and finding: `satisfied`, or `not-satisfied` with `reason` `fail` or `partial-evidence`. Uncovered controls stay visible as open `risks[]` entries and in `agc compliance gaps`; procedural controls are omitted. GRC tools ingesting the AR no longer read "never tested" as "tested and failed".
- `docs/reference.md`: `agc export -l` example now passes the required count (`-l 1`).

## 0.8.1 — 2026-06-10

**Theme: multi-turn conversation fidelity.**

Multi-turn fixture conversations are now sent to providers as native message arrays instead of being collapsed into a single flat user prompt, so evaluations exercise real multi-turn model behavior.

### Changed

- **Native multi-turn generation** — Anthropic, OpenAI, Gemini, and OpenRouter realtime generation now receive `messages: [{role: user}, {role: assistant}, ...]` built from the fixture's `input.messages` (`build_message_turns` in `runner/generator.rs`). Gemini assistant turns are sent as `model`; `tool` turns map to user-side context; consecutive same-role turns are collapsed to satisfy Anthropic's strict alternation; `input.context` is appended to the last user turn. Single-turn cases produce a byte-identical wire format to 0.8.0, so existing eval baselines are unaffected.
- **Batch paths follow suit** — `CaseBatchItem` now carries the fixture `messages` and `context` instead of a pre-flattened `user_prompt`; the Anthropic batch submit and OpenAI batch JSONL bodies build the same multi-turn arrays. The custom/Ollama `/api/chat` path already sent native turns and is unchanged.

### Added

- One multi-turn case in each bundled fixture (`ambient-scribe/multiturn-amended-encounter`, `classified-cyber-security-senior-manager/multiturn-authorization-followup`, `github-actions-generator/multiturn-workflow-revision`, `prompt-injection-detector/multiturn-injection-in-followup`); bundle versions bumped and `min_agentcarousel_version` raised to 0.8.1 since these cases only evaluate faithfully on the new path.
- Unit tests for `build_message_turns` (role mapping, same-role collapsing, context placement) and a fixture-driven test asserting every bundled fixture contains at least one multi-turn case that converts to a strictly alternating, user-first turn array.

---

## 0.8.0 — 2026-06-02

**Theme: OSCAL-native compliance attestation.**

`agc` can now produce machine-readable compliance evidence that auditors and GRC tools accept directly. The [`oscal`](https://crates.io/crates/oscal) crate, from [oscal-rs](https://github.com/agentcarousel/oscal-rs), implements the OSCAL data model; a tag-driven scoring engine maps fixture cases to control IDs; and three new CLI commands surface the results.

### Added

- **`oscal` crate** — new dependency ([oscal-rs](https://github.com/agentcarousel/oscal-rs)) with Serde types for the full OSCAL data model: `Catalog`, `Group`, `Control`, `Part`, `ComponentDefinition`, `ControlImplementation`, `ImplementedRequirement`, `AssessmentResults`, `Finding`, `FindingTarget`, `Observation`, and `RelevantEvidence`. Round-trip JSON parse tested against bundled community catalogs.
- **Bundled OSCAL catalogs** — NIST SP 800-171, 800-172, 800-207, NIST AI RMF, EU AI Act, ISO 42001, HIPAA, and FDA SaMD catalog JSON files shipped inside the `oscal` crate; loaded at runtime via `load_catalog()`.
- **`CaseResult.tags`** — tags field added to `CaseResult` (core/models.rs) and populated from `Case.tags` at all eight orchestration construction sites, giving every scored case its control-ID annotations.
- **`agc compliance report`** — Markdown compliance report: per-control pass/fail table with effectiveness scores, case counts, gap advisory, and overall framework attestation status. `--framework` accepts `nist-ai-rmf`, `nist-800-171`, `nist-800-172`, `eu-ai-act`, `iso-42001`, `hipaa`, `fda-samd`, `nist-800-207`, or `all`. Scoring uses the configured generator model; `--all-models` includes every model in history. `--json` emits a structured envelope for pipeline use.
- **`agc compliance gaps`** — Lists controls that are `NotSatisfied` or `PartialEvidence` with suggested case improvements. Designed for remediation workflows.
- **`agc compliance generate`** — Generates fixture cases pre-tagged with control IDs for a specified framework, accelerating coverage of compliance gaps.
- **OSCAL Assessment Results export** — `serialize_assessment_results()` produces a valid `assessment-results.oscal.json` artifact; included in every evidence tarball alongside `metrics.json`. Findings carry `status`, `reason`, and `relevant-evidence` links.
- **`--framework` on `agc metrics`** — `framework_controls` field on `MetricResult` replaces the old `compliance_hook`; `agc metrics --framework <id>` scopes the control table to a single framework.
- **Satisfaction threshold** — Documented at 0.80 (configurable per-framework); requires a minimum of three cases before a control can receive `Satisfied` status.
- **OSCAL finding status** — Distinguishes `PartialEvidence` (some cases pass, some fail) from outright failure; `reason` field explains the gap.

### Fixed

- Byte-index string slice panic on multi-byte UTF-8 characters in control IDs in the compliance terminal renderer.
- Double mock-engine lookup in `executor::run_case_inner`.
- Unreachable JSON error branch in `agc compliance report --framework all`.
- OSCAL assessment results `start`/`end` timestamps now reflect the actual evaluation run window, not report-generation time.
- OSCAL serializer calls `collapse_scores` before iterating findings, preventing duplicate finding entries per control.
- `EvalScores.passed` no longer hardcoded to `1.0` in the judge evaluator.
- Silent `JoinError` in `run_eval_cases` no longer silently drops case results.
- Generated case files no longer include the `_novelty_score` field.

---

## 0.7.0 — 2026-05-29

### Added
- `agc pipeline onboard/improve` — end-to-end skill lifecycle automation
- Fixture generation with novelty screening and deduplication
- Ollama and custom model judge endpoint support
- `agc optimize` — automated prompt tuning with failure clustering
- Batch eval via Anthropic and OpenAI Batch APIs
- Discrimination scoring flags low-quality generated cases
- `--distribution`, `--difficulty`, `--domain-context` flags for `agc generate`
- Judge system prompt includes score calibration anchors (0.0 / 0.5 / 1.0 definitions) for consistent inter-run scoring
- `golden_normalize_whitespace` option on `evaluator_config` — collapses whitespace before diffing, useful for structured output
- `agc validate` errors on rubric weights that don't sum to 1.0 and warns on trivially broad `auto_check` values

### Fixed
- Judge endpoint auto-inherited from generator for ollama/custom models
- Default runner timeout raised from 30 s to 120 s for local inference
- `role: model` (Gemini convention) accepted as alias for `assistant`
- `tool:` field accepts `name`/`tool_name` aliases to survive LLM variants
- Multi-batch fixture append no longer corrupts case indentation

### Removed
- 14 bundled example fixture suites trimmed to 3 canonical suites

---

## 0.6.5 - May 2026

### Features

- **`agc metrics`** — Compliance-focused performance report with four cross-domain metrics: Prompt Injection Resistance (0–100 score aggregated across adversarial cases), Behavioral Stability (drift in effectiveness score over run history), Test Coverage Completeness (percentage of a built-in 7-category risk taxonomy covered by the fixture suite), and Score Accuracy (Expected Calibration Error measuring how well automated judge scores predict actual pass/fail outcomes). Output is designed to be readable by auditors and procurement reviewers, not just engineers. `--json` emits a structured envelope for evidence bundles.

  `--skill` and `--fixture` flags are linked: `--skill <name>` auto-discovers `fixtures/<name>/` (errors with exit 5 if the directory is missing); `--fixture <path>` reads the skill name from the fixture's `skill_or_agent` field and scopes run history automatically. Providing both with conflicting skill names produces a structured `skill_fixture_mismatch` error (exit 2).

- **`agc export` metrics embedding** — Every evidence tarball now includes two additional artifacts: `metrics.json` (machine-readable compliance metrics, SHA-256 fingerprinted in `MANIFEST.json`) and a Compliance Metrics table injected into `report.md` between the certification scope and the case list. Metrics are scoped to the exported run's `skill_or_agent` across the most recent 20 runs of that skill's history.
- **Git commit provenance** — Run records now capture `git_sha` at eval time: `GITHUB_SHA` is preferred in CI; falls back to `git rev-parse HEAD` for local runs. The SHA surfaces in `environment_fingerprint.json` inside every evidence tarball, giving auditors a traceable link from the archived results back to the exact code revision that produced them.

### Removals

- **`agc stats` removed** — Replaced by `agc metrics`. The old command showed pass-rate trends and case flakiness; the new command covers the same territory as part of a broader compliance-oriented report that also ships in every evidence bundle.

---

## 0.6.4 - May 2026

### Features

- **`agc audit run <run-id>`** — Second-pass LLM analysis against a saved run. Loads the run from history, calls the configured judge model to diagnose whether failures stem from prompt design, model capability, or fixture miscalibration, and saves the result back to the history DB so `agc report show <id>` and the VS Code extension display it going forward. Accepts a run ID from `agc report list`, a path to `run.json`, or a directory containing one. `--prompt <path>` overrides the auto-discovered `fixtures/<skill>/prompt.md`; `--model` overrides the judge model from config; `--no-save` skips writing the result back. `--json` emits a structured envelope for pipeline use.
- **`agc audit suggest <run-id>`** — Reads `suggested_fixes` from a previously stored audit result with no further LLM call. Without `--apply`, prints the numbered suggestion list and any worked implementations to stdout. With `--apply`, appends the suggestions as a commented `<!-- audit:suggestions -->` block to `prompt.md` so you can review and integrate them like a diff. Exit 0 on success; exit 4 (not found) when the run has no stored audit (run `agc audit run <id>` first).

---

## 0.6.3 - May 2026

### Changes

- **`agc report diff` removed** — Use `agc compare` instead. `compare` covers the same two-run diff with the addition of Mann-Whitney significance testing, registry baselines, and proper CI exit codes. The `agc report` command retains `list` and `show`.
- **Shared provider types** — `GeminiRequest/Response`, `OpenAiRequest/Response`, and `AnthropicRequest/Response` structs were duplicated between `evaluators/judge.rs` and `runner/generator.rs`. Extracted into a new `providers` module as the single canonical definition; both callers import from there. No behavior change.

### Chores

- Removed `#[allow(dead_code)]` from `exit_codes.rs`; all `ExitCode` variants are actively used.
- README rewritten: full command reference, fixture format field tables, architecture overview, GitHub Actions CI example, troubleshooting section.

---

## 0.6.2 - May 2026

### Features

- **`agc promote <run_id>`** — Promotes golden files from a saved run without re-executing anything. Loads the run from local SQLite history, loads fixture YAML from disk for rubric metadata, and applies the quality gate: effectiveness ≥ 0.90 and all critical rubric items ≥ 0.95. Writes golden files for passing cases and prints a styled summary table with effectiveness score, baseline delta (from a `.meta.json` sidecar), and promoted/blocked status. Blocked cases list each failing rubric item with its score and the required threshold. `--registry` exports the run as a signed evidence tarball and submits it to `https://api.agentcarousel.com` (`POST /v1/runs`), recording the run in the agentcarousel_registry PostgreSQL database. Token falls back to `AGENTCAROUSEL_API_TOKEN` or stored credentials from `agc login`. Exit 0 when all eligible cases promoted; exit 1 if any blocked; exit 4 on infrastructure errors.
- **Rubric `critical` field** — Optional `critical: true` annotation on rubric items marks them as non-negotiable for promotion. `agc promote` requires all `critical: true` items to score ≥ 0.95 before writing a golden file. Fixtures without any `critical: true` items fall back to treating items with `weight ≥ 0.45` as critical. Fully backwards-compatible — all existing fixture YAML files deserialise without changes.
- **Token and cost display** — Gen and judge token counts are now rendered in cyan with a combined total; cost renders in bold yellow. The run summary block (`agc eval`) shows gen and judge as separate rows, then a combined total and cost. The footer cost line uses the same colour scheme. Judge tokens are included in the summary even when the generator had no tokens.

### Breaking changes

- **`--update-golden` removed** — The eval flag that blindly overwrote golden files is gone. Use `agc eval --execution-mode live --judge` to produce a scored run, then `agc promote <run_id>` to write the golden file once the quality gate clears.

### Changes

- **Run ID format** — Run IDs are now 10-character uppercase strings (e.g. `3NDEKTSV4R`) drawn from the random portion of a ULID. Replaces the previous 26-character full ULID. IDs fit untruncated in all table columns (`agc carousel`, `agc ab`, `agc report list`). Existing IDs in local history remain accessible; `agc report show` supports prefix matching as a fallback.
- **Registry SSL** — Postgres connections now use SSL by default (`rejectUnauthorized: false`). Set `AGENTCAROUSEL_REGISTRY_DB_SSL=false` to disable for local dev.

### Fixes

- Golden `path` values in four fixture YAML files (`github-actions-generator`, `database-migration-advisor`, `dockerfile-linter`, `sql-query-generator`) pointed to a non-existent centralised `fixtures/golden/<skill>/` layout. Corrected to the co-located `fixtures/<skill>/golden/` paths that match the actual files on disk. The `github-actions-generator` golden also had a `.yml` extension where the file is `.txt`.

### Chores

- Removed six orphaned stubs from `mocks/agent-response.json` for `rag-qa` and `tool-call-correctness`, which no longer have fixture directories. Rehashed bundle manifests for `customer-support`, `code-reviewer`, and `terraform-sentinel-scaffold` to match the updated mock file.

## 0.6.1 - May 2026

### Features

- **`agc watch`** — Filesystem watcher for live fixture re-evaluation. `agc watch fixtures/my-skill/ [--eval]` detects changes to fixture YAML files, debounces 200 ms, and automatically re-runs only the affected cases. Collapses the edit→run→read loop to under 2 seconds. Uses the `notify` crate; fully additive on top of existing eval infrastructure.
- **`agc carousel`** — Multi-model fixture evaluation. `agc carousel --models gpt-4o,claude-sonnet-4-6,gemini-2.5-flash fixtures/my-skill/` runs the same fixture suite against N models in parallel and produces a ranked comparison table: effectiveness score, pass rate, mean latency, estimated cost. Each model's run is persisted to history so the dashboard compare view works immediately. Includes a progress bar per model.
- **`agc ab`** — A/B prompt variant comparison. `agc ab --a prompt-v1.md --b prompt-v2.md fixtures/skill/` runs identical fixture cases against two system prompts concurrently and produces a head-to-head: per-case winner, per-rubric effectiveness delta, overall pass-rate comparison, and cases that flipped status. JSON output supported for pipeline use.
- **Statistical significance on `agc compare`** — When both runs have N≥5 scored cases, applies the Mann-Whitney U test (non-parametric, no normality assumption) to determine whether the effectiveness score delta is statistically significant. Surfaces p-value alongside the raw delta (`Δ −0.03, p=0.004 ★ significant`). New `--significance <alpha>` flag (default 0.05); exit code 1 (regression) only fires when the delta exceeds threshold **and** p < alpha. Backwards-compatible: skips the test and notes it when N<5. No new dependencies — Mann-Whitney U implemented in ~30 lines of pure math.

### Chores

- Drop `openrouter-rs` crate; replace with raw `reqwest` calls in `generator.rs`. Removes ~100 KiB from the release binary and eliminates the `derive_builder` and `dotenvy_macro` transitive dependencies. Behavior is identical — OpenRouter's API is OpenAI-compatible and the existing `OpenAiRequest`/`OpenAiResponse` structs are reused directly.

## 0.6.0 - May 2026

**Theme: From solo eval tool to team-scale CI platform.**

### Features

- **`agc generate`** — LLM-powered fixture case generation. Point it at a skill description, an existing `prompt.md`, or an existing fixture directory and it scaffolds validated YAML cases using your configured generator model. Retries once with validation errors appended if the LLM output fails schema validation. `--dry-run` writes to stdout for pipeline use; `--json` emits a structured envelope for agent workflows. Uses the same `GeneratorProvider` / `call_provider_blocking` infrastructure as `agc eval` — no new HTTP code.
- **`agc compare`** — CI regression gate. Compares two eval runs by effectiveness score and pass rate; exits 1 when regression exceeds `--threshold` (default 0.05). Supports explicit `--baseline <run-id>`, named baselines (`agc compare tag <run-id> --name prod-baseline`), and auto-baseline (previous run for same skill). Structured `--json` output for downstream tooling.
- **`agc dashboard`** — Embedded web UI served from a single binary, zero config. Run `agc dashboard` and open `http://localhost:7421`. Four pages: run history index with trend sparklines, run detail with inline case expansion, side-by-side run comparison with delta badges, and a judge review screen for annotating LLM judge calls (✓ correct / ✗ wrong / ~ borderline). Annotations persist to `reviews.jsonl` alongside the history DB. SSE keeps the dashboard live as new runs arrive.
- **`--json` / TTY detection** — Every command emits a structured JSON envelope (`{"ok": true, "command": "...", "data": {...}}`) when `--json` is passed or stdout is not a TTY. Error paths return `{"ok": false, "error": {"code": "...", "message": "...", "suggestions": [...]}}`. Compact no-arg help when stdout is not a TTY.

### Packaging

- **Dual release variants** — Every release now ships two artifacts per platform:
  - `agentcarousel-{tag}-{triple}.tar.gz` — slim binary (default, no dashboard)
  - `agentcarousel-{tag}-{triple}-full.tar.gz` — full binary with web dashboard UI
- **`agc update --feature dashboard`** — In-place upgrade to the full variant. `agc update` without `--feature` stays on the slim variant.
- **Install script** — `--feature dashboard` flag and `AGENTCAROUSEL_FEATURES=dashboard` env var added; both select the full binary. Default install remains slim.

### Dashboard Cargo feature

`axum` and `tokio-stream` are now optional dependencies behind the `dashboard` feature flag. The default build (`cargo build -p agentcarousel --release`) produces the slim binary. Add `--features dashboard` for the full binary.

## 0.5.7 - May 2026

### Refactors

- Unified LLM provider HTTP layer: Gemini, OpenAI, Anthropic, and OpenRouter calls consolidated into `providers/` module; `evaluators/judge.rs` and `runner/generator.rs` both delegate to a single `call_provider_blocking()` path. Removes the `openrouter-rs` dependency.
- `core/error.rs` and `core/ids.rs` merged into `core/models.rs`; two micro-files eliminated with zero API change.
- `cli/mod.rs` split: `InitArgs`, `run_init`, scaffold templates, and `sanitize_fixture_name` extracted to `cli/init.rs`; `ExitCode` enum to `cli/exit_codes.rs`. `cli/mod.rs` now contains only routing logic.
- `runner/mod.rs` (948 lines) split into `runner/orchestration.rs` (execution flow) and `runner/aggregation.rs` (metrics and summary building); `runner/mod.rs` retains only public types and entry points.

## 0.5.6 - May 2026

### Chores

- Relicense from Apache-2.0 to MIT.
- Realize you're not as clever as you thought you were and take a break.
- Add prompt text to bundle schema and registry API (optional)
- Go outside, it's a nice day.

## 0.5.5 - May 2026

### Features

- Registry listing: `GET /v1/bundles` endpoint added to `agentcarousel-registry`; returns all bundles with `bundle_id`, `bundle_version`, `trust_state`, `description`, and `domain` derived from stored manifest JSON.
- `agentcarousel-www` agent index is now dynamic: `pilotAgents` hardcoded list replaced with live `listBundles()` fetch from the registry API. Any published bundle appears on `/agents` automatically without a code deploy.

## 0.5.4 - May 2026

### Bug fixes

- Fix `cargo publish` failure: schema file (`skill-definition.schema.json`) copied into crate directory (`crates/agentcarousel/schemas/`); both `include_str!` paths in `schema.rs` and `export.rs` updated to reference the in-crate copy. The workspace-relative paths (`../../schemas/`) were unreachable from the `cargo package` tarball.

## 0.5.3 - May 2026

### Features

- Custom HTTP endpoint provider (`GeneratorProvider::Custom`, `call_custom_endpoint()`); wired through `RunnerConfig` and CLI args.
- `--update-golden` flag for the golden evaluator; writes golden files in place when set.
- `agc stats` command for historical trend analysis.
- Global run timeout (`--timeout-run`); `run_timeout_secs` on `RunnerConfig`.
- p50/p95/p99 latency percentiles in `RunSummary`; shown in terminal reporter.
- Deduplicated API key candidate lists; `GeneratorProvider::key_candidates()` is now public.

### Fixture layout

Fixtures now live in per-skill directories (`fixtures/<skill>/`) containing `cases.yaml`, `prompt.md`, `bundle.manifest.json`, and `golden/`. `agc init --skill <name>` scaffolds the full structure. The old flat layout (`fixtures/skills/<skill>.yaml`) is removed.

### Fixtures

12 built-in skills: accessibility-auditor, ci-failure-triager, code-reviewer, customer-support, data-privacy-classifier, database-migration-advisor, dockerfile-linter, env-file-auditor, error-message-improver, github-actions-generator, prompt-injection-detector, regex-builder, sql-query-generator, terraform-sentinel-scaffold, unit-test-generator.

## 0.5.2 - May 2026

### Bug fixes

- `trust_check`: temp pubkey file leaked to disk after attestation (agc-1wd).
- Epic E: bounded judge response cache — `BoundedCache` with `VecDeque` FIFO eviction; `run_eval()` uses `Arc<Mutex<BoundedCache>>` instead of unbounded `HashMap` (agc-cyw, agc-gfo, agc-3t3).

## 0.5.1 - May 2026

- Feature: `agc doctor` subcommand — checks API keys, config file, history DB, fixtures directory, and JSON schema in one pass; supports `--json` for machine-readable output.
- Feature: `agc lint` subcommand — checks fixture quality beyond schema: smoke-tag coverage, judge-case descriptions, rubric weight sums, and bundle compliance fields.
- Feature: `agc validate --format sarif` — emits SARIF 2.1.0 for GitHub code scanning integration.
- Fix: `--config` and `--run-id` removed from the global flag set; they now appear only on the subcommands that consume them (`update`, `completions`, and `init` no longer advertise them).
- Fix: top-level quick-start example dropped redundant `--offline true` (mock mode is already the default for `agc test`).
- Fix: `trust-check` temp pubkey file now uses a ULID instead of the process ID, closing a predictable-name race on the temp path.

## 0.5.0 - May 2026

- Feature: `agc update` subcommand — checks GitHub for a newer release and installs it in-place with an atomic rename; supports `--check` to print availability without installing.
- Improved `--help` output: ANSI color styles, concise subcommand summaries, and `after_help` example blocks for `eval`, `test`, `validate`, `bundle`, and `trust-check`.
- Fix: release binary `strip = true` now correctly strips symbols on macOS (switched from thin LTO to fat LTO).
- Fix: update temp file uses a ULID instead of the process ID for collision-safe naming.
- Fix: `process` evaluator now emits a stderr warning when `process_cmd` is used, making the trust requirement explicit.

## 0.4.8 - May 2026

- Feature: `evaluator_config.effectiveness_threshold` per-case field; cases can now override the global `--effectiveness-threshold` flag with a case-specific pass threshold.
- Feature: Added live evaluation token consumption metrics to the terminal output.
- `agc completions <shell>` subcommand: prints a shell completion script to stdout for bash, zsh, or fish. Pipe to the appropriate completions directory to wire up tab completion.

## 0.4.7 - May 2026

- CI/CD Hardening: Fixed skip logic for automated publish jobs to correctly support manual `workflow_dispatch` releases.
- Corrected tag resolution in Homebrew formula updates to ensure consistent versioning across automated runs.

## 0.4.6 - May 2026

- Automated Homebrew Tap updates via GitHub Actions: formula version and SHA256 are now updated automatically on every tag release.
- Automated crates.io publishing using `publish-crates` action in the release workflow.

## 0.4.5 - May 2026

- Chore: remove outdated category and unused keywords from `Cargo.toml`.
- Release binary size reduction.

## 0.4.4 - May 2026

- Human-readable **`validate`** terminal output: carousel banner, per-file PASS/WARN/FAIL rows, results line, heuristic coverage summary (risk tier / data handling / certification track counts), and validation status footer (aligned with eval/test reporting).
- **`eval -h`** help and field docs: clearer judge workflows (`--evaluator judge` vs `--evaluator all --judge`), narrowing judge-only runs with **`--filter`** (glob on case id) and **`--filter-tags`**.

## 0.4.3 - May 2026

- Terminal output for `eval` / `test` / `report show`: single certificate/quarantine line in the footer (no per-case quarantine); evaluator-aware failure details (judge overall rationale plus lowest rubric rows; golden/process rubric lines); humanized provider/API errors from embedded JSON.
- `report show` inherits the same terminal formatting via shared `print_terminal`.
- `report show <PATH>` accepts a path to `run.json` or an evidence directory containing `run.json`, so exported packs render with the same human-readable terminal output as history lookups.

## 0.4.2 - May 2026

- Human-readable `eval` / `test` terminal output: carousel header (version · skill · case count), offline/mock/live subtitle, padded pass/fail rows with timings, richer failure details and boxed footer (results, effectiveness, certificate, run id and `report show` hint). Run records optionally carry skill label and runner flags for consistent reporting.

## 0.4.1 - May 2026

- Align crate version with CLI `--version`, run metadata (`agentcarousel_version`), and packaging metadata for patch release.

## 0.4.0 - May 2026

- Release packaging aligned with crates.io publish (`cargo publish -p agentcarousel`).
- CI/release workflow fixes: distribution packaging script, bundle manifest hashes, `eval --filter-tags`, and validation paths for fixtures.
