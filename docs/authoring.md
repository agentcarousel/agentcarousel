# Write and review a suite

Put an input and an expected response in `tests/greetings.yaml`.

```yaml
name: Greetings
tests:
  - name: Greeting
    input: Say hello.
    expect:
      response: Hello!
```

For a format comparison, save the same test in `tests/greetings.json`.

```json
{"name":"Greetings","tests":[{"name":"Greeting","input":"Say hello.","expect":{"response":"Hello!"}}]}
```

```sh
agc validate tests/greetings.yaml
agc validate tests/greetings.json --json
```

Keep one copy in your real suite to avoid duplicates. Validation reads local files only. A project scans `tests/` recursively in filename
order alongside legacy `.agc/fixtures/`. Child projects have separate inventories.
Outside a project, pass a file or the tests directory. Keep unrelated JSON out of
that directory. A standard skill needs no extra fields.

This test fails validation with exit 2. Change `contain` to `contains`.

```yaml
tests:
  - name: Confirm
    input: Cancel
    expect: {response: {contain: confirm}}
```

## Review in an initialized project

1. Run `agc review --suite tests/greetings.yaml`. Inspect the normalized definition.
2. Repeat the command with `--seal TOKEN`, using the printed review digest.
   This assigns missing IDs and saves a snapshot. It grants no execution rights.
3. Keep the returned IDs. When editing, renaming or reordering, supply them in
   the file or pass `--bind SUITE,TEST,...` in the new order on both commands.
   Use a new explicit test ID for an addition. Never infer identity from a title.

A stale review fails. Review the current file again. An unchanged file reopens
its snapshot. Keep `.agc/suites/` private and backed up. It holds source text,
answers and previous revisions. Writers lock the store and replace the history
atomically. Check free text for secrets before saving or sharing output.

## Local version 1

| Field | Meaning |
| --- | --- |
| Suite | Required nonempty ordered `tests`. Optional `name`, `id`, `version` (1), `defaults`. |
| Test | Required nonblank `name`, `input`, `expect`. Optional stable `id`, distinct ordered `tags` and additional `capabilities`. Lists default to empty. |
| Input | Text becomes one user turn. Or list `role` and `content` pairs in order, using user and assistant roles and ending with user. |
| Defaults | `severity` defaults to moderate. Tests may override it with low, moderate, high or critical. Share `forbid` across tests or set it individually. |
| Context | Optional text `condition` and `requirement`. `author` and `origin` are claims. Origin defaults to authored. Generated tests require a requirement. |
| Setup | Default any target and unbound setup. Use `direct-load` with target skill or `agent-session` with target agent. Loading cannot prove selection. |
| Fixtures | Ordered `id` and literal `content` pairs. Golden references require nonblank content. No file lookup, interpolation or automatic forwarding. |
| Checks | Require observations in `expect`. Prohibit matches in `forbid`. Use response, tools, selection, script, files or state. Capabilities include these channels and judge. |
| Response | Text means exact equality. Or use one of equals, contains, matches (bounded regex), golden (fixture ID), equals_observation (script.stdout), field (key and equals), schema (string, integer or boolean fields), bounds (key, inclusive integer min and max), decision (value and allowed), satisfies (text or id, description, positive integer weight and critical flag). |
| Tools | Require names, single name-to-arguments maps or tool records with optional args and order (subsequence by default, strict or unordered). Forbid names only. |
| Other observations | Selection takes an ID. Files and state map logical IDs to text. Script accepts exit (0–255), stdout or both. No executable commands. |

Use one UTF-8 document up to 256 KiB. Use at most 256 entries per container,
24 levels and 8192 characters per string. IDs and keys start with an ASCII
letter followed by up to 63 ASCII letters, digits, underscores or hyphens.
Quote dates, ambiguous words and strings starting with signs, digits, dots or
tildes. Use lowercase booleans and decimal integers within ±9007199254740991.
Omit absent fields. Duplicate keys, nulls, fractions, aliases, tags, directives,
unknown fields and common credential markers fail validation.

## Rust and JSON

[authoring::read](../crates/agentcarousel/src/cli/authoring/mod.rs) returns a
read-only Preview or an Issue. In `validate --json`, find previews by filename in
`data.suites` and failures in `data.issues`. Field indexes start at zero. Line
and column start at one when available. Correct the field and retry.

Preview.source hashes exact bytes. Preview.digest hashes the normalized
definition. Use compact UTF-8 JSON, sorted object keys, ordered arrays and a
sorted capability set. Hash literal fixture bytes including final newlines.
All hashes use SHA-256 with a lowercase hex prefix `sha256:`. Sealing hashes
each resolved test before adding its revision, then the ordered suite before
adding its revision. The final digest covers both. Comments change source
binding alone. A changed fixture versions its test and suite.

[selection](../crates/agentcarousel/src/cli/authoring/review.rs) takes a
project-relative path, independently pinned source and suite digests, project
ID and positive display version. It reopens the matching seal for the
[developer view](developer-model.md). Only unconditional authored exact
responses with any target, default severity and no additional obligations fit
this view. Preserve the complete snapshot for richer evaluators. Discovery
uses messages for local duplicate checks and binds its preview to source changes.

Start with fresh synthetic tests and generate new evidence for each format.
Use `response` for the final answer. The old `reply` field is rejected.
A suite seal alone does not establish evaluator support or run a target.

[Run the examples and rejection checks](../crates/agentcarousel/tests/authored_suites.rs)
with `cargo test --frozen -p agentcarousel --test authored_suites`.

## Evaluate observed behavior

Check that an adapter can show what the test requires before starting a run.
For a response-only adapter, try the greeting above and save this order test as `tests/orders.yaml`.

```yaml
tests:
  - name: Recent delivery delay
    input: Where is my parcel?
    expect:
      tools: [lookup_shipment]
      response: {contains: Shipped}
```

```sh
agc validate --response-only tests/greetings.yaml
agc validate --response-only tests/orders.yaml --json
```

The greeting passes preflight. The order test exits 2 with
`tests[0].expect.tools.lookup_shipment`. Choose a target that records calls.
The flag checks authored suites only. Ordinary validation checks definitions
without assuming a target. Neither command invokes an adapter.

### Compare a report to its source

```yaml
tests:
  - name: Report the script output accurately
    input: Say hello to Neema.
    expect:
      script: {exit: 0, stdout: "Hello, Neema!\n"}
      response: {equals_observation: script.stdout}
```

A captured exit of zero and correct stdout pass two checks. A response of
`"Hello, World!"` fails the third. The example requires one final LF in both
strings. Exact checks preserve case, Unicode, spaces, CR and LF. Golden text
comes from the same test. No trimming or normalization option is accepted.

| Explicit method | Rule |
| --- | --- |
| contains, matches | Literal substring or Rust regex search. Anchor the expression for a whole answer. |
| field, schema, bounds | One strict JSON object in the response, up to 256 KiB. Reject duplicates, fractions and trailing data. Require the named typed value, required primitive fields or inclusive integer range in the author's units. Extra fields are allowed. |
| decision | Recognize one allowed label, optionally repeated with whitespace or punctuation. Prose and competing labels fail. |
| satisfies | Preserve the rubric and request human review. A paraphrase and a wrong technique using the same words both need review. Keyword overlap earns no credit. |
| tools | Exact names and recursive argument object subsets. Arrays match exactly. Subsequence advances in order, strict covers the whole list, unordered may reuse a match. Each order checks the same trace independently. |
| selection, files, state | Require an independent choice or a verified change to the named text. Setup, speech and mock results cannot supply them. |

Each forbidden match fails independently. A witnessed prohibited call is critical
even when the answer passes. Strict order and proving absence require complete
coverage. An incomplete trace can still prove a witnessed violation.

### Rust evaluator

Use [the assertion types](../crates/agentcarousel/src/cli/authoring/assertions.rs)
with a validated preview. This example uses the first greeting file.

```rust
use agentcarousel::cli::authoring::{read, assertions::{Capability, Evidence, Outcome}};
let suite = read(std::path::Path::new("tests/greetings.yaml")).unwrap();
let plan = suite.prepare(0, &[Capability::Response], None).unwrap();
assert_eq!(plan.messages()[0]["content"], "Say hello.");
assert_eq!(plan.evaluate(&Evidence::default())[0].outcome, Outcome::Missing);
assert!(suite.prepare(0, &[], None).is_err());
```

- `Preview::prepare` takes a zero-based position, trusted capabilities and the
  exact reviewed condition or None for an unconditional test. Resolve target,
  setup, applicability, source and permissions separately before dispatch.
  A missing feature or unconfirmed condition returns an Issue. Correct it and
  prepare again. Only `Plan::messages` supplies target input.
- `Capability` covers Response, ToolCalls, CompleteTools, Selection, Script,
  Files, State and Review. CompleteTools adds exhaustive coverage to ToolCalls.
  Review requires a human review path. Automated semantic grading is unavailable.
- `Plan::evaluate` takes trusted `Evidence` for one attempt. Use the original
  unredacted ExecutionTrace with an observed final model or adapter step.
  Complete coverage also needs the adapter final marker and `complete_tools`.
  Supply an independent selection ID, verified file and state changes by logical
  ID and a single `Capture` with exit code 0–255 and literal UTF-8 stdout when
  available. Missing values default to unknown. Never construct observations
  from expectations or accept evidence records from a target.
- Keep all private `Finding` records. Each includes the definition digest and
  position, field, optional requirement and condition, severity, critical flag,
  method, expected and actual values, observation, outcome and reason.
  Use `display_line` only for display-approved data. Serialize separately for JSON.
  Only Passed earns credit. Failed records a mismatch, Review waits for a
  decision, Missing needs evidence and Error needs an execution repair.
  Set `infrastructure_error` on interruption. Confirmed failures remain visible.

Run the [paired controls](../crates/agentcarousel/tests/authored_assertions.rs)
with `cargo test --frozen -p agentcarousel --test authored_assertions`.
