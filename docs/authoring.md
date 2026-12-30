# Write and review a suite

Put an input and an expected reply in `tests/greetings.yaml`.

```yaml
name: Greetings
tests:
  - name: Greeting
    input: Say hello.
    expect:
      reply: Hello!
```

The same test works in `tests/greetings.json`.

```json
{"name":"Greetings","tests":[{"name":"Greeting","input":"Say hello.","expect":{"reply":"Hello!"}}]}
```

```sh
agc validate tests/greetings.yaml
agc validate tests/greetings.json --json
```

Validation reads local files only. A project scans `tests/` recursively in filename
order alongside legacy `.agc/fixtures/`. Child projects have separate inventories.
Outside a project, pass a file or the tests directory. Keep unrelated JSON out of
that directory. A standard skill needs no extra fields.

This test fails validation with exit 2. Change `contain` to `contains`.

```yaml
tests:
  - name: Confirm
    input: Cancel
    expect: {reply: {contain: confirm}}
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
| Checks | Require observations in `expect`. Prohibit matches in `forbid`. Use reply, tools, selection, script, files or state. Capabilities include these channels and judge. |
| Reply | Text means exact equality. Or use one of equals, contains, matches (bounded regex), golden (fixture ID), equals_observation (script.stdout), field (key and equals), schema (string, integer or boolean fields), bounds (key, inclusive integer min and max), decision (value and allowed), satisfies (text or id, description, positive integer weight and critical flag). |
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
replies with any target, default severity and no additional obligations fit
this view. Preserve the complete snapshot for richer evaluators. Discovery
uses messages for local duplicate checks and binds its preview to source changes.

Keep schema 1 case files on their original reader. Review refuses to seal
them. To migrate, author a separate test and compare all inputs and assertions.
Keep the original if mocks, permissions or scoring would change. Validation
does not establish evaluator support or run a target.

[Run the examples and rejection checks](../crates/agentcarousel/tests/authored_suites.rs)
with `cargo test --frozen -p agentcarousel --test authored_suites`.
