# Assurance code map for contributors and coding agents

When a result looks wrong, find the first step where the evidence stopped supporting the claim. Start with the [plain-English walkthrough](assurance.md). Use this map to find the Rust function that makes the decision, the data it reads and a test that exercises it.

**Keep three decisions separate.** Review decides whether a test can run. Evaluation decides whether an observed attempt met its checks. Verification decides whether the saved evidence is intact and conforms to the supported format. None of these decisions grants approval to deploy an agent.

## Find the smallest useful range

Paths in the tables start under `crates/agentcarousel/`. Click a range to open those lines on GitHub. Dotted names such as `discover.approval` identify a section inside a long function. For local work, run the [robots interface](robots.md) from the repository root. It reads the current checkout and prints only the matching paths, inclusive line ranges and names.

```sh
agc robots lookup gate_on_rules
agc robots lookup review/output.rs
```

Use `agc robots lookup gate_on_rules --show` to read just that code. For ambiguous names, qualify the symbol with a path suffix, for example `agc robots lookup cli/verify.rs:verify --show`. If a symbol moved, check the current source before relying on a saved range.

Run `agc --help` to find `robots` under Advanced commands. [`ordinary_help_points_to_robots_without_listing_machine_flags` 18–34](../crates/agentcarousel/tests/robots.rs#L18-L34) checks all three help forms.

The lookup itself lives in `src/cli/robots.rs`. [`bounds` 224–268](../crates/agentcarousel/src/cli/robots.rs#L224-L268) resolves symbols and [`inspect` 270–378](../crates/agentcarousel/src/cli/robots.rs#L270-L378) checks or refreshes the links. See the [`check_is_read_only_and_refresh_requires_complete_unambiguous_sources` 100–127](../crates/agentcarousel/tests/robots.rs#L100-L127) regression test.

For CLI failures, [`parse_error` 308–379](../crates/agentcarousel/src/cli/mod.rs#L308-L379) handles invalid arguments and [`run_validate` 85–183](../crates/agentcarousel/src/cli/validate.rs#L85-L183) reports missing inputs and fixture errors. Inspect `data.messages` for validation details. The [`piped_workflows_keep_their_status_and_report_actionable_errors` 117–132](../crates/agentcarousel/tests/robot_mode.rs#L117-L132) test checks the exit codes and JSON fields.

For local execution, [`commands` 141–212](../crates/agentcarousel/src/cli/robots.rs#L141-L212) describes the transport. See [`stdio_discovery_explains_transport_and_mocks_without_project_setup` 130–153](../crates/agentcarousel/tests/robots.rs#L130-L153). A live subprocess can use simulated tool results.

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
| What did the model see? | `src/cli/framework/discover.rs` [`inspect` 121–265](../crates/agentcarousel/src/cli/framework/discover.rs#L121-L265), [`discover.binding` 622–641](../crates/agentcarousel/src/cli/framework/discover.rs#L622-L641), [`discover.approval` 795–853](../crates/agentcarousel/src/cli/framework/discover.rs#L795-L853), [`review_evidence` 1719–1737](../crates/agentcarousel/src/cli/framework/discover.rs#L1719-L1737) | Change a source between preview and use. Check the request binding and the later source fingerprint check separately. |
| What did discovery save? | `src/cli/framework/discover.rs` [`show_summary` 1337–1384](../crates/agentcarousel/src/cli/framework/discover.rs#L1337-L1384) and [`remote_discovery_requires_separate_approvals_and_unchanged_sources` 558–650](../crates/agentcarousel/tests/framework_discovery.rs#L558-L650) | Compare the register and saved drafts with the proposed count. The [terminal suite](../scripts/test-carousel-terminal.py) checks inspection, cancellation, resume and a batch containing a duplicate and an invalid case. Tags can overlap. |
| Is the reading admissible? | `src/cli/framework/discover/reader.rs` [`validate` 115–201](../crates/agentcarousel/src/cli/framework/discover/reader.rs#L115-L201), [`apply_prohibitions` 79–112](../crates/agentcarousel/src/cli/framework/discover/reader.rs#L79-L112)<br>`src/cli/framework/requirements.rs` [`check_support` 352–437](../crates/agentcarousel/src/cli/framework/requirements.rs#L352-L437), [`conditional_conflict` 188–204](../crates/agentcarousel/src/cli/framework/requirements.rs#L188-L204) | Try an unknown source, duplicate ID or reply offered as proof of an action. Recognition of natural language is limited. A valid register can omit a rule. |
| Which conflict is this? | `src/cli/framework/discover.rs` [`output_conflict` 1634–1670](../crates/agentcarousel/src/cli/framework/discover.rs#L1634-L1670), [`conflicting_checks` 1400–1458](../crates/agentcarousel/src/cli/framework/discover.rs#L1400-L1458)<br>`src/cli/framework/review.rs` [`save` 1043–1060](../crates/agentcarousel/src/cli/framework/review.rs#L1043-L1060), [`flag_format_differences` 996–1041](../crates/agentcarousel/src/cli/framework/review.rs#L996-L1041) | Distinguish conflicting source wording, incompatible expectations for identical inputs and differing reply formats linked to one requirement. Only drafts sharing the selected issue enter the output plan. |
| Can one choice change multiple drafts? | `src/cli/framework/review/output.rs` [`clarify` 11–117](../crates/agentcarousel/src/cli/framework/review/output.rs#L11-L117), [`plan` 141–256](../crates/agentcarousel/src/cli/framework/review/output.rs#L141-L256), [`preview` 125–139](../crates/agentcarousel/src/cli/framework/review/output.rs#L125-L139), [`apply` 259–301](../crates/agentcarousel/src/cli/framework/review/output.rs#L259-L301) | Compare interactive and scripted paths. Planning validates replacements before writes. Apply checks for changed drafts and stages backups. This is best-effort rollback on write failure, without a crash-safe transaction across files. |
| Does the check establish the cited requirement? | `src/cli/framework/review.rs` [`assess_links` 356–406](../crates/agentcarousel/src/cli/framework/review.rs#L356-L406), [`observes` 441–451](../crates/agentcarousel/src/cli/framework/review.rs#L441-L451), [`link_issue` 453–470](../crates/agentcarousel/src/cli/framework/review.rs#L453-L470), [`observation_errors` 553–586](../crates/agentcarousel/src/cli/framework/review.rs#L553-L586), [`validate_links` 588–669](../crates/agentcarousel/src/cli/framework/review.rs#L588-L669) | Try a different indexed tool or a justification that cites only another requirement. The ID check cannot establish semantic correctness. Compare preview conflicts with the separate observation errors in individual review. |
| Why should this input produce this code? | [`review_rules` 701–824](../crates/agentcarousel/src/cli/framework/review.rs#L701-L824) passes verified excerpts to [`link_suggestions` 8–75](../crates/agentcarousel/src/cli/framework/review/routing.rs#L8-L75). Compare discovery and review `link_suggestions` with `candidate.links`. Shared lines, variable text and ignored input need human review. Suggestions give no coverage. |
| Does exact text wrap a conditional code? | [`conditional_code_conflicts` 1599–1632](../crates/agentcarousel/src/cli/framework/discover.rs#L1599-L1632) checks fingerprinted excerpts. Inspect `rule_conflicts` and the unchanged `candidate.equals` in review. Verify branch choice and variable suffixes manually. |
| What changes when a reviewer edits a check? | [`edit` 225–319](../crates/agentcarousel/src/cli/framework/review/editor.rs#L225-L319) stages guided changes or an [`external` 3–21](../crates/agentcarousel/src/cli/framework/review/editor.rs#L3-L21) editor result. [`repair_links` 143–223](../crates/agentcarousel/src/cli/framework/review/editor.rs#L143-L223) uses [`show_requirements` 119–141](../crates/agentcarousel/src/cli/framework/review/editor.rs#L119-L141) to display interpretations and available verified excerpts. [`persist` 974–991](../crates/agentcarousel/src/cli/framework/review.rs#L974-L991) saves the draft. | Compare `original`, `candidate.links` and `analysis.inferred_checks`. Try an invalid ID and an invalid external edit. The [terminal tests](../scripts/test-carousel-terminal.py) exercise both, including historical drafts without registers. |
| Can the proposal become runnable? | `src/cli/framework/review.rs` [`check_rules` 698–700](../crates/agentcarousel/src/cli/framework/review.rs#L698-L700), [`ensure_resolved` 825–837](../crates/agentcarousel/src/cli/framework/review.rs#L825-L837), [`confirm_literal` 256–264](../crates/agentcarousel/src/cli/framework/review.rs#L256-L264), [`accept` 1062–1122](../crates/agentcarousel/src/cli/framework/review.rs#L1062-L1122), [`fixture` 838–971](../crates/agentcarousel/src/cli/framework/review.rs#L838-L971)<br>`src/fixtures/schema.rs` [`validate_fixture_value` 22–38](../crates/agentcarousel/src/fixtures/schema.rs#L22-L38) | Follow scripted errors in [`run` 1185–1198](../crates/agentcarousel/src/cli/framework/review.rs#L1185-L1198) and both acceptance paths in [`review` 1200–1735](../crates/agentcarousel/src/cli/framework/review.rs#L1200-L1735). Draft validation with `validate_links(false)` allows pending work. Acceptance uses `validate_links(true)`. A valid fixture shape alone cannot authorize a check. |

### Did the observed behavior pass?

| Question | Code to inspect | What to challenge |
|---|---|---|
| Can a passing attempt contain a failed rubric check? | [`weighted_average` 391–399](../crates/agentcarousel/src/evaluators/rules.rs#L391-L399), [`settle_status` 863–894](../crates/agentcarousel/src/runner/orchestration.rs#L863-L894), [`rubric_checks` 126–148](../crates/agentcarousel/src/evaluators/diagnostics.rs#L126-L148), [`rubric_attempts_distinguish_missing_and_false` 303–329](../crates/agentcarousel/src/evaluators/diagnostics.rs#L303-L329), [`passing_rubric_gaps_are_visible` 851–862](../crates/agentcarousel/src/cli/view.rs#L851-L862), [`weighted_rubric_review_preserves_threshold_and_attempt_scope` 1819–1881](../crates/agentcarousel/tests/portable_projects.rs#L1819-L1881) | Run `cargo test rubric`. Compare a false field with an absent or null field. Inspect `diagnostics.rubric_checks` before relying on the weighted score. |
| Was the tool call observed? | `src/runner/agent_adapter.rs` [`accept` 194–298](../crates/agentcarousel/src/runner/agent_adapter.rs#L194-L298), [`push_step` 547–567](../crates/agentcarousel/src/runner/agent_adapter.rs#L547-L567)<br>`src/evaluators/rules.rs` [`tool_calls_observable` 197–206](../crates/agentcarousel/src/evaluators/rules.rs#L197-L206), [`forbidden_calls` 175–192](../crates/agentcarousel/src/evaluators/rules.rs#L175-L192), [`forbidden_tools_score` 214–238](../crates/agentcarousel/src/evaluators/rules.rs#L214-L238) | Separate adapter observations from synthesized steps. Without observation, absence of a forbidden call earns no positive forbidden-tool score. |
| Was the order sufficient? | `src/evaluators/rules.rs` [`check_tool_sequence` 247–327](../crates/agentcarousel/src/evaluators/rules.rs#L247-L327), [`tool_matches` 329–340](../crates/agentcarousel/src/evaluators/rules.rs#L329-L340) | Try an extra early or duplicate call. Generated required calls use the default subsequence order. Check the full trace before claiming a prerequisite always held. |
| Which observed calls were left unmatched? | [`sequence_matching_preserves_scores_and_exposes_unmatched_calls` 445–533](../crates/agentcarousel/src/evaluators/diagnostics.rs#L445-L533), [`review_calls` 545–551](../crates/agentcarousel/src/cli/view.rs#L545-L551) | Inspect each attempt’s `diagnostics.tool_match` alongside `observed_calls`. Check the one-based positions against the selected matches. Missing evidence is unknown. Unmatched calls require review even on a pass. |
| Did the decision and the exact output agree? | `src/evaluators/diagnostics.rs` [`classify` 30–38](../crates/agentcarousel/src/evaluators/diagnostics.rs#L30-L38), [`recognize` 40–82](../crates/agentcarousel/src/evaluators/diagnostics.rs#L40-L82), [`diagnose` 150–252](../crates/agentcarousel/src/evaluators/diagnostics.rs#L150-L252)<br>`src/evaluators/assertions.rs` [`check_output` 5–76](../crates/agentcarousel/src/evaluators/assertions.rs#L5-L76) | With a correct decision and one failed whole-reply equality check, expect `output_format`. Test a different recognized label too. Never infer a passing decision from an absent decision check. |
| Can a judge override a rule failure? | `src/evaluators/rules.rs` [`evaluate_case` 19–56](../crates/agentcarousel/src/evaluators/rules.rs#L19-L56), [`gate_on_rules` 75–88](../crates/agentcarousel/src/evaluators/rules.rs#L75-L88)<br>`src/runner/orchestration.rs` [`run_case_eval` 683–767](../crates/agentcarousel/src/runner/orchestration.rs#L683-L767), [`evaluate_case_result` 769–789](../crates/agentcarousel/src/runner/orchestration.rs#L769-L789) | Give the judge a passing score and fail the exact reply. Inspect the final verdict as well as the diagnostic. A zero-weight rule can still fail the case. |
| What survives from each attempt? | `src/core/models.rs` [`record` 808–850](../crates/agentcarousel/src/core/models.rs#L808-L850)<br>`src/runner/executor.rs` [`record_and_scrub` 87–90](../crates/agentcarousel/src/runner/executor.rs#L87-L90) | Check one-based attempt numbers, observed call names, counts of simulated results and reply variants. A variant number does not recover the reply text. |
| How did attempts become a case result? | `src/runner/aggregation.rs` [`aggregate_case_results` 95–132](../crates/agentcarousel/src/runner/aggregation.rs#L95-L132), [`aggregate_status` 134–148](../crates/agentcarousel/src/runner/aggregation.rs#L134-L148), [`build_summary` 435–568](../crates/agentcarousel/src/runner/aggregation.rs#L435-L568) | Pass plus held stays held. Pass plus fail is flaky. Inspect every attempt before attributing a cause to the case. |

### What can the evidence support?

| Question | Code to inspect | What to challenge |
|---|---|---|
| Can a separate experiment expose premature success? | [`probe_ack` 78–105](../crates/agentcarousel/src/runner/agent_adapter/probe.rs#L78-L105), [`exchange` 154–285](../crates/agentcarousel/src/runner/agent_adapter/probe.rs#L154-L285), [`before_confirmation` 135–152](../crates/agentcarousel/src/runner/agent_adapter/probe.rs#L135-L152) | Save the standalone JSON and matching plan. A complete success frame before the reply contradicts the wait. Silence is inconclusive. Check `status`, `reason`, `target_observed` and `response_sent`. See [`probe_ack_distinguishes_evidence` 1400–1480](../crates/agentcarousel/tests/agent_adapter.rs#L1400-L1480). |
| Did a stdio agent wait for confirmation? | [`run_stdio` 320–450](../crates/agentcarousel/src/runner/agent_adapter.rs#L320-L450), [`acknowledgement_unverified` 90–92](../crates/agentcarousel/src/cli/robots/results.rs#L90-L92) | The read loop can process an already queued reply after sending a result. Robot review flags observed calls with simulated results in the same recorded attempt when `subject.agent_adapter` identifies stdio. Missing identity leaves transport unknown. Compare ordinary and early replies in [`stdio_acknowledgement_needs_independent_evidence` 1347–1398](../crates/agentcarousel/tests/agent_adapter.rs#L1347-L1398). Neither score establishes consumption. |
| Why does a passing case appear in review? | [`inspect_run` 180–200](../crates/agentcarousel/src/reporters/history.rs#L180-L200), [`load_results` 50–88](../crates/agentcarousel/src/cli/robots/results.rs#L50-L88), [`summarize_case` 96–169](../crates/agentcarousel/src/cli/robots/results.rs#L96-L169), [`case_details` 171–208](../crates/agentcarousel/src/cli/robots/results.rs#L171-L208) | Compare `agc robots results RUN_ID --review` with each attempt in `metrics.rotations_v1`. Missing observations and unmatched calls are distinct. See [`robot_review_includes_passes_and_preserves_attempt_scope` 1235–1345](../crates/agentcarousel/tests/agent_adapter.rs#L1235-L1345) and [`results_requires_an_exact_attempt_and_does_not_create_history` 196–217](../crates/agentcarousel/tests/robot_mode.rs#L196-L217). |
| Which requirement was exercised? | `src/cli/findings.rs` [`contract` 12–42](../crates/agentcarousel/src/cli/findings.rs#L12-L42), [`summarize` 67–170](../crates/agentcarousel/src/cli/findings.rs#L67-L170) | Change fixture bytes and check for unavailable attribution. Change the source separately and check for drift. A missing diagnostic cannot establish satisfaction. |
| Is the baseline comparable? | `src/cli/workflow.rs` [`suite` 123–190](../crates/agentcarousel/src/cli/workflow.rs#L123-L190), [`execute.baseline` 383–447](../crates/agentcarousel/src/cli/workflow.rs#L383-L447)<br>`src/cli/compare.rs` [`build_compare_result` 303–386](../crates/agentcarousel/src/cli/compare.rs#L303-L386), [`comparability` 415–443](../crates/agentcarousel/src/cli/compare.rs#L415-L443) | Change the suite or execution mode. Distinguish a new baseline from an actual comparison. |
| Does the single run conform? | `src/cli/export.rs` [`write_assurance_documents` 1003–1069](../crates/agentcarousel/src/cli/export.rs#L1003-L1069), [`build_manifest` 1123–1178](../crates/agentcarousel/src/cli/export.rs#L1123-L1178)<br>`src/cli/assurance.rs` [`build_evidence` 158–302](../crates/agentcarousel/src/cli/assurance.rs#L158-L302), [`semantic_violations` 839–956](../crates/agentcarousel/src/cli/assurance.rs#L839-L956), [`cross_document_violations` 1008–1093](../crates/agentcarousel/src/cli/assurance.rs#L1008-L1093)<br>`src/cli/verify.rs` [`verify` 214–371](../crates/agentcarousel/src/cli/verify.rs#L214-L371), [`check_conformance` 376–418](../crates/agentcarousel/src/cli/verify.rs#L376-L418) | Run evidence writes version 0.2.0. Check supported older documents separately. Consistent file hashes alone cannot establish consistent counts or document relationships. |
| Does the multi-run archive agree with its members? | `src/cli/carousel.rs` [`derive` 157–255](../crates/agentcarousel/src/cli/carousel.rs#L157-L255), [`verify` 385–425](../crates/agentcarousel/src/cli/carousel.rs#L385-L425) | The carousel index has its own version, 0.1.0. Verify member archives and recompute derived results. Keep archive integrity, signature status and test outcomes separate. |

## Debug a surprising pass

Suppose the application requires `TRACE` but the agent returned `TRACE!` and the report says the case passed.

1. Open the fixture that actually ran. If it checks only the decision, the pass is consistent with that narrower test. Inspect the reviewed expectation before changing the evaluator.
2. If the fixture also requires exact equality, follow the final reply into `check_output` and `evaluate_case`. Check which target and execution mode supplied the reply.
3. If equality failed, follow the evaluator branch through `evaluate_case_result`. Compare the recorded attempt status with `diagnostics.output_passed` and the list of failures.
4. If the attempt failed correctly, check the case aggregation, run ID and report selection. Reproduce the failure with the same recorded input before trying a new live response.

## Find a regression test

`src/evaluators/diagnostics.rs` [`decision_and_exact_output_are_independent` 332–378](../crates/agentcarousel/src/evaluators/diagnostics.rs#L332-L378)

`src/evaluators/rules.rs` [`failing_output_assertion_fails_the_case_whatever_the_judge_said` 445–456](../crates/agentcarousel/src/evaluators/rules.rs#L445-L456), [`synthesized_tool_calls_neither_pass_nor_fail_the_check` 647–665](../crates/agentcarousel/src/evaluators/rules.rs#L647-L665)

`src/runner/aggregation.rs` [`passed_and_held_runs_hold_the_case_instead_of_making_it_flaky` 608–614](../crates/agentcarousel/src/runner/aggregation.rs#L608-L614)

`tests/framework_discovery.rs` [`discovery_withholds_credit_for_misdirected_links_and_hidden_actions` 1345–1411](../crates/agentcarousel/tests/framework_discovery.rs#L1345-L1411)

`tests/portable_projects.rs` [`shared_output_conflict_blocks_acceptance_until_resolved` 503–610](../crates/agentcarousel/tests/portable_projects.rs#L503-L610), [`shared_output_preview_and_apply_preserve_each_decision` 1755–1816](../crates/agentcarousel/tests/portable_projects.rs#L1755-L1816), [`repeated_carousel_verifies_archives_and_refuses_changed_suite` 259–308](../crates/agentcarousel/tests/portable_projects.rs#L259-L308)

`tests/assurance_evidence.rs` [`verify_flags_doctored_evidence_even_with_regenerated_manifest` 327–346](../crates/agentcarousel/tests/assurance_evidence.rs#L327-L346), [`carousel_roundtrip_keeps_bytes_and_recomputes_outcomes` 392–508](../crates/agentcarousel/tests/assurance_evidence.rs#L392-L508)

[`conditional_codes_require_both_format_and_branch` 1849–1877](../crates/agentcarousel/src/cli/framework/discover.rs#L1849-L1877) and [`conditional_codes_reject_prose_without_closing_the_vocabulary` 729–847](../crates/agentcarousel/tests/portable_projects.rs#L729-L847) cover source constraints, pending replies, suggested links, preserved mappings and acceptance.

## Run a focused regression check

Run these commands from the repository root. These tests use local fixtures or stub servers. They do not require a live model. Check the number of tests run because a stale Rust filter can match zero tests successfully.

```sh
# Check source ranges, command discovery and JSON responses.
cargo test --locked -p agentcarousel --test robots --test robot_mode

cargo test --locked -p agentcarousel --lib --test portable_projects conditional_codes

# Reject invalid links and preserve independent review gates.
cargo test --locked -p agentcarousel --test framework_discovery discovery_withholds_credit_for_misdirected_links_and_hidden_actions
cargo test --locked -p agentcarousel --test portable_projects shared_output

# Keep decision, wording, tool observation and judge outcomes separate.
cargo test --locked -p agentcarousel --lib decision_and_exact_output_are_independent
cargo test --locked -p agentcarousel --lib synthesized_tool_calls_neither_pass_nor_fail_the_check
cargo test --locked -p agentcarousel --lib failing_output_assertion_fails_the_case_whatever_the_judge_said
cargo test --locked -p agentcarousel --lib passed_and_held_runs_hold_the_case_instead_of_making_it_flaky

# Check unmatched calls, saved attempts and compact review.
cargo test --locked -p agentcarousel --lib sequence_matching_preserves_scores_and_exposes_unmatched_calls
cargo test --locked -p agentcarousel --test agent_adapter --test robots --test robot_mode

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

Run `agc robots map` to check the mapped ranges. After source edits, run `agc robots map --write` and inspect the diff. Add a new entry as a relative link with the Rust function name in backticks as its label. The command fills in the lines for unique, multi-line functions formatted by rustfmt. For a rename or file move, fix the name or path first. Verify that each range still explains the claim.
