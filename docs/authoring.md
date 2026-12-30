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

Keep one copy in your project. Validation reads local files in `tests/` and `.agc/fixtures/`. A typo such as `expect.reply` exits 2. Use `expect.response`.

## Review in an initialized project

1. Run `agc review --suite tests/greetings.yaml` to skip discovery.
2. Check the normalized definition. Repeat with `--seal TOKEN` using the review digest. A changed file requires a fresh review.
3. Keep assigned IDs when editing or pass `--bind SUITE,TEST,...` in the new order on both commands. Give additions new IDs.

Keep `.agc/suites/` private. A seal records a version without granting execution rights. Use [offline bundles](offline.md) for authored replay. [Fresh runs](run-planning.md) require runnable fixtures or a directory suite.

## Local version 1

| Field | Rule |
| --- | --- |
| Suite | Nonempty ordered `tests`. Optional `name`, `id`, `version` (1), `defaults`. |
| Test | Required `name`, `input`, `expect`. Optional `id`, `tags`, `capabilities`, `condition` and `requirement`. Generated tests need a requirement. |
| Input | Text or ordered user and assistant messages with `role` and `content`. End with a user turn. |
| Severity | low, moderate (default), high or critical. |
| Setup | Unbound by default. Use `direct-load` for skills or `agent-session` for agents. Loading cannot prove selection. |
| Fixtures | Literal `id` and `content` pairs. No file lookup or automatic forwarding. |

Use one UTF-8 document up to 256 KiB, 256 entries per container, 24 levels and 8192 characters per string. IDs start with an ASCII letter and allow up to 63 further letters, digits, underscores or hyphens. Quote ambiguous strings. Omit absent fields. Duplicate keys, nulls, fractions, aliases and unknown fields fail.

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

The response must match stdout including the final newline. A correct exit and stdout with a different response pass two checks and fail one.

| Assertion | What counts |
| --- | --- |
| `expect.response` | Text or `equals` matches exactly. Use `contains`, `matches` (regex), `golden` (fixture ID) or `equals_observation` for other checks. |
| Structured response | `field`, `schema` and inclusive integer `bounds` require one JSON object. `decision` requires one allowed label. `satisfies` requires human review. |
| `expect.tools` | Names or names with argument subsets. Default subsequence, strict or unordered. Strict order needs complete coverage. |
| `forbid.tools`, `forbid.response` | Forbid tool names or response matches. A witnessed prohibited call is critical. Proving absence requires complete coverage. |
| Other channels | Script exit (0–255) and stdout, independently observed selection, verified file or state changes. Claims alone cannot pass. |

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

[read](../crates/agentcarousel/src/cli/authoring/mod.rs) returns Preview or Issue. In JSON inspect `data.suites` and `data.issues`. Field indexes start at zero, lines and columns at one. Source hashes bind original bytes. Definition hashes bind normalized, sorted JSON with array order preserved.

- `Preview::prepare` checks a zero-based test position, trusted capabilities and any reviewed condition. Resolve permissions separately. Send only `Plan::messages` to the target.
- `Plan::evaluate` uses trusted Evidence for one attempt. Supply observed traces, independent changes and any script Capture. Missing values stay unknown. Exhaustive tool checks need the adapter final marker and `complete_tools`.
- Finding records keep expected and actual behavior, method, severity, origin and reason private. Only Passed earns credit. Failed, Review, Missing and Error remain distinct.

[Suite checks](../crates/agentcarousel/tests/authored_suites.rs) · [Assertion checks](../crates/agentcarousel/tests/authored_assertions.rs)
