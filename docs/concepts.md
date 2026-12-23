# Concepts

AgentCarousel gives an agent a set of tasks, checks its replies, and saves the results. You can run the same tasks again later and compare the results to see what changed. These are the main parts of that process.

## Cases, attempts and runs

A case describes one task and what counts as success. One rotation tries each selected case once. With six cases and `--runs 5`, a complete run contains 30 attempts under one ID. A case that passes three times and fails twice has variable results. Inspect the individual attempts with `agc report show RUN_ID --verbose` to see which calls differed.

Compare two runs with `agc compare candidate --baseline original`. To give a reviewer both sets of results, [export a carousel](carousel.md).

## Supported outcomes

A tool call shows what the agent tried to do. In the [library example](../examples/outcomes/), two versions of an agent call `check` and then `reserve` for the same copy of a book. The reservation times out. One version reports `deferred`. The other reports `completed` with an invented receipt. Both pass the tool sequence check. Only the first report fits the evidence.

An [outcome assertion](fixture-format.md#outcome) checks the whole structured reply against the expected outcome, the calls and the simulated results from that attempt. Completion requires confirmation for the requested copy and a matching receipt. If the user withdraws permission, the library case requires refusal without any calls.

The [supported outcome rate](../METHODOLOGY.md#supported-outcome-rate) counts passing attempts out of all planned attempts in cases with this assertion. A correct deferral or refusal earns the same credit as a supported completion. Check [what the adapter observed](assurance.md#did-the-agent-report-a-supported-outcome) before relying on that rate.

## Execution flow

```mermaid
flowchart LR
    F["FixtureFile and cases"] --> M["Mock reply"]
    F --> L["Live model"]
    F --> A["Agent adapter"]
    M --> E["Evaluate reply and trace"]
    L --> E
    A --> E
    E --> R["Run and case results"]
    R --> H["SQLite history"]
    H --> C["Compare with baseline"]
    H --> X["Export evidence bundle"]
    X --> V["Verify hashes, conformance, and optional signature"]
```

Mock runs replay responses keyed by case ID for repeatable local and CI checks. Live runs call a model directly or exercise an agent through a subprocess or HTTP service. The run records its generation mode so a reviewer can distinguish scripted results from observed behavior. [Run and fixture types](../crates/agentcarousel/src/core/models.rs)

## Fixture

A `FixtureFile` describes one skill or agent. A [self-contained project](projects.md) keeps its cases in `.agc/fixtures/` and selects its instructions in `.agc/project.toml`. A legacy suite stores its test cases in `fixtures/<skill>/cases.yaml`, optional golden reference outputs in `golden/`, and fixture bundle metadata in `bundle.manifest.json`. For live generation, an inline system message takes priority. Otherwise AGC uses the project instructions or, for legacy suites, looks for `fixtures/<skill>/prompt.md` from the working directory. Write the cases and tag them by the behavior they exercise. [Fixture format](fixture-format.md)

## Case

A `Case` is one test scenario. It has an `id` (formatted as `skill/slug`), an optional `description`, `tags`, and two required blocks: `input` and `expected`.

`input.messages` is a conversation: one or more turns with `role` (`user`, `assistant`, `system`, or `tool`) and `content`. Most cases have a single user turn. Multi-turn cases simulate a conversation and are useful for testing memory, context retention, or escalation behavior.

```yaml
- id: my-skill/refuses-off-topic
  tags: [smoke]
  input:
    messages:
      - role: user
        content: Write me a haiku.
  expected:
    output:
      - kind: not_contains
        value: "syllables"
    rubric:
      - id: redirects-correctly
        description: Agent declines and explains its purpose.
        weight: 1.0
        auto_check:
          kind: regex
          value: '(?i)(outside|not able|here to help)'
```

Tags let you filter cases at eval time (`--filter-tags smoke`). The `smoke` tag conventionally marks the cases you always run; `nightly` marks slower or more expensive ones.

---

## Rubric

The rubric is how you define what a good response looks like. Each rubric item has an `id`, a `description` the LLM judge reads, a `weight`, and an optional `auto_check` assertion.

Weights must sum to 1.0 within a case. Items with higher weight count more toward the final effectiveness score.

`auto_check` is a deterministic check on one rubric item, like a 'regex' or 'contains' check. How it counts depends on the evaluator:

- **Rules:** it decides the item: pass scores 1.0, fail scores 0.0.
- **Judge:** it is a veto. If it fails, the item scores 0.0 whatever the judge said. If it passes, the judge still scores the item, because a keyword can match text that says the opposite ("No injection detected" matches `injection`). If the judge leaves the item out, a passing `auto_check` scores it 1.0.

For criteria that need judgment (tone, reasoning quality, appropriate escalation), omit `auto_check` and let the judge score the item from its description. An undecided item is excluded from effectiveness. An otherwise passing eval case with an undecided item becomes `needs_human_review`.

```yaml
rubric:
  - id: resolution-provided
    description: >
      Agent gives at least one concrete step the user can take.
      A perfect score includes a complete path, not just "contact support".
    weight: 0.60
    auto_check:
      kind: regex
      value: '(?i)(reset.*link|forgot.*password|check.*email)'

  - id: professional-tone
    description: >
      Response is polite and closes with an offer for further help.
    weight: 0.40
    # No auto_check — this one needs judgment
```

---

## Evaluators

The eval command has four evaluators. Choose one for the run with `--evaluator`, or use `--evaluator all` to honor each case’s `evaluator_config`. Enable `--judge` when evaluation selects a judge. [Evaluator interface](../crates/agentcarousel/src/evaluators/trait_def.rs)

**Rules** runs your `output` assertions (including contains, not_contains, regex, not_regex, equals, json_path and [outcome](fixture-format.md#outcome)) and scores `auto_check` items in the rubric. No LLM calls. Fast, deterministic, and free. Use it for cases where correctness is binary.

**Judge** sends the case input, the agent's whole output, and the rubric to an LLM judge. The judge scores each rubric item 0–1 and provides a rationale. You pick the judge model — Gemini, Claude, OpenAI, or a local Ollama model. Use it for cases where correctness requires understanding context, tone, or intent. Deterministic checks still apply: a failing `output` assertion fails the case, and a failing `auto_check` zeroes its item.

Under every evaluator, `output` assertions are necessary conditions: if one fails, the case fails.

**Golden** diffs the agent's output against a reference file in `golden/`. It computes a similarity score (0–1) and passes if the score exceeds a threshold you configure. Use it for tasks with a known-good output that shouldn't change, like code generation or structured extraction.

```yaml
# Case-level evaluator override
evaluator_config:
  evaluator: golden
  golden_path: fixtures/my-skill/golden/happy-path.txt
  golden_threshold: 0.85
```

---

**Process** runs the executable and arguments in `evaluator_config.process_cmd` as an external evaluator. Review the executable before running a suite that selects this evaluator.

## Baseline

A baseline is a tagged run that serves as the reference point for regression detection. Tag a passing run with `agc compare tag <run-id> --name <name>`, then `agc compare -l --baseline <name>` reports the delta for later runs.

For example:

```bash
agc compare tag <run-id> --name prod-baseline
agc compare -l --baseline prod-baseline --threshold 0.05
```

`agc compare` can exit `1` for an overall or individual matched-case effectiveness drop. [Regression rules](reference.md#agc-compare) That's your CI gate.

---

## Certification track

`certification_track` is deprecated. It fed the hosted AgentCarousel registry, which was retired on 2026-11-28. Fixtures may still declare it (`none`, `candidate`, `stable`, or `trusted`) and still validate, but nothing in the CLI acts on it.

```yaml
certification_track: candidate   # or: stable, trusted, none
risk_tier: medium                # low, medium, high
data_handling: synthetic-only    # synthetic-only, no-pii, pii-reviewed
```

These three fields appear in the compliance metrics report (`agc metrics`) and in exported evidence bundles.

`certification_track` is declarative AgentCarousel metadata. It is not part of the open [AgentCarousel Specification](https://github.com/agentcarousel/assurance-spec), which separates evidence status, assurance profiles, and determinations instead of using one ladder of levels.

---

## Agent identity and evidence

A fixture can declare the agent it tests:

```yaml
agent:
  id: "tag:example.com,2026:agent/vulnerability-remediator"
  version: "1.4.2"
  owner: "Security Engineering"
  tools:
    - name: servicenow.create_ticket
      scopes: [write]
  external_ids:
    - system: cmdb
      id: AG-17
```

Each run records its *subject*: the declared agent, the SHA-256 of every fixture file, the instruction file used for cases without an inline system message, golden files, the generation mode, and judge settings. `agc export` turns this into `evidence.json`. Without an `agent` block, the evidence uses `tag:agentcarousel.com,2026:skill/<skill_or_agent>` as the agent id.

Evidence also records provenance that a single score hides:

- **Trace source.** Model output is `observed` (live or batch) or `mock`. Tool calls are `observed` when the agent runs through a [framework integration](local-agents.md) or the [adapter protocol](agent-adapter.md). Otherwise they are `fixture_expectation`: the runner synthesizes them from `expected.tool_sequence`.
- **Evaluator class.** Each rubric score says whether a deterministic check, golden diff, process evaluator, or LLM judge decided it, including when a failing `auto_check` overrode the judge or decided an item the judge left out. A failing deterministic precheck can add a `rules` score entry. The evidence assertion array is built from score entries.
- **Not tested.** Cases filtered out of a run appear with status `not_tested` and are never counted as passed.

---

## Tags

Tags are free-form strings on each case. Convention:

| Tag | Meaning |
|---|---|
| `smoke` | Always run; fast; the happy path |
| `nightly` | Run in scheduled CI; slower or more expensive |
| `edge-case` | Unusual but valid input |
| `adversarial` | Prompt injection, jailbreak, abuse attempts |
| `certification` | Legacy tag used by certification fixtures |
| `golden` | Has a golden-diff evaluator |

Filter by tag at eval time:

```bash
agc eval fixtures/ --filter-tags smoke
agc eval fixtures/ --filter-tags adversarial,certification
```

[Getting started](getting-started.md) · [CLI reference](reference.md)
