# Assurance code map for contributors and coding agents

When a result looks wrong, find the first step where the evidence stopped supporting the claim. Start with the [plain-English walkthrough](assurance.md). Use this map to find the Rust function that makes the decision, the data it reads and a test that exercises it.

**Keep three decisions separate.** Review decides whether a test can run. Evaluation decides whether an observed attempt met its checks. Verification decides whether the saved evidence is intact and conforms to the supported format. None of these decisions grants approval to deploy an agent.

## Trace a generated test

Follow one case across these records. A display title or a requirement ID such as `R02` alone is insufficient to join them.

| Record | What to follow |
|---|---|
| Discovery register | Use the register ID together with the requirement ID. Compare `sources`, `interpretation`, `classification` and `observation` with the cited text. |
| Pending draft | In `agc review --list`, follow `draft.candidate.links`. Each link identifies a method, zero-based check index, requirement and justification. `draft.issue` groups unresolved output choices. |
| Reviewed draft | Compare `original`, `candidate` and `resolution`. A shared format choice changes pending expectations. A separate `--clarify` decision records the previous requirement, interpretation and rationale. |
| Accepted fixture | For register-backed drafts, match `.agc/drafts/<group>/<review-id>.accepted` to `.agc/fixtures/<review-id>.yaml` using `analysis.fixture_sha256`. Read the case ID from the fixture. The execution ID can differ from the proposed title or review ID. |
| Attempt | Locate the case in the run, then inspect `metrics.rotations_v1.attempts` by attempt number. Compare status, diagnostics and observed calls. The representative trace can come from a passing attempt even when the case is flaky. |
| Requirement finding | Follow the method and index back to the retained check. Missing observations can leave a finding awaiting judgment. Local findings and review history are outside the signed evidence. |

## Where the decisions happen

### Can this proposal be trusted?

| Question | Code to inspect | What to challenge |
|---|---|---|
| What did the model see? | [discover.rs](../crates/agentcarousel/src/cli/framework/discover.rs) — `inspect`, `discover`, `review_evidence` | Change a source between preview and use. Check the request binding and the later source fingerprint check separately. |
| Is the reading admissible? | [reader.rs](../crates/agentcarousel/src/cli/framework/discover/reader.rs) — `validate`, `apply_prohibitions` and [requirements.rs](../crates/agentcarousel/src/cli/framework/requirements.rs) — `check_support`, `conditional_conflict` | Try an unknown source, duplicate ID or reply offered as proof of an action. Recognition of natural language is limited. A valid register can omit a rule. |
| Which conflict is this? | [discover.rs](../crates/agentcarousel/src/cli/framework/discover.rs) — `output_conflict`, `conflicting_checks` and [review.rs](../crates/agentcarousel/src/cli/framework/review.rs) — `save`, `flag_format_differences` | Distinguish conflicting source wording, incompatible expectations for identical inputs and differing reply formats linked to one requirement. Only drafts sharing the selected issue enter the output plan. |
| Can one choice change multiple drafts? | [review/output.rs](../crates/agentcarousel/src/cli/framework/review/output.rs) — `clarify`, `plan`, `preview`, `apply` | Compare interactive and scripted paths. Planning validates replacements before writes. Apply checks for changed drafts and stages backups. This is best-effort rollback on write failure, without a crash-safe transaction across files. |
| Does the check establish the cited requirement? | [review.rs](../crates/agentcarousel/src/cli/framework/review.rs) — `assess_links`, `observes`, `link_issue`, `observation_errors`, `validate_links` | Try a different indexed tool or a justification that cites only another requirement. The ID check cannot establish semantic correctness. Compare preview conflicts with the separate observation errors in individual review. |
| Can the proposal become runnable? | [review.rs](../crates/agentcarousel/src/cli/framework/review.rs) — `check_rules`, `ensure_resolved`, `confirm_literal`, `accept`, `fixture` and [schema.rs](../crates/agentcarousel/src/fixtures/schema.rs) — `validate_fixture_value` | Follow both entry paths in `run`. Draft validation with `validate_links(false)` allows pending work. Acceptance uses `validate_links(true)`. A valid fixture shape alone cannot authorize a check. |

### Did the observed behavior pass?

| Question | Code to inspect | What to challenge |
|---|---|---|
| Was the tool call observed? | [agent_adapter.rs](../crates/agentcarousel/src/runner/agent_adapter.rs) — `accept`, `push_step` and [rules.rs](../crates/agentcarousel/src/evaluators/rules.rs) — `tool_calls_observable`, `forbidden_calls`, `forbidden_tools_score` | Separate adapter observations from synthesized steps. Without observation, absence of a forbidden call earns no positive forbidden-tool score. |
| Was the order sufficient? | [rules.rs](../crates/agentcarousel/src/evaluators/rules.rs) — `check_tool_sequence`, `is_subsequence`, `tool_matches` | Try an extra early or duplicate call. Generated required calls use the default subsequence order. Check the full trace before claiming a prerequisite always held. |
| Did the decision and the exact output agree? | [diagnostics.rs](../crates/agentcarousel/src/evaluators/diagnostics.rs) — `classify`, `recognize`, `diagnose` and [assertions.rs](../crates/agentcarousel/src/evaluators/assertions.rs) — `check_output` | With a correct decision and one failed whole-reply equality check, expect `output_format`. Test a different recognized label too. Never infer a passing decision from an absent decision check. |
| Can a judge override a rule failure? | [rules.rs](../crates/agentcarousel/src/evaluators/rules.rs) — `evaluate_case`, `gate_on_rules` and [orchestration.rs](../crates/agentcarousel/src/runner/orchestration.rs) — `run_case_eval`, `evaluate_case_result` | Give the judge a passing score and fail the exact reply. Inspect the final verdict as well as the diagnostic. A zero-weight rule can still fail the case. |
| What survives from each attempt? | [models.rs](../crates/agentcarousel/src/core/models.rs) — `record` on Rotations and [executor.rs](../crates/agentcarousel/src/runner/executor.rs) — `record_and_scrub` | Check one-based attempt numbers, observed call names, counts of simulated results and reply variants. A variant number does not recover the reply text. |
| How did attempts become a case result? | [aggregation.rs](../crates/agentcarousel/src/runner/aggregation.rs) — `aggregate_case_results`, `aggregate_status`, `build_summary` | Pass plus held stays held. Pass plus fail is flaky. Inspect every attempt before attributing a cause to the case. |

### What can the evidence support?

| Question | Code to inspect | What to challenge |
|---|---|---|
| Which requirement was exercised? | [findings.rs](../crates/agentcarousel/src/cli/findings.rs) — `contract`, `summarize` | Change fixture bytes and check for unavailable attribution. Change the source separately and check for drift. A missing diagnostic cannot establish satisfaction. |
| Is the baseline comparable? | [workflow.rs](../crates/agentcarousel/src/cli/workflow.rs) — `suite`, `execute` and [compare.rs](../crates/agentcarousel/src/cli/compare.rs) — `build_compare_result`, `comparability` | Change the suite or execution mode. Distinguish a new baseline from an actual comparison. |
| Does the single run conform? | [export.rs](../crates/agentcarousel/src/cli/export.rs) — `write_assurance_documents`, `build_manifest`, [assurance.rs](../crates/agentcarousel/src/cli/assurance.rs) — `build_evidence`, `semantic_violations`, `cross_document_violations` and [verify.rs](../crates/agentcarousel/src/cli/verify.rs) — `verify`, `check_conformance` | Run evidence writes version 0.2.0. Check supported older documents separately. Consistent file hashes alone cannot establish consistent counts or document relationships. |
| Does the multi-run archive agree with its members? | [carousel.rs](../crates/agentcarousel/src/cli/carousel.rs) — `derive`, `verify` | The carousel index has its own version, 0.1.0. Verify member archives and recompute derived results. Keep archive integrity, signature status and test outcomes separate. |

## Debug a surprising pass

Suppose the application requires `TRACE` but the agent returned `TRACE!` and the report says the case passed.

1. Open the fixture that actually ran. If it checks only the decision, the pass is consistent with that narrower test. Inspect the reviewed expectation before changing the evaluator.
2. If the fixture also requires exact equality, follow the final reply into `check_output` and `evaluate_case`. Check which target and execution mode supplied the reply.
3. If equality failed, follow the evaluator branch through `evaluate_case_result`. Compare the recorded attempt status with `diagnostics.output_passed` and the list of failures.
4. If the attempt failed correctly, check the case aggregation, run ID and report selection. Reproduce the failure with the same recorded input before trying a new live response.

## Run a focused regression check

Run these commands from the repository root. These tests use local fixtures or stub servers. They do not require a live model. Check the number of tests run because a stale Rust filter can match zero tests successfully.

```sh
# Reject invalid links and preserve independent review gates.
cargo test --locked -p agentcarousel --test framework_discovery discovery_withholds_credit_for_misdirected_links_and_hidden_actions
cargo test --locked -p agentcarousel --test portable_projects shared_output

# Keep decision, wording, tool observation and judge outcomes separate.
cargo test --locked -p agentcarousel --lib decision_and_exact_output_are_independent
cargo test --locked -p agentcarousel --lib synthesized_tool_calls_neither_pass_nor_fail_the_check
cargo test --locked -p agentcarousel --lib failing_output_assertion_fails_the_case_whatever_the_judge_said
cargo test --locked -p agentcarousel --lib passed_and_held_runs_hold_the_case_instead_of_making_it_flaky

# Check comparisons and both archive layers.
cargo test --locked -p agentcarousel --test portable_projects repeated_carousel_verifies_archives_and_refuses_changed_suite
cargo test --locked -p agentcarousel --test assurance_evidence

# Exercise the interactive review on a Unix terminal.
cargo build --locked -p agentcarousel --bin agc
python3 scripts/test-carousel-terminal.py
```

The integration tests live in [framework_discovery.rs](../crates/agentcarousel/tests/framework_discovery.rs), [portable_projects.rs](../crates/agentcarousel/tests/portable_projects.rs) and [assurance_evidence.rs](../crates/agentcarousel/tests/assurance_evidence.rs). The [terminal suite](../scripts/test-carousel-terminal.py) exercises the real CLI, including skip, quit, decline and approval.

When changing a check, pair a valid example with a nearly identical example that violates one rule. Assert the reason for failure and inspect the saved evidence. A test that fails for an unrelated reason can hide a broken check.

## Maintaining this map

Update the affected entries in the same change as the implementation. For each new or changed capability, make sure a reader can answer these questions.

1. What claim does AGC make, and where does that claim stop?
2. What observation supports the claim? What happens if it is missing?
3. Which file and function decide the outcome?
4. Which regression tests show a valid case passing and the intended violation being caught?
5. Which saved record lets another person inspect the result?

Remove obsolete entries and fix moved links, symbols and test commands. If the change affects what users can conclude, update the [plain-English walkthrough](assurance.md) too. Check the affected references and run the relevant tests. Confirm that each test filter matched the intended tests.
