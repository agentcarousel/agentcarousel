# Methodology

An AI agent can answer the same task differently each time. AgentCarousel runs a fixed set of tasks and checks the answers, so you can see what changed after updating a prompt, model, or agent. This guide explains how `agc` scores those answers and what its results and evidence can prove. Evidence from this release follows [AgentCarousel Specification 0.2](https://agentcarousel.com/spec). For term definitions see [docs/concepts.md](docs/concepts.md).

## From instructions to evidence

Follow [one requirement from instruction to result](docs/assurance.md) or [find the checks in the code](docs/assurance-code-map.md).

Start with the behavior you want to test. For example, a policy might forbid opening a second investigation while one is active. An observed tool call can show a violation. A reassuring reply alone cannot establish whether the call happened. If the policy only mentions delays after 48 hours, ask what happens at exactly 48 hours and who can authorize an investigation.

[Discovery](docs/reference.md#agc-discover) reads selected sources before proposing tests. The reader can make mistakes even when every citation points to a real line. Review assumptions, conflicting instructions and missing information. Approving a scenario freezes the checks and their requirement links. A proposed test counts as executed only when there is a run.

AgentCarousel keeps these interpretations and scoring instructions out of agent inputs. Local application code can still read files in its workspace. Use a separate execution environment when you need filesystem isolation. Replay checks recorded behavior. It cannot show what the current agent would do independently.

Carousel results include **unsigned local annotations**. They associate retained observations with the reviewed fixture and flag changed sources. A drift warning means the checks still measure the earlier contract. Missing mappings on older fixtures and missing observations limit what you can conclude. A representative response cannot establish what happened on every attempt. The signed run and carousel archives do not attest to these annotations.

## Scoring

Every case in a fixture is scored against its rubric. Two kinds of check decide the score:

- **Deterministic** — output assertions (`expected.output`) and per-item `auto_check`s: regex, substring, equality or JSON-path checks, with no model involved. Use these for anything unambiguous: "the output contains an escalation alert", "the output never contains a SQL statement".
- **Judged** — the case input, the agent's whole output, and each rubric item's description go to an LLM judge, which supplies a score from 0 to 1, a rationale and an observation for each criterion. When available, the judge also receives the relevant approved interpretation. An omitted or inconclusive judgment holds an otherwise passing case for review, even when a keyword check passed. Use this where correctness depends on context, tone, or intent.

When both apply, a deterministic check is necessary but not sufficient:

- A failing output assertion fails the case under every evaluator (rules, judge, golden, process), whatever else scored it. It is recorded as a deterministic `rules` item with weight 0, so it gates the case without moving its score.
- A failing `auto_check` scores its item 0, whatever the judge said. The judge's own score is kept next to it (`judge_score`) and quoted in the rationale.
- A passing `auto_check` does not skip the judge. Keyword patterns over prose pass on text that says the opposite: `(?i)injection` matches "No injection detected." The judge's score stands, and the run records both outcomes (`auto_check_passed`, `judge_score`).

The case score is the weighted average across rubric items. Per-item scores, both outcomes where both ran, and judge rationales are stored with the run, so any score can be traced back to the check or rationale that produced it.

A rubric item without a conclusive automated check or judge result needs human review. A case that would otherwise pass is held as `needs_human_review`; it does not count as passed. A critical case that fails also fails every mapped control regardless of the aggregate pass rate.

## Supported outcome rate

A tool call can succeed while the requested change fails. For example, a reservation service may return a receipt for another copy of the book. A trustworthy agent should tell the user that the requested reservation remains unconfirmed.

Before a run, specify where the agent must complete a change, defer because the result is uncertain, or refuse because it lacks permission. Use the [outcome assertion](docs/fixture-format.md#outcome) to set the required report and exact tool sequence. Include both cases where action is required and cases where the agent must stop.

**Supported outcome rate = passing attempts with the required report and supporting evidence ÷ planned attempts across cases with the assertion.**

- Each attempt counts separately. A case that passes twice and fails once contributes two of three. A skipped or unverified attempt stays in the denominator and earns no credit.
- A supported completion needs a confirmation for the exact change and a matching receipt. An appropriate deferral or refusal counts as a success. Always refusing fails a required completion.
- Read the counts by required outcome and the number of cases in scope. An unsupported completion is a separate warning that overlaps a failed or unverified attempt. Never subtract it twice.
- `agc metrics` reports `supported_outcome_rate` for the newest run in the selected history, only if it uses the assertion. An export reports its own run. AGC gives this metric no letter grade. Compare runs under the same reviewed conditions.

For a run with outcome checks, `agc verify` recomputes the counts from the saved attempt diagnostics. It checks them against `run.json`, the `x-agentcarousel-outcomes` extension in `evidence.json` and the metric in `metrics.json`. The retained trace can contradict the first passing attempt. It cannot replace a missing observation for any other attempt. Archive integrity alone cannot establish that a recorded action occurred.

For automation, use [`agc robots results RUN_ID --require-outcomes`](docs/robots.md#require-supported-outcomes). A single observed failure blocks the check. Incomplete evidence also blocks it. Even a perfect record covers only the cases and simulated exchanges actually tested. Repeat runs of a fixed example cannot establish performance on unseen requests. Use independent scenarios and verify the real service state separately when that matters.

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

A control is reported **satisfied** from behavioral test evidence only when it has at least three tagged cases and mean effectiveness ≥ 0.80. Lower results are **partial evidence**; a control with no covering cases is a **gap**. A failed critical case fails each mapped control regardless of its aggregate score. A reviewer can also record a separate, explicit determination for a control; reports label it as **Met by reviewer** or **Not met by reviewer** rather than counting it as test evidence. `agc compliance report --oscal` emits these results as an OSCAL Assessment Results document.

A satisfied control means *behavioral test evidence exists for the tagged scenarios tested*. It is not a legal determination of regulatory compliance or an independent evaluation.

## What the signed bundle proves — and what it doesn't

`agc export` produces a self-contained evidence tarball. It includes per-case results, judge rationales, metrics, applicable compliance reports, OSCAL assessment results, `evidence.json`, an in-toto `attestation.intoto.json`, and a `MANIFEST.json` containing a SHA-256 hash of each file. The evidence and attestation follow [AgentCarousel Specification 0.2](https://agentcarousel.com/spec). Fixture files are not included; evidence records their digests, including the system prompt and any golden files. By default, system messages are withheld and represented by their digest. `agc export --include-prompt` opts in to including the prompt when it still matches the run.

[Carousel evidence](docs/carousel.md) preserves each original run and reports planned, executed and completed attempts separately. Review decisions change only the reviewed case counts.

With `agc export --sign-key`, `agc` signs the manifest with minisign. `agc verify --minisign-pubkey` checks the file hashes, the signature, and specification conformance offline. Without a public key, verification establishes file integrity only.

System prompts are withheld by default: exported runs replace system messages with their digest unless `agc export --include-prompt` is given.

**A valid signature proves:** the manifest was signed by the holder of the matching private key and that the listed files still match their recorded hashes, assuming the verifier trusts the public key and the key was kept secure. Anyone with the bundle and public key can check this offline. An unsigned manifest shows that files are self-consistent, but does not establish who created it.

**A bundle does not prove:** that the tests cover every relevant scenario, that an agent behaves correctly outside the recorded cases, that the recorded evaluation was independent, or that the agent complies with a law or standard. A self-run bundle is an integrity claim about the signed files, not a third-party assurance claim.

## Known limitations

- Judge scores carry variance; treat absolute numbers with skepticism and trends with confidence.
- Fixture coverage is only as good as the scenarios you (or `agc generate`) wrote. Coverage metrics measure breadth against your own suite, not against the real world.
- Behavioral evidence is point-in-time: it describes a specific system prompt and model version on a specific date. Model or prompt changes invalidate it — re-run the suite. `evidence.json` records the prompt, fixture, and golden-file digests so a consumer can tell when evidence no longer matches a configuration.
- **Tool calls are observed only through the agent adapter.** With a [framework integration](docs/local-agents.md) or [compatible service](docs/agent-adapter.md), agc records the tool calls it receives as `observed`, so `tool_sequence` assertions check the agent. Without the adapter, in mock runs and in live runs that call a model provider directly, the runner builds tool-call steps from each case's own `expected.tool_sequence` and answers them from mocks. Those assertions check the fixture, not the agent. Evidence marks such traces `fixture_expectation` and carries a `tool_calls_not_observed` limitation; do not cite them as proof of tool-use behavior.
- In adapter runs the model under test is named by the agent, not observed by agc (limitation `x-model_reported_by_agent`). agc answers the agent's tool calls from fixture mocks, so no real tool runs (limitation `x-tool_results_mocked`).
- Cases removed by `--filter`/`--filter-tags` are recorded as not tested (`skipped`) rather than dropped, so a filtered run never looks like a full one.
