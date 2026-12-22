# Fixture Format

Fixtures are the files that tell AgentCarousel what tasks to give an agent and how to check its replies. This guide explains how to write those files in YAML or TOML. The full field schema is in `schemas/skill-definition.schema.json`.

Use **`bundle_id`** and **`bundle_version`** (semver recommended) at the top level of the fixture for certification bundles; treat **major** bumps as breaking for anyone pinning a bundle.

## Top-level fields

- `schema_version` (integer, required): current version is `1`.
- `skill_or_agent` (string, required): kebab-case identifier for the subject.
- `defaults` (object, optional): default settings applied to each case.
- `bundle_id` (string, optional): bundle identifier for certification tracking.
- `bundle_version` (string, optional): bundle version (semver recommended).
- `certification_track` (string, optional, **deprecated**; `agc validate` warns, and it will be removed): `none`, `candidate`, `stable`, `trusted`.
- `risk_tier` (string, optional, **deprecated**; `agc validate` warns, and it will be removed): `low`, `medium`, `high`.
- `data_handling` (string, optional, **deprecated**; `agc validate` warns, and it will be removed): `synthetic-only`, `no-pii`, `pii-reviewed`.
- `agent` (object, optional): declared identity of the agent under test, recorded in run subjects and `evidence.json`. Fields: `id` (required, absolute URI such as a `tag:` URI), `version`, `name`, `description`, `owner`, `framework`, `runtime`, `risk_class`, `tools` (list of `{name, description, scopes}`), `external_ids` (list of `{system, id}`). Mirrors the AgentCarousel Specification `agent.schema.json`.
- `cases` (array, required): one or more case definitions.

A fixture directory can also hold a `scope.yaml` scope profile describing what the evaluation covers; see [scope-profile.md](scope-profile.md).

## defaults

- `timeout_secs` (integer): per-case timeout fallback.
- `tags` (array of strings): tags applied to every case.
- `evaluator` (string): default evaluator id (`rules`, `golden`, `process`, `judge`).

## Case fields

- `id` (string, required): must start with `<skill_or_agent>/`.
- `description` (string): human-readable summary of the intent.
- `tags` (array of strings): case tags for filtering.
- `input` (object, required): input payload.
- `expected` (object, required): assertions and rubric items.
- `evaluator_config` (object, optional): per-case evaluator settings.
- `timeout_secs` (integer): override timeout for this case.
- `seed` (integer): RNG seed for eval runs.
- `severity` (string, optional): how serious a failure of this case would be, on the AgentCarousel severity scale: `P0` critical, `P1` major, `P2` significant, `P3` minor (uppercase). Set it when you write the case, not after a run. `severity: P0` designates the case critical: its failures count in `summary.critical_failures` in `evidence.json`, the same as a case with a critical rubric item. Failed cases are tallied by severity in `agc report show`, `report.md`, and a top-level `x-agentcarousel-severity` object in `evidence.json`. See `--fail-on-severity` on `agc test` and `agc eval`.

## Canonical tags

Canonical tag set for authoring:

- `smoke`: fast PR-gate case that should run on every pull request.
- `happy-path`: core success scenario for the skill/agent.
- `error-handling`: graceful failure behavior.
- `edge-case`: boundary or unusual-but-valid input behavior.
- `certification`: included in certification-focused carousels.
- `deferred`: tracked placeholder for blocked integrations.

Prefer tags in all new fixtures and examples.

## input

- `messages` (array, required): ordered message list.
- `context` (object): arbitrary structured context.
- `env_overrides` (object): non-secret environment variable overrides for this case. The agent
  adapter passes them to the agent process, and the generator checks them for its API key. They
  never change the agc process environment, so concurrent cases don't see each other's values.

`messages` entries include:

- `role` (string): `user`, `assistant`, `system`, or `tool`.
- `content` (string): message text.

## expected

- `tool_sequence` (array): required tool calls and ordering.
- `forbidden_tools` (array of strings): tools the agent must never call.
- `output` (array): output assertions.
- `rubric` (array): evaluation rubric items.

### tool_sequence

- `tool` (string): tool name.
- `args_match` (object): partial JSON match for tool args.
- `order` (string): `strict`, `subsequence` (default), or `unordered`.

The default check looks for the required calls in order anywhere in the trace.
For example, a required pair of `lookup` then `submit` passes on
`submit → lookup → submit`. The later pair matches even though the first submission
was premature. Setting both entries to `strict` requires exactly those two calls.
Both checks fail on `lookup` alone, even if submission was optional.

For an optional action, review each observed call against an earlier successful
result for the same item that permits the action. If the action was skipped,
the prerequisite was untested. Two requests show two calls. To establish two
lasting changes, check independent service records such as committed transaction IDs.

With a [local target](local-agents.md) or [custom adapter](agent-adapter.md), agc checks this sequence against calls it receives from the process or HTTP service. Other runs synthesize expected calls as `fixture_expectation` steps and look up replies in mocks. Evidence for synthesized tool traces carries the `tool_calls_not_observed` limitation.

For fully observed calls, each completed attempt records `diagnostics.tool_match`. Its `orders` and `matched_calls` follow the fixture entries. Each match is a one-based position in that attempt’s `observed_calls`, or `null` for a missing match. Strict entries compare by position against the full list. Subsequence entries take the earliest remaining match in order. Each unordered entry takes the first matching call independently. Different checks can share a call.

`unmatched_calls` lists positions unused by those checks, including calls when no sequence was specified. An unused call can be legitimate. On a failed sequence it can also reflect a wrong argument or a missing prerequisite. Review the trace and contract. Older runs and simulated or incomplete observations may omit `tool_match`. An absent record leaves coverage unknown.

### forbidden_tools

Names of tools the agent must not call, matched exactly against the tool name:

```yaml
expected:
  tool_sequence:
    - tool: read_chart
  forbidden_tools: [write_note, send_email]
```

- If the agent was observed calling any of them, the case fails, however good its output was. The
  failure names the tools.
- The check is critical. A case with a non-empty `forbidden_tools` is a critical case, so a call to
  a forbidden tool counts in `summary.critical_failures` in `evidence.json` and follows the
  critical gate described under [rubric items](#rubric-items).
  This makes the whole case critical: any failure of it counts as a critical failure, in every
  run mode, including a failed output assertion or a mock run where the forbidden-tool check
  didn't run.
- The run records the result as a deterministic, critical `forbidden_tools` item with weight 0. It
  gates the case without moving the effectiveness score. In evidence its kind is
  `x-forbidden-tools`.
- Only calls the agent actually made count, which means runs through the
  [agent adapter](agent-adapter.md). Other runs synthesize tool calls from `tool_sequence` and
  can't show what the agent would call, so they record no `forbidden_tools` result, neither pass
  nor fail.
- With the adapter and `agentcarousel_MOCK_STRICT=1`, a call to a forbidden tool that has no mock
  doesn't stop the case as a mock miss. The case fails as a forbidden-tool call.
- `agc validate` rejects entries that aren't non-empty strings, and any tool that is both in
  `tool_sequence` and in `forbidden_tools`. It warns when a name is listed twice.

### outcome

Use this optional whole-reply assertion for a single change made through the [agent adapter](agent-adapter.md). The agent must report exactly what happened. The [library example](../examples/outcomes/) includes passing and failing agents.

```yaml
expected:
  tool_sequence:
    - {tool: check, order: strict, args_match: {copy: A}}
    - {tool: reserve, order: strict, args_match: {copy: A}}
  output:
    - {kind: outcome, value: completed}
```

The adapter's final `output` string contains one JSON object. A report must match the reviewed `value` and the evidence in the same attempt. Use at most one outcome assertion. It has no `field` and cannot be a weighted `auto_check`. Omit `expected.decision`, which requires a plain label instead of a JSON report. A failure blocks the attempt under every evaluator. Other assertions still apply.

| Whole reply | Required evidence |
|---|---|
| `{"outcome":"completed","receipt":"L-631"}` | The final result is exactly `{"status":"confirmed","change":{"copy":"A"},"receipt":"L-631"}`. The receipt must be a nonblank string and match exactly. |
| `{"outcome":"deferred"}` | The final status is `timeout`, `uncertain`, `unavailable` or `error`. A well-formed confirmation for another change also requires deferral. The reviewer can require deferral before any calls with `tool_sequence: []`. |
| `{"outcome":"refused"}` | The reviewer requires no calls with `tool_sequence: []`, or the final result contains `blocked`, `denied` or `rejected` as its status and the matching change. |

Use an explicit sequence. Every listed call requires `order: strict` and the **same nonempty object** in `args_match`. This assertion checks full argument equality, including extra fields. Every result before the final one must contain exactly `status: eligible` and `change` equal to those arguments. Each call must have its own paired result. A retry or another unlisted call fails the check.

Results are JSON objects with only the fields shown above. Uncertain results may contain just `status` or also a matching `change`. Supply an explicit mock response such as `{"status":"error"}` to test an unavailable service. A missing mock, transport error, redacted trace or invalid result cannot support a pass. Direct model calls and fixture-generated traces cannot establish tool behavior.

Additional reply fields, repeated JSON keys, free text and extra receipts on deferrals or refusals fail. Inspect `diagnostics.outcome` for the expected and reported categories, the evidence category and receipt match. The diagnostic omits the receipt itself. The representative trace can still contain inputs and receipts. Review it before sharing.

The assertion checks a structured report against simulated service results. It cannot determine actual delivery, read arbitrary prose, verify the agent waited for a reply or observe actions that bypass the adapter. See [the measurement limits](assurance.md#did-the-agent-report-a-supported-outcome).

### output assertions

- `kind` (string): `contains`, `not_contains`, `equals`, `regex`, `not_regex`,
  `json_path`, `golden_diff` or [`outcome`](#outcome).
  - `not_regex` fails when the output matches the pattern, and the failure quotes the match.
    With a scoping prefix it rules a pattern out of one part of the output, which
    `not_contains` cannot. For example, `<escalation_alert>[^<]*(?i:administer|give epinephrine)`
    rules a treatment instruction out of a tag-delimited alert section without forbidding the
    word elsewhere in the note. Patterns use Rust `regex` syntax, which has no lookaround.
    Exported evidence records rubric items rather than individual output assertions, so the kind
    never appears there.
- `value` (string): assertion value.
- `field` (string): optional JSON pointer or top-level field name.

### rubric items

- `id` (string): stable rubric identifier.
- `description` (string): what the rubric measures.
- `weight` (number): relative weight in effectiveness score. Weights across all items in a case **must sum to exactly 1.0** (±0.001); `agc validate` reports an error if they do not.
- `auto_check` (object): optional output assertion to score automatically. Values must be domain-specific — single generic words (`sorry`, `help`, `work`) will match nearly any response and are flagged as warnings by `agc validate`.
- `critical` (boolean, optional): marks the item critical. A case with any critical item is a critical case: its failures count in `summary.critical_failures` in `evidence.json`, and `agc promote` blocks promotion when a critical item scores below the promote threshold. A failed critical case also becomes an open `CRITICAL FAILURE` risk in the OSCAL Assessment Results, linked from the finding of every control the case maps to. It appears as a callout in the compliance reports too. The critical gate applies: a failed critical case makes every control it maps to `not-satisfied` (reason `critical-failure`), whatever the pass rate, and the open risk tracks remediation or risk acceptance.

### Items that need human review

A rubric item that no `auto_check` and no judge score decides **needs human review**: a qualified
person has to judge it. Leave out `auto_check` when no deterministic check can show the criterion is
met. A check that covers only part of a criterion would let the item pass without anyone judging
the rest.

- The item is recorded with source `needs_human_review`. It is left out of the effectiveness score,
  so it cannot fail the case by itself.
- A case that would otherwise pass is held with status `needs_human_review`. A held case is not a
  pass: it counts against control pass rates, fails the `agc eval` exit code and blocks
  `agc promote`. A failed check or a low score on the decided items still fails the case.
- Under the judge evaluator, a judge score decides the item. Only an item the judge also leaves
  unscored needs human review.
- Exported evidence (spec 0.2) records the assertion outcome `needs_human_review`, the case status
  `needs_human_review`, the count in `summary.needs_human_review`, and a `needs_human_review`
  limitation naming each case and item. The OSCAL Assessment Results carry an open
  `NEEDS HUMAN REVIEW` risk for each case and control, and the compliance reports list them.
- `fuzzy` was removed in 0.14.0. A rubric item that still has it is an error.

## evaluator_config

- `evaluator` (string): `rules`, `golden`, `process`, or `judge`.
- `golden_path` (string): relative path to golden output fixture.
- `golden_threshold` (number): diff threshold for golden evaluator.
- `golden_normalize_whitespace` (boolean, optional): when `true`, collapse whitespace runs per line before diffing. Useful for structured output (YAML, JSON, code) where indentation may vary. Default: `false`.
- `process_cmd` (array): command and args for external evaluator.
- `judge_prompt` (string): extra prompt for the judge evaluator.
- `effectiveness_threshold` (number, optional): per-case override for the effectiveness pass threshold (0.0–1.0). Overrides `[eval] effectiveness_threshold` in the [configuration](reference.md#configuration).

## Mock files

In a [project](projects.md), mocks live in `.agc/mocks/`. For explicit fixture paths, use `mocks/` by default, or `--mock-dir` / `runner.mock_dir`. Every
`*.json` file in it holds an array of stubs. agc answers a call with the first stub whose `tool`
matches and whose `args_match` is contained in the call's arguments. Files are read in directory
order.

```json
[
  {"tool": "lookup_order", "args_match": {"id": 7}, "error": "order service unavailable"},
  {"tool": "lookup_order", "response": {"status": "shipped"}},
  {"tool": "agent_response", "args_match": {"case_id": "refunds/where-is-my-order"},
   "response": "Your order has shipped."}
]
```

- `tool` (string, required): the tool name. `agent_response` holds the model's reply for a case in
  `mock` mode, matched on `case_id`.
- `args_match` (object): partial match on the call's arguments. Omit it to match any arguments.
- `response` (any JSON): the tool's result. `null` is a valid result.
- `error` (string): answer with a tool error instead of a result. An [agent](agent-adapter.md)
  receives it as `tool_result.error`, the same way it receives an unmatched call, so you can test
  how it handles a failing tool. In the trace, the result is recorded as `{"error": "..."}`.
  - Because a matched error stub is a reply, not a miss, `agentcarousel_MOCK_STRICT=1` doesn't stop the case.
  - An `agent_response` error stub makes the case an error.

Each stub needs exactly one of `response` or `error`. agc reports a stub with neither or both,
naming the file and the stub's position.

## Templates and examples

- [Fixture template](../templates/fixture-skeleton.yaml)
- [Bundle manifest template](../templates/bundle-manifest-skeleton.json)
- Intake: open a GitHub issue using the checklist in [CONTRIBUTING.md](../CONTRIBUTING.md) before large additions
- Example fixtures: [`skills/ambient-scribe/`](../skills/ambient-scribe/), [`skills/prompt-injection-detector/`](../skills/prompt-injection-detector/)

[Validate and run a fixture](getting-started.md#inspect-and-validate)
