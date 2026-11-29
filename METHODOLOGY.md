# Methodology

How `agc` scores agent behavior, what the numbers mean, and what the signed bundle does and doesn't prove. For term definitions see [docs/concepts.md](docs/concepts.md).

## Scoring

Every case in a fixture is scored against its rubric. Two kinds of check decide the score:

- **Deterministic** — output assertions (`expected.output`) and per-item `auto_check`s: regex, substring, equality or JSON-path checks, with no model involved. Use these for anything unambiguous: "the output contains an escalation alert", "the output never contains a SQL statement".
- **Judged** — the case input, the agent's whole output, and each rubric item's description go to an LLM judge, which scores 0–1 and writes a rationale. Use this where correctness depends on context, tone, or intent.

When both apply, a deterministic check is necessary but not sufficient:

- A failing output assertion fails the case under every evaluator (rules, judge, golden, process), whatever else scored it. It is recorded as a deterministic `rules` item with weight 0, so it gates the case without moving its score.
- A failing `auto_check` scores its item 0, whatever the judge said. The judge's own score is kept next to it (`judge_score`) and quoted in the rationale.
- A passing `auto_check` does not skip the judge. Keyword patterns over prose pass on text that says the opposite: `(?i)injection` matches "No injection detected." The judge's score stands, and the run records both outcomes (`auto_check_passed`, `judge_score`).

The case score is the weighted average across rubric items. Per-item scores, both outcomes where both ran, and judge rationales are stored with the run, so any score can be traced back to the check or rationale that produced it.

## Judge reliability

LLM-as-a-judge has known failure modes: score variance across runs, leniency bias, and sensitivity to phrasing. We don't claim to have eliminated them. We do the following to keep them bounded and visible:

- **Deterministic checks can veto the judge.** If a criterion can be checked by a rule, write one: when it fails, the judge can't pass the item or the case. A passing rule never stands in for the judge, for the reason above.
- **Separate judge from generator.** The judge model is configured independently of the model under test, so a model is never grading its own family by default — and you can pick any judge (Gemini, Claude, OpenAI, or a local Ollama model).
- **Repetition.** `--runs N` executes each case N times; reports show the spread, not just a point estimate.
- **Judge agreement metric.** `agc metrics` reports how often the judge agrees with deterministic `auto_check`s on the rubric items both scored. An item counts as judge-passed at 0.9 or higher, the same mark evidence uses. Both directions of disagreement are counted separately: judge passed what the check failed, and judge failed what the check passed. Neither side is ground truth, so systematic judge drift and over-broad patterns both show up as numbers rather than hunches.
- **Regression framing.** CI gates compare runs against a tagged baseline (`agc compare`). Relative movement on identical fixtures is far more robust to judge noise than absolute scores.

If a judge score matters to you, read the rationale. They're all in the run history and the exported bundle.

## Compliance scoring

Cases tagged with control IDs (e.g. `fda-samd:fda-samd-medical-device-reporting`) feed per-control scores for the bundled OSCAL catalogs (NIST AI RMF, EU AI Act, ISO 42001, HIPAA, FDA SaMD, NIST SP 800-171/172/207).

A control is reported **satisfied** only when it has at least three cases and mean effectiveness ≥ 0.80. Below that it is **partial evidence**; with no covering cases it is a **gap**, with a remediation advisory. The report is deliberately conservative: it tells you what's missing instead of rounding up. `agc compliance report --oscal` emits the same results as a machine-readable OSCAL Assessment Results document.

A satisfied control means *behavioral test evidence exists for the scenarios tested*. It is not a legal determination of regulatory compliance.

## What the signed bundle proves — and what it doesn't

`agc export` produces a self-contained evidence tarball. It holds per-case results, judge rationales, metrics, OSCAL assessment results, an `evidence.json` and an in-toto `attestation.intoto.json` that follow the open [AgentCarousel Specification](https://github.com/agentcarousel/assurance-spec) (draft 0.1), and a `MANIFEST.json` with a SHA-256 hash of every file. Fixture files are not included; `evidence.json` identifies them, the system prompt, and any golden files by SHA-256 digest, so a holder of the suite can confirm what was tested. With `agc export --sign-key`, the manifest is also signed with minisign. `agc verify --minisign-pubkey` checks the hashes, the signature, and the spec conformance of the evidence, all offline. `agc trust-check` is different: it queries the registry for a bundle's trust state, so it needs network access.

System prompts are withheld by default: exported runs replace system messages with their digest unless `agc export --include-prompt` is given.

**This proves (for a signed bundle verified against a key you trust):** the bundle is exactly what was produced at export time. Nothing was edited, added, or removed afterward. Anyone you hand it to can verify that independently. An unsigned manifest only shows the files are self-consistent — whoever edits them can regenerate the hashes.

**This does not prove:** that the tests were well-chosen, that the agent behaves correctly outside the tested scenarios, or that the evidence is independent — you ran the tests yourself. Self-run evidence is an integrity claim, not an independence claim. Independent test design and domain-expert attestation are a separate, third-party exercise (that's the [certification service](https://agentcarousel.com), which is optional and never required to use this tool).

## Known limitations

- Judge scores carry variance; treat absolute numbers with skepticism and trends with confidence.
- Fixture coverage is only as good as the scenarios you (or `agc generate`) wrote. Coverage metrics measure breadth against your own suite, not against the real world.
- Behavioral evidence is point-in-time: it describes a specific system prompt and model version on a specific date. Model or prompt changes invalidate it — re-run the suite. `evidence.json` records the prompt, fixture, and golden-file digests so a consumer can tell when evidence no longer matches a configuration.
- **Tool calls are observed only through the agent adapter.** With `--agent-cmd` (see [docs/agent-adapter.md](docs/agent-adapter.md)), agc runs the agent itself and records the tool calls it makes as `observed`, so `tool_sequence` assertions check the agent. Without the adapter, in mock runs and in live runs that call a model provider directly, the runner builds tool-call steps from each case's own `expected.tool_sequence` and answers them from mocks. Those assertions check the fixture, not the agent. Evidence marks such traces `fixture_expectation` and carries a `tool_calls_not_observed` limitation; do not cite them as proof of tool-use behavior.
- In adapter runs the model under test is named by the agent, not observed by agc (limitation `x-model_reported_by_agent`). agc answers the agent's tool calls from fixture mocks, so no real tool runs (limitation `x-tool_results_mocked`).
- Cases removed by `--filter`/`--filter-tags` are recorded as not tested (`skipped`) rather than dropped, so a filtered run never looks like a full one.
