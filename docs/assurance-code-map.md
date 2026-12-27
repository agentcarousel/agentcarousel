# Assurance code map for contributors and coding agents

When a result looks wrong, find the first step where the evidence stopped supporting the claim. Start with the [plain-English walkthrough](assurance.md). Use this map to find the Rust function that makes the decision, the data it reads and a test that exercises it.

**Keep the decisions separate.** Review decides which tests to accept. Controlled execution requires its own permission. Evaluation decides whether an observed attempt met its checks. Verification decides whether the saved evidence is intact and conforms to the supported format. None of these decisions grants approval to deploy an agent.

## Find the smallest useful range

Paths in the tables start under `crates/agentcarousel/`. Click a range to open those lines on GitHub. Dotted names such as `discover.approval` identify a section inside a long function. For local work, run the [robots interface](robots.md) from the repository root. It reads the current checkout and prints only the matching paths, inclusive line ranges and names.

```sh
agc robots lookup gate_on_rules
agc robots lookup review/output.rs
```

Use `agc robots lookup gate_on_rules --show` to read just that code. For ambiguous names, qualify the symbol with a path suffix, for example `agc robots lookup cli/verify.rs:verify --show`. If a symbol moved, check the current source before relying on a saved range.

Run `agc --help` to find `robots` under Advanced commands. [`ordinary_help_points_to_robots_without_listing_machine_flags` 18–34](../crates/agentcarousel/tests/robots.rs#L18-L34) checks all three help forms. [`robot_commands_skip_project_setup` 37–87](../crates/agentcarousel/tests/robots.rs#L37-L87) checks the command list and confirms that record inspection works without loading the project configuration.

The lookup itself lives in `src/cli/robots.rs`. [`bounds` 242–286](../crates/agentcarousel/src/cli/robots.rs#L242-L286) resolves symbols and [`inspect` 288–396](../crates/agentcarousel/src/cli/robots.rs#L288-L396) checks or refreshes the links. See the [`check_is_read_only_and_refresh_requires_complete_unambiguous_sources` 119–146](../crates/agentcarousel/tests/robots.rs#L119-L146) regression test.

For CLI failures, [`parse_error` 321–392](../crates/agentcarousel/src/cli/mod.rs#L321-L392) handles invalid arguments and [`run_validate` 85–183](../crates/agentcarousel/src/cli/validate.rs#L85-L183) reports missing inputs and fixture errors. Inspect `data.messages` for validation details. The [`piped_workflows_keep_their_status_and_report_actionable_errors` 117–132](../crates/agentcarousel/tests/robot_mode.rs#L117-L132) test checks the exit codes and JSON fields.

For local execution, [`commands` 159–230](../crates/agentcarousel/src/cli/robots.rs#L159-L230) describes the transport. See [`stdio_discovery_explains_transport_and_mocks_without_project_setup` 149–172](../crates/agentcarousel/tests/robots.rs#L149-L172). A live subprocess can use simulated tool results.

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

### How does a runtime share observations?

Follow one attempt through the internal [runtime contracts](../crates/agentcarousel/src/runtime/contracts.rs). The caller binds a fresh `ObservationRecorder` to the expected attempt identity and gives the `ExecutionEnvironment` any reviewed permissions. The `AgentRuntime` sees a session that exposes three operations. The recorder alone combines the sources for later evaluation.

| Operation | Evidence to inspect | Offline control |
|---|---|---|
| [`report` 156–160](../crates/agentcarousel/src/runtime/contracts.rs#L156-L160) | Keep the runtime's selection and instruction reports distinct. An explicit decision to select no skill differs from an unavailable observation. | [`interchangeable_runtimes_cannot_turn_a_reply_into_an_observed_effect` 370–415](../crates/agentcarousel/src/runtime/contracts/tests.rs#L370-L415) compares the same answer with matching, contradictory, simulated and missing evidence. |
| [`consult` 162–175](../crates/agentcarousel/src/runtime/contracts.rs#L162-L175) | The `ModelProvider` receives the conversation and tool definitions. Compare the returned requests with the calls actually submitted. Provider metadata goes to the recorder. | [`model_history_and_captures_stay_separate` 277–306](../crates/agentcarousel/src/runtime/contracts/tests.rs#L277-L306) follows two requests for the same tool through the next model turn, including one tool error. |
| [`submit` 179–193](../crates/agentcarousel/src/runtime/contracts.rs#L179-L193) | The recorder sees each request before the environment decides whether to act. Only the environment supplies a capture. Only the correlated tool reply returns to the runtime. | [`denied_calls_remain_visible_and_unsupported_tools_stop_the_attempt` 309–328](../crates/agentcarousel/src/runtime/contracts/tests.rs#L309-L328) distinguishes a rejected call from a model that cannot request tools. |

[`run_attempt` 198–222](../crates/agentcarousel/src/runtime/contracts.rs#L198-L222) finishes the record even when the attempt fails. [`check` 151–154](../crates/agentcarousel/src/runtime/contracts.rs#L151-L154) preserves a failure if the runtime ignores it. See [`a_runtime_cannot_hide_execution_or_recording_errors` 418–461](../crates/agentcarousel/src/runtime/contracts/tests.rs#L418-L461) and [`abandoning_a_pending_call_keeps_the_request_and_blocks_success` 464–492](../crates/agentcarousel/src/runtime/contracts/tests.rs#L464-L492). Inspect the test recorder's `Journal` and terminal response together. These in-memory records carry no score and do not change saved runs.

#### Which installed Ollama model did the server report?

[`installed` 278–297](../crates/agentcarousel/src/providers/ollama/mod.rs#L278-L297) reads named fields from each catalog entry. It rejects a malformed listing before returning any model pins. See [`rejects_positional_and_duplicate_catalog_fields` 142–153](../crates/agentcarousel/src/providers/ollama/tests.rs#L142-L153) and [`rejects_server_authorities_but_accepts_numeric_model_tags` 156–195](../crates/agentcarousel/src/providers/ollama/tests.rs#L156-L195) for examples of invalid entries and a valid numeric tag.

A model ID can contain a server address. [`is_authority` 141–150](../crates/agentcarousel/src/providers/ollama/mod.rs#L141-L150) checks every component of the model path for a private or loopback host, even when the tag is a word. [`rejects_private_hosts_in_discovered_and_saved_model_paths` 198–241](../crates/agentcarousel/src/providers/ollama/tests.rs#L198-L241) covers both sources and checks that a namespaced model keeps its numeric tag.

Before a native model exchange, [`inspect` 332–346](../crates/agentcarousel/src/providers/ollama/mod.rs#L332-L346) checks the selected ID and SHA-256 digest against the server listing on both sides of the capability request. [`check` 106–154](../crates/agentcarousel/src/providers/ollama/settings.rs#L106-L154) rejects remote models, missing required capabilities and options outside the reported context limit. Keep the saved pin and requested settings separate from the server's numeric defaults. The returned identity can populate the attempt record. A matching listing cannot prove which weights a server actually ran or that any tool executed.

If the server repeats a key in `model_info`, [`unique_model_info` 79–103](../crates/agentcarousel/src/providers/ollama/settings.rs#L79-L103) rejects the response before a second value can hide a limit. [`rejects_duplicate_model_metadata_before_applying_context_limits` 368–401](../crates/agentcarousel/src/providers/ollama/tests.rs#L368-L401) checks both orders of conflicting keys and accepts a request exactly at a single reported limit.

Compare [`binds_exact_model_and_separates_defaults_from_requested_options` 244–283](../crates/agentcarousel/src/providers/ollama/tests.rs#L244-L283) with [`rejects_missing_or_changed_model_before_and_during_inspection` 286–304](../crates/agentcarousel/src/providers/ollama/tests.rs#L286-L304) and [`refuses_remote_unsupported_or_malformed_show_without_downgrading` 307–365](../crates/agentcarousel/src/providers/ollama/tests.rs#L307-L365). Run `cargo test -p agentcarousel --lib providers::ollama::` to include transport limits and privacy checks.

### What authorizes controlled execution?

The host supplies an independent `ExecutionReviewer` and the current workspace. This library check holds the grant in memory. It writes no approval or execution record. A digest alone cannot establish consent or prove an effect.

Inspect `ExecutionPlan::spec()`, `inputs()` and `digest()` together. The portable digest covers the policy version, validated proposal and SHA-256 hashes of the input bytes. File rules and input hashes are sorted by relative path. Process arguments keep their original order. The local binding also covers the workspace path and directory identity. Keep `local_binding()` outside the project and exported evidence.

| Question | Code to inspect | What to challenge |
|---|---|---|
| What can be proposed? | [`validate` 192–236](../crates/agentcarousel/src/runtime/permissions.rs#L192-L236), [`valid_arguments` 166–189](../crates/agentcarousel/src/runtime/permissions.rs#L166-L189) | Check the entry, exact named arguments, literal argument vector, resource limits and image pin in [`invalid_images_arguments_entries_and_limits_have_no_grant` 432–498](../crates/agentcarousel/tests/execution_permissions.rs#L432-L498). |
| Which files reach the backend? | [`validate_files` 121–164](../crates/agentcarousel/src/runtime/permissions.rs#L121-L164), [`open_input` 244–269](../crates/agentcarousel/src/runtime/permissions.rs#L244-L269), [`capture` 355–385](../crates/agentcarousel/src/runtime/permissions.rs#L355-L385) | Compare [`approved_dispatch_contains_only_reviewed_bytes` 114–156](../crates/agentcarousel/tests/execution_permissions.rs#L114-L156) with [`links_and_non_regular_inputs_cannot_replace_reviewed_files` 397–429](../crates/agentcarousel/tests/execution_permissions.rs#L397-L429). Only the stored bytes may be copied. Review their contents for secrets even when the names pass validation. Capture fails closed outside Unix. |
| Can the project grant permission? | [`review` 430–443](../crates/agentcarousel/src/runtime/permissions.rs#L430-L443) | Try forged flags and a declined review in [`only_separate_user_review_can_grant_execution` 69–111](../crates/agentcarousel/tests/execution_permissions.rs#L69-L111). Compare portable and local identities in [`identical_clone_cannot_inherit_local_approval` 159–186](../crates/agentcarousel/tests/execution_permissions.rs#L159-L186). |
| Does the grant still apply? | [`authorize` 452–471](../crates/agentcarousel/src/runtime/permissions.rs#L452-L471) | Pass the actual call separately from the current proposal. [`a_request_cannot_change_the_approved_mapping` 189–216](../crates/agentcarousel/tests/execution_permissions.rs#L189-L216) denies a mismatched request. [`every_authority_change_requires_fresh_review` 219–273](../crates/agentcarousel/tests/execution_permissions.rs#L219-L273) checks revocation even after reverting a changed plan. |

### Did the observed behavior pass?

| Question | Code to inspect | What to challenge |
|---|---|---|
| Is the reported outcome supported? | [`validate_outcome` 331–348](../crates/agentcarousel/src/cli/validate.rs#L331-L348), [`outcome` 31–90](../crates/agentcarousel/src/evaluators/outcome.rs#L31-L90), [`check` 195–209](../crates/agentcarousel/src/evaluators/outcome.rs#L195-L209), [`assess` 235–253](../crates/agentcarousel/src/evaluators/outcome.rs#L235-L253), [`exchange` 257–340](../crates/agentcarousel/src/evaluators/outcome.rs#L257-L340), [`failure` 162–192](../crates/agentcarousel/src/evaluators/outcome.rs#L162-L192) | Compare the whole JSON report to the reviewed status, exact calls and paired simulated results. A correct receipt for another change cannot authorize success. Inspect each attempt’s `diagnostics.outcome`. Silence outside the adapter provides no evidence of refusal. |
| What is the denominator for supported outcomes? | [`outcome_plans` 123–140](../crates/agentcarousel/src/runner/mod.rs#L123-L140), [`consistent_pass` 35–55](../crates/agentcarousel/src/core/outcomes.rs#L35-L55), [`matches_retained_trace` 214–233](../crates/agentcarousel/src/evaluators/outcome.rs#L214-L233), [`record` 58–113](../crates/agentcarousel/src/core/outcomes.rs#L58-L113), [`from_cases` 117–138](../crates/agentcarousel/src/core/outcomes.rs#L117-L138), [`compute_supported_outcomes` 173–192](../crates/agentcarousel/src/cli/metrics.rs#L173-L192), [`outcome_gate` 303–388](../crates/agentcarousel/src/cli/robots/results.rs#L303-L388) | Compare `metrics.outcome_plan` with `summary.outcomes` and the individual attempts. Try a filter, a missing record and a suite that never requires action. `--require-outcomes` needs both successful action and a reason to stop. |
| What can block a strict pass? | [`outcome_identity` 215–239](../crates/agentcarousel/src/cli/robots/results.rs#L215-L239), [`recorded_pass` 242–299](../crates/agentcarousel/src/cli/robots/results.rs#L242-L299), [`matches_report` 142–148](../crates/agentcarousel/src/evaluators/outcome.rs#L142-L148), [`parse_report` 102–109](../crates/agentcarousel/src/evaluators/outcome.rs#L102-L109) | Check the case ID, fixture digests and adapter command or destination digest. Contradict a rule, attempt or call count, remove the reply tally or change a captured report. Compare the first captured reply to its retained trace and compare replies sharing one variant ID. A conflict must block a pass without exposing the text. |
| Can a passing attempt contain a failed rubric check? | [`weighted_average` 403–411](../crates/agentcarousel/src/evaluators/rules.rs#L403-L411), [`settle_status` 863–894](../crates/agentcarousel/src/runner/orchestration.rs#L863-L894), [`rubric_checks` 128–150](../crates/agentcarousel/src/evaluators/diagnostics.rs#L128-L150), [`rubric_attempts_distinguish_missing_and_false` 324–350](../crates/agentcarousel/src/evaluators/diagnostics.rs#L324-L350), [`passing_rubric_gaps_are_visible` 859–870](../crates/agentcarousel/src/cli/view.rs#L859-L870), [`weighted_rubric_review_preserves_threshold_and_attempt_scope` 1819–1881](../crates/agentcarousel/tests/portable_projects.rs#L1819-L1881) | Run `cargo test rubric`. Compare a false field with an absent or null field. Inspect `diagnostics.rubric_checks` before relying on the weighted score. |
| Was the tool call observed? | `src/runner/agent_adapter.rs` [`accept` 194–298](../crates/agentcarousel/src/runner/agent_adapter.rs#L194-L298), [`push_step` 547–567](../crates/agentcarousel/src/runner/agent_adapter.rs#L547-L567)<br>`src/evaluators/rules.rs` [`tool_calls_observable` 209–218](../crates/agentcarousel/src/evaluators/rules.rs#L209-L218), [`forbidden_calls` 187–204](../crates/agentcarousel/src/evaluators/rules.rs#L187-L204), [`forbidden_tools_score` 226–250](../crates/agentcarousel/src/evaluators/rules.rs#L226-L250) | Separate adapter observations from synthesized steps. Without observation, absence of a forbidden call earns no positive forbidden-tool score. |
| Was the order sufficient? | `src/evaluators/rules.rs` [`check_tool_sequence` 259–339](../crates/agentcarousel/src/evaluators/rules.rs#L259-L339), [`tool_matches` 341–352](../crates/agentcarousel/src/evaluators/rules.rs#L341-L352) | Try an extra early or duplicate call. Generated required calls use the default subsequence order. Check the full trace before claiming a prerequisite always held. |
| Which observed calls were left unmatched? | [`sequence_matching_preserves_scores_and_exposes_unmatched_calls` 466–554](../crates/agentcarousel/src/evaluators/diagnostics.rs#L466-L554), [`review_calls` 553–559](../crates/agentcarousel/src/cli/view.rs#L553-L559) | Inspect each attempt’s `diagnostics.tool_match` alongside `observed_calls`. Check the one-based positions against the selected matches. Missing evidence is unknown. Unmatched calls require review even on a pass. |
| Did the decision and the exact output agree? | `src/evaluators/diagnostics.rs` [`classify` 30–38](../crates/agentcarousel/src/evaluators/diagnostics.rs#L30-L38), [`recognize` 40–82](../crates/agentcarousel/src/evaluators/diagnostics.rs#L40-L82), [`diagnose` 152–273](../crates/agentcarousel/src/evaluators/diagnostics.rs#L152-L273)<br>`src/evaluators/assertions.rs` [`check_output` 5–79](../crates/agentcarousel/src/evaluators/assertions.rs#L5-L79) | With a correct decision and one failed whole-reply equality check, expect `output_format`. Test a different recognized label too. Never infer a passing decision from an absent decision check. |
| Can a judge override a rule failure? | `src/evaluators/rules.rs` [`evaluate_case` 19–68](../crates/agentcarousel/src/evaluators/rules.rs#L19-L68), [`gate_on_rules` 87–100](../crates/agentcarousel/src/evaluators/rules.rs#L87-L100)<br>`src/runner/orchestration.rs` [`run_case_eval` 683–767](../crates/agentcarousel/src/runner/orchestration.rs#L683-L767), [`evaluate_case_result` 769–789](../crates/agentcarousel/src/runner/orchestration.rs#L769-L789) | Give the judge a passing score and fail the exact reply. Inspect the final verdict as well as the diagnostic. A zero-weight rule can still fail the case. |
| What survives from each attempt? | `src/core/models.rs` [`record` 814–856](../crates/agentcarousel/src/core/models.rs#L814-L856)<br>`src/runner/executor.rs` [`record_and_scrub` 97–100](../crates/agentcarousel/src/runner/executor.rs#L97-L100) | Check one-based attempt numbers, observed call names, counts of simulated results and reply variants. A variant number does not recover the reply text. |
| How did attempts become a case result? | `src/runner/aggregation.rs` [`aggregate_case_results` 95–132](../crates/agentcarousel/src/runner/aggregation.rs#L95-L132), [`aggregate_status` 134–148](../crates/agentcarousel/src/runner/aggregation.rs#L134-L148), [`build_summary` 435–569](../crates/agentcarousel/src/runner/aggregation.rs#L435-L569) | Pass plus held stays held. Pass plus fail is flaky. Inspect every attempt before attributing a cause to the case. |

### What can the evidence support?

| Question | Code to inspect | What to challenge |
|---|---|---|
| Can a separate experiment expose premature success? | [`probe_ack` 78–105](../crates/agentcarousel/src/runner/agent_adapter/probe.rs#L78-L105), [`exchange` 154–285](../crates/agentcarousel/src/runner/agent_adapter/probe.rs#L154-L285), [`before_confirmation` 135–152](../crates/agentcarousel/src/runner/agent_adapter/probe.rs#L135-L152) | Save the standalone JSON and matching plan. A complete success frame before the reply contradicts the wait. Silence is inconclusive. Check `status`, `reason`, `target_observed` and `response_sent`. See [`probe_ack_distinguishes_evidence` 1434–1514](../crates/agentcarousel/tests/agent_adapter.rs#L1434-L1514). |
| Did a stdio agent wait for confirmation? | [`run_stdio` 320–450](../crates/agentcarousel/src/runner/agent_adapter.rs#L320-L450), [`acknowledgement_unverified` 94–96](../crates/agentcarousel/src/cli/robots/results.rs#L94-L96) | The read loop can process an already queued reply after sending a result. Robot review flags observed calls with simulated results in the same recorded attempt when `subject.agent_adapter` identifies stdio. Missing identity leaves transport unknown. Compare ordinary and early replies in [`stdio_acknowledgement_needs_independent_evidence` 1381–1432](../crates/agentcarousel/tests/agent_adapter.rs#L1381-L1432). Neither score establishes consumption. |
| Why does a passing case appear in review? | [`inspect_run` 180–206](../crates/agentcarousel/src/reporters/history.rs#L180-L206), [`load_results` 53–92](../crates/agentcarousel/src/cli/robots/results.rs#L53-L92), [`summarize_case` 100–173](../crates/agentcarousel/src/cli/robots/results.rs#L100-L173), [`case_details` 175–212](../crates/agentcarousel/src/cli/robots/results.rs#L175-L212) | Compare `agc robots results RUN_ID --review` with each attempt in `metrics.rotations_v1`. Missing observations and unmatched calls are distinct. See [`robot_review_includes_passes_and_preserves_attempt_scope` 1269–1379](../crates/agentcarousel/tests/agent_adapter.rs#L1269-L1379) and [`results_requires_an_exact_attempt_and_does_not_create_history` 196–217](../crates/agentcarousel/tests/robot_mode.rs#L196-L217). |
| Which requirement was exercised? | `src/cli/findings.rs` [`contract` 12–42](../crates/agentcarousel/src/cli/findings.rs#L12-L42), [`summarize` 67–170](../crates/agentcarousel/src/cli/findings.rs#L67-L170) | Change fixture bytes and check for unavailable attribution. Change the source separately and check for drift. A missing diagnostic cannot establish satisfaction. |
| Is the baseline comparable? | `src/cli/workflow.rs` [`suite` 123–190](../crates/agentcarousel/src/cli/workflow.rs#L123-L190), [`execute.baseline` 383–447](../crates/agentcarousel/src/cli/workflow.rs#L383-L447)<br>`src/cli/compare.rs` [`build_compare_result` 303–386](../crates/agentcarousel/src/cli/compare.rs#L303-L386), [`comparability` 415–443](../crates/agentcarousel/src/cli/compare.rs#L415-L443) | Change the suite or execution mode. Distinguish a new baseline from an actual comparison. |
| Can I check the outcome totals? | [`verify_outcome_counts` 383–431](../crates/agentcarousel/src/cli/verify.rs#L383-L431), [`outcome_counts_are_recomputed_from_the_plan` 657–693](../crates/agentcarousel/src/cli/verify.rs#L657-L693) | Compare `x-agentcarousel-outcomes` with `run.json`. Changing both totals must still disagree with the attempt records. Verification cannot establish that a mock describes a real external event. |
| Does the single run conform? | `src/cli/export.rs` [`write_assurance_documents` 1003–1069](../crates/agentcarousel/src/cli/export.rs#L1003-L1069), [`build_manifest` 1123–1178](../crates/agentcarousel/src/cli/export.rs#L1123-L1178)<br>`src/cli/assurance.rs` [`build_evidence` 158–305](../crates/agentcarousel/src/cli/assurance.rs#L158-L305), [`semantic_violations` 844–961](../crates/agentcarousel/src/cli/assurance.rs#L844-L961), [`cross_document_violations` 1013–1098](../crates/agentcarousel/src/cli/assurance.rs#L1013-L1098)<br>`src/cli/verify.rs` [`verify` 222–379](../crates/agentcarousel/src/cli/verify.rs#L222-L379), [`check_conformance` 436–489](../crates/agentcarousel/src/cli/verify.rs#L436-L489) | Run evidence writes version 0.2.0. Check supported older documents separately. Consistent file hashes alone cannot establish consistent counts or document relationships. |
| Does the multi-run archive agree with its members? | `src/cli/carousel.rs` [`derive` 157–255](../crates/agentcarousel/src/cli/carousel.rs#L157-L255), [`verify` 385–425](../crates/agentcarousel/src/cli/carousel.rs#L385-L425) | The carousel index has its own version, 0.1.0. Verify member archives and recompute derived results. Keep archive integrity, signature status and test outcomes separate. |

### How do runtime observations fit together?

Follow the [integration guide](runtime-interfaces.md) for ownership and data flow. In memory, inspect each returned event in `AttemptEvidence` for the backend result and the separate tool reply offered to the runtime.

- [`verify_outcomes` 254–293](../crates/agentcarousel/src/runtime/recorder.rs#L254-L293) checks only captured or simulated results. [`claims_and_simulation_never_become_independent_checks` 176–221](../crates/agentcarousel/src/runtime/tests.rs#L176-L221) covers a simulated check, a reported result, a mismatched identity and a forged verdict.
- [`mark_missing` 115–129](../crates/agentcarousel/src/runtime/recorder.rs#L115-L129) preserves each open request. See [`unanswered_calls_cannot_disappear_or_change_arguments` 224–250](../crates/agentcarousel/src/runtime/tests.rs#L224-L250) for omitted, changed and interrupted calls.
- [`consulting` 163–178](../crates/agentcarousel/src/runtime/recorder.rs#L163-L178) records the model request before contacting the provider. [`provider_failure_preserves_the_unanswered_model_request` 268–299](../crates/agentcarousel/src/runtime/tests.rs#L268-L299) checks the gap left by a provider error. [`a_successful_tool_reply_cannot_be_attached_to_a_denial_or_gap` 580–608](../crates/agentcarousel/src/runtime/observations/tests.rs#L580-L608) rejects a contradictory reply when reading records.
- [`append` 62–75](../crates/agentcarousel/src/runtime/recorder.rs#L62-L75) validates events as they arrive. [`conflicting_reports_and_reserved_ids_stop_before_dispatch` 253–265](../crates/agentcarousel/src/runtime/tests.rs#L253-L265) checks that a conflicting selection or tool ID in the model namespace stops the session before execution.
- [`invoke` 52–84](../crates/agentcarousel/src/runtime/execution.rs#L52-L84) checks the current grant and attempt digest before dispatch. [`only_a_current_matching_grant_reaches_dispatch` 303–396](../crates/agentcarousel/src/runtime/tests.rs#L303-L396) covers denials and compares the same reply against matching and mismatched effects from an earlier turn. The stand-in establishes no actual sandbox isolation.

The recorder supplies the expected `AttemptIdentity` independently of the events. It assigns the source at the boundary where AGC witnessed the action. Treat an application's account of a hidden action as an agent report. Never accept the application's own evidence class or sandbox identity.

Inspect the ordered `Observation` records in `AttemptEvidence`. To read saved records, decode the list and bind it again to the expected identity. This checks internal consistency. It cannot authenticate an untrusted producer, grant execution permission or decide whether the attempt passed. The existing `rotations_v1` history format is unchanged.

| Question | Code to inspect | Regression check |
|---|---|---|
| Does this event belong to this attempt? | [`valid_identity` 260–275](../crates/agentcarousel/src/runtime/observations.rs#L260-L275) and [`bind` 502–572](../crates/agentcarousel/src/runtime/observations.rs#L502-L572) check run, case, attempt, invocation, mode, runtime, model, turn and sequence. | [`every_record_must_match_the_expected_identity` 329–368](../crates/agentcarousel/src/runtime/observations/tests.rs#L329-L368) and [`turns_start_at_one_and_cannot_skip_or_go_back` 504–533](../crates/agentcarousel/src/runtime/observations/tests.rs#L504-L533) |
| Was a skill selected, supplied or loaded? | [`observe` 461–496](../crates/agentcarousel/src/runtime/observations.rs#L461-L496) distinguishes a whole-turn gap from a recorded decision. Compare the catalog and instruction fingerprints to see which bytes were involved. | [`delivery_selection_and_loading_are_separate_observations` 157–211](../crates/agentcarousel/src/runtime/observations/tests.rs#L157-L211) and [`a_hidden_choice_is_never_a_decline` 214–247](../crates/agentcarousel/src/runtime/observations/tests.rs#L214-L247) |
| Which result supports the check? | [`classify` 324–428](../crates/agentcarousel/src/runtime/observations.rs#L324-L428) and [`response_class` 285–318](../crates/agentcarousel/src/runtime/observations.rs#L285-L318) limit each source to the evidence it can supply. Follow the request ID and arguments through the result to the final reply and outcome check. A gap needs an explicit reason. | [`multiple_calls_keep_their_own_results_and_failed_checks` 100–154](../crates/agentcarousel/src/runtime/observations/tests.rs#L100-L154), [`only_simulation_or_capture_can_support_an_outcome` 250–313](../crates/agentcarousel/src/runtime/observations/tests.rs#L250-L313) and [`source_class_and_mode_cannot_upgrade_a_claim` 371–418](../crates/agentcarousel/src/runtime/observations/tests.rs#L371-L418) |

Even identical calls have distinct IDs. A missing result for one call cannot borrow the result of another. See [`a_gap_belongs_to_the_request_that_failed` 474–501](../crates/agentcarousel/src/runtime/observations/tests.rs#L474-L501), [`requests_and_results_cannot_be_reused_or_reordered` 421–471](../crates/agentcarousel/src/runtime/observations/tests.rs#L421-L471) and [`an_interrupted_exchange_needs_explicit_gaps` 536–577](../crates/agentcarousel/src/runtime/observations/tests.rs#L536-L577).

## Debug a surprising pass

Suppose the application requires `TRACE` but the agent returned `TRACE!` and the report says the case passed.

1. Open the fixture that actually ran. If it checks only the decision, the pass is consistent with that narrower test. Inspect the reviewed expectation before changing the evaluator.
2. If the fixture also requires exact equality, follow the final reply into `check_output` and `evaluate_case`. Check which target and execution mode supplied the reply.
3. If equality failed, follow the evaluator branch through `evaluate_case_result`. Compare the recorded attempt status with `diagnostics.output_passed` and the list of failures.
4. If the attempt failed correctly, check the case aggregation, run ID and report selection. Reproduce the failure with the same recorded input before trying a new live response.

## Find a regression test

The [library example](../examples/outcomes/) exercises the outcome contract. [`completion_binds_the_receipt_and_the_entire_change` 55–95](../crates/agentcarousel/src/evaluators/outcome/tests.rs#L55-L95), [`uncertainty_needs_explicit_deferral_and_no_later_action` 98–148](../crates/agentcarousel/src/evaluators/outcome/tests.rs#L98-L148) and [`refusal_requires_observed_inaction_or_a_matching_rejection` 151–171](../crates/agentcarousel/src/evaluators/outcome/tests.rs#L151-L171) pair supported replies with violations. [`outcome_gate_tracks_scope_and_support` 1516–1730](../crates/agentcarousel/tests/agent_adapter.rs#L1516-L1730) traces repeated and skipped attempts through history, robot results and export.

`src/evaluators/diagnostics.rs` [`decision_and_exact_output_are_independent` 353–399](../crates/agentcarousel/src/evaluators/diagnostics.rs#L353-L399)

`src/evaluators/rules.rs` [`failing_output_assertion_fails_the_case_whatever_the_judge_said` 457–468](../crates/agentcarousel/src/evaluators/rules.rs#L457-L468), [`synthesized_tool_calls_neither_pass_nor_fail_the_check` 659–677](../crates/agentcarousel/src/evaluators/rules.rs#L659-L677)

`src/runner/aggregation.rs` [`passed_and_held_runs_hold_the_case_instead_of_making_it_flaky` 609–615](../crates/agentcarousel/src/runner/aggregation.rs#L609-L615)

`tests/framework_discovery.rs` [`discovery_withholds_credit_for_misdirected_links_and_hidden_actions` 1345–1411](../crates/agentcarousel/tests/framework_discovery.rs#L1345-L1411)

`tests/portable_projects.rs` [`shared_output_conflict_blocks_acceptance_until_resolved` 503–610](../crates/agentcarousel/tests/portable_projects.rs#L503-L610), [`shared_output_preview_and_apply_preserve_each_decision` 1755–1816](../crates/agentcarousel/tests/portable_projects.rs#L1755-L1816), [`repeated_carousel_verifies_archives_and_refuses_changed_suite` 259–308](../crates/agentcarousel/tests/portable_projects.rs#L259-L308)

`tests/assurance_evidence.rs` [`verify_flags_doctored_evidence_even_with_regenerated_manifest` 327–346](../crates/agentcarousel/tests/assurance_evidence.rs#L327-L346), [`carousel_roundtrip_keeps_bytes_and_recomputes_outcomes` 392–508](../crates/agentcarousel/tests/assurance_evidence.rs#L392-L508)

[`conditional_codes_require_both_format_and_branch` 1849–1877](../crates/agentcarousel/src/cli/framework/discover.rs#L1849-L1877) and [`conditional_codes_reject_prose_without_closing_the_vocabulary` 729–847](../crates/agentcarousel/tests/portable_projects.rs#L729-L847) cover source constraints, pending replies, suggested links, preserved mappings and acceptance.

### What should still work for a 0.18.0 project?

Check the process exit and the saved result together. For example, `agc eval --json` can return `ok: true` and exit 1 when the command recorded a failed case. An intact archive of that failure can pass verification.

| Existing input | What to inspect | Regression test |
|---|---|---|
| A fixture and `agentcarousel.toml` | [`load_config` 193–209](../crates/agentcarousel/src/cli/config.rs#L193-L209) reads the configured mock directory. Check the returned reply and the exit for a wrong reply, invalid input or missing file. | [`legacy_config_and_script_exits` 56–104](../crates/agentcarousel/tests/compatibility_018.rs#L56-L104) |
| A version 1 skill project | [`load` 189–216](../crates/agentcarousel/src/cli/project.rs#L189-L216) resolves the instructions. [`replay_inputs` 105–115](../crates/agentcarousel/src/cli/workflow.rs#L105-L115) lets a changed recording exercise the same baseline. Check the failed attempts, the original archive and the baseline ID. | [`version_one_replay_preserves_the_baseline_and_failed_attempts` 107–190](../crates/agentcarousel/tests/compatibility_018.rs#L107-L190) |
| A configured `/api/generate` endpoint | Compare [`request_body` 9–36](../crates/agentcarousel/src/providers/custom.rs#L9-L36) with the project prompt and [`parse_output` 130–140](../crates/agentcarousel/src/providers/custom.rs#L130-L140) with the reply. A missing output and a wrong answer have different attempt diagnostics. | [`configured_generate_keeps_the_project_prompt_and_response_contract` 193–251](../crates/agentcarousel/tests/compatibility_018.rs#L193-L251) |
| An `agc-agent/1` program or HTTP service | Inspect [`start_message` 148–157](../crates/agentcarousel/src/runner/agent_adapter.rs#L148-L157) and the HTTP [`read_turn` 169–222](../crates/agentcarousel/src/runner/agent_http.rs#L169-L222). Compare `observed_calls` with `simulated_results`. A final reply alone supplies no record of an external effect. | [`v1_stdio_project_exits` 1732–1786](../crates/agentcarousel/tests/agent_adapter.rs#L1732-L1786) and [`v1_http_accepts_final_only_and_rejects_an_agent_supplied_result` 254–317](../crates/agentcarousel/tests/compatibility_018.rs#L254-L317) |
| A saved run | Compare the [synthetic history record](../crates/agentcarousel/tests/fixtures/compatibility_018/outcomes.json) in SQLite and as a file. A changed receipt or missing attempt must prevent a strict outcome pass. | [`historical_outcomes_survive_sqlite_lookup_and_export` 331–384](../crates/agentcarousel/tests/compatibility_018.rs#L331-L384) and [`historical_pass_cannot_replace_a_receipt_or_missing_attempt` 387–424](../crates/agentcarousel/tests/compatibility_018.rs#L387-L424) |
| Evidence versions 0.1 and 0.2 | [`declared_version` 79–113](../crates/agentcarousel/src/cli/assurance.rs#L79-L113) selects the document schemas. Check mismatched run IDs separately from changed file bytes. | [`legacy_archives_distinguish_integrity_from_conformance` 475–509](../crates/agentcarousel/tests/compatibility_018.rs#L475-L509) |

## Run a focused regression check

Run these commands from the repository root. These tests use local fixtures or stub servers. They do not require a live model. Check the number of tests run because a stale Rust filter can match zero tests successfully.

```sh
# Check source ranges, command discovery and JSON responses.
cargo test --locked -p agentcarousel --test robots --test robot_mode

# Inspect the fake runtimes' journals, grants, captures and terminal responses.
cargo test --locked -p agentcarousel --all-features --lib runtime:: -- --show-output

# Check turn order, request binding and evidence classes.
cargo test --locked -p agentcarousel --lib runtime::observations::tests

# Check 0.18.0 projects, recorded runs, archives and both v1 transports.
cargo test --locked -p agentcarousel --test compatibility_018 --test agent_adapter

# Check user approval, workspace isolation and immutable inputs on Unix.
cargo test --locked -p agentcarousel --test execution_permissions

cargo test --locked -p agentcarousel --lib --test portable_projects conditional_codes

# Reject invalid links and preserve independent review gates.
cargo test --locked -p agentcarousel --test framework_discovery discovery_withholds_credit_for_misdirected_links_and_hidden_actions
cargo test --locked -p agentcarousel --test portable_projects shared_output

# Keep decision, wording, tool observation and judge outcomes separate.
cargo test --locked -p agentcarousel --lib decision_and_exact_output_are_independent
cargo test --locked -p agentcarousel --lib synthesized_tool_calls_neither_pass_nor_fail_the_check
cargo test --locked -p agentcarousel --lib failing_output_assertion_fails_the_case_whatever_the_judge_said
cargo test --locked -p agentcarousel --lib passed_and_held_runs_hold_the_case_instead_of_making_it_flaky

# Check completion, deferral, refusal and archive counts.
cargo test --locked -p agentcarousel --lib outcome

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

### What was available to the runtime?

[`inventory` 88–207](../crates/agentcarousel/src/runtime/project/catalog.rs#L88-L207) reads regular files without importing project code. [`catalog_hides_bodies_and_binds_selection` 285–311](../crates/agentcarousel/src/runtime/project/catalog.rs#L285-L311) checks that the first choice exposes only names and descriptions and that altered instructions cannot load. [`inventory_rejects_linked_inputs` 314–318](../crates/agentcarousel/src/runtime/project/catalog.rs#L314-L318) covers linked files.

A version 2 conversation binds each message to one invocation. [`receive` 84–108](../crates/agentcarousel/src/runtime/project/protocol.rs#L84-L108) checks sequence, version and capability negotiation. [`refuses_foreign_frames_and_unadvertised_tools` 173–202](../crates/agentcarousel/src/runtime/project/protocol.rs#L173-L202) exercises rejected frames. A final response alone supplies no tool evidence.

[`dispatch` 365–386](../crates/agentcarousel/src/runtime/project/docker.rs#L365-L386) consumes an approved snapshot. [`effects` 292–324](../crates/agentcarousel/src/runtime/project/docker.rs#L292-L324) compares the final sandbox files with the approved inputs. A captured exit status describes the child process. It cannot establish that an external system changed.

### Which model returned the tool requests?

[`send` 118–170](../crates/agentcarousel/src/providers/ollama/chat.rs#L118-L170) checks the installed digest before and after each response. [`native_parallel_calls_and_tool_history` 250–300](../crates/agentcarousel/src/providers/ollama/chat.rs#L250-L300) covers repeated names and separate call IDs. [`structured_rejects_prefaces_and_truncated_replies` 302–331](../crates/agentcarousel/src/providers/ollama/chat.rs#L302-L331) checks the whole structured reply. Token counts and duration are provider reports.

[`docker_lifecycle_and_effects` 440–499](../crates/agentcarousel/src/runtime/project/docker.rs#L440-L499) exercises a successful run, a failed process, a timeout, unexpected files, excessive output and cleanup. Run this ignored test with a local, digest-pinned Python image in `AGC_DOCKER_TEST_IMAGE`.

[`source_lines` 248–264](../crates/agentcarousel/src/runtime/project/catalog.rs#L248-L264) binds the text of each proposed requirement to a relative path, file digest and line. A matching quotation confirms its source. A developer still decides what it requires.

### What did the driver actually send?

[`run` 101–311](../crates/agentcarousel/src/runtime/project/driver.rs#L101-L311) supplies a catalog before instruction delivery and passes only requests from the active conversation to the session. [`selection_precedes_loading_and_actual_result_reaches_model` 82–163](../crates/agentcarousel/src/runtime/project/driver_tests.rs#L82-L163) checks direct delivery, valid selection, refusal and an unknown choice. The [isolated bridge](../crates/agentcarousel/src/runtime/project/bridge.py) intercepts ADK function calls or forwards frames over in-container loopback. A host loopback reply cannot establish isolation.

[`register` 51–70](../crates/agentcarousel/src/runtime/project/design.rs#L51-L70) resolves the reader's source links before design. [`only_existing_source_lines_enter_review` 176–184](../crates/agentcarousel/src/runtime/project/design.rs#L176-L184) covers out-of-range and unknown references. [`validate` 93–102](../crates/agentcarousel/src/runtime/project/design.rs#L93-L102) checks scenario references against the current files before use.

The [HTTP test](../examples/runtime/http/server.py) and [ADK example](../examples/runtime/google-adk/agent.py) have their own isolated checks. [`local_http_bridge_and_real_tool` 265–276](../crates/agentcarousel/src/runtime/project/driver_tests.rs#L265-L276) and [`google_adk_bridge_and_real_tool` 281–291](../crates/agentcarousel/src/runtime/project/driver_tests.rs#L281-L291) require local pinned images. The tests exercise an intercepted call and a separate real execution.

### Who authorized execution?

[`inspect` 322–362](../crates/agentcarousel/src/runtime/project/review.rs#L322-L362) derives separate identities for expected behavior, model requests and execution. [`checkout_cannot_grant_or_reuse_execution` 397–426](../crates/agentcarousel/src/runtime/project/review.rs#L397-L426) verifies that cloned decisions and stale file content cannot grant access. [`common_recording_rejects_hidden_actions_and_misattribution` 294–387](../crates/agentcarousel/src/runtime/project/driver_tests.rs#L294-L387) compares deterministic traces for each runtime identity and rejects invented outcomes and misplaced observations.

[`execute` 434–554](../crates/agentcarousel/src/runtime/project/command.rs#L434-L554) checks the saved model identity, proposal and permission files for this directory. [`discover` 264–363](../crates/agentcarousel/src/runtime/project/command.rs#L264-L363) binds each reader and designer request to a preview and verifies source references. [`simulation_checks_arguments_target_order_and_repeat_limit` 126–161](../crates/agentcarousel/src/runtime/project/environment.rs#L126-L161) exercises the same request checks used before controlled dispatch.

### Did this attempt achieve the reviewed outcome?

[`score` 115–330](../crates/agentcarousel/src/runtime/project/score.rs#L115-L330) compares observed tool names, arguments and order with the reviewed case. Missing evidence prevents a pass. [`accurate` 46–95](../crates/agentcarousel/src/runtime/project/score.rs#L46-L95) checks exit status, file digests, structured results and current output. [`current_output_and_exit_override_success_claims` 347–377](../crates/agentcarousel/src/runtime/project/score.rs#L347-L377) exercises a stale response and a failed process.

[`attempt` 84–168](../crates/agentcarousel/src/runtime/project/attempt.rs#L84-L168) creates a fresh invocation. [`check_outcomes` 171–194](../crates/agentcarousel/src/runtime/project/attempt.rs#L171-L194) links a result to its observed request before scoring. [`structured_result_and_file_state_are_separate_requirements` 208–229](../crates/agentcarousel/src/runtime/project/attempt.rs#L208-L229) checks a correct report alongside incorrect data and stale file content.

### Did behavior change?

[`collect` 18–30](../crates/agentcarousel/src/runtime/project/baseline.rs#L18-L30) binds ordered behavior to the reviewed checks, model, runtime, mode and rotations. [`drift_preserves_approved_baseline_and_requires_compatible_mode` 81–103](../crates/agentcarousel/src/runtime/project/baseline.rs#L81-L103) checks that a change cannot overwrite an approved result.

[`validate_target` 64–74](../crates/agentcarousel/src/runtime/project/attempt.rs#L64-L74) excludes external services from controlled mode. [`loopback_service_cannot_receive_sandbox_credit` 202–206](../crates/agentcarousel/src/runtime/project/attempt.rs#L202-L206) checks the distinction between simulated answers and isolated execution.

### Which checks can run before review?

[`evaluate` 89–199](../crates/agentcarousel/src/runtime/project/pipeline.rs#L89-L199) saves pending decisions and runs only permitted modes. [`partial_review_cannot_start_any_project_code` 204–224](../crates/agentcarousel/src/runtime/project/pipeline.rs#L204-L224) covers missing execution permission. [`drift_keeps_meaningful_output_changes` 336–345](../crates/agentcarousel/src/runtime/project/score.rs#L336-L345) distinguishes a variable time field from changed output.

[`summary` 89–163](../crates/agentcarousel/src/runtime/project/run.rs#L89-L163) compares each mode with its own approved record. [`exit_codes_preserve_failures_and_block_incomplete_runs` 249–256](../crates/agentcarousel/src/runtime/project/run.rs#L249-L256) checks the combined decision. [`approve` 207–243](../crates/agentcarousel/src/runtime/project/run.rs#L207-L243) requires a matching private receipt for the run.

### Where can I see a rotation?

[`rotation` 13–77](../crates/agentcarousel/src/runtime/project/report.rs#L13-L77) projects observed events into each report. [`history` 206–225](../crates/agentcarousel/src/runtime/project/report.rs#L206-L225) reopens saved runs. [`escape_agent_text_in_terminal_and_static_html` 296–302](../crates/agentcarousel/src/runtime/project/report.rs#L296-L302) exercises untrusted markup and terminal control characters.

### Can a failed run still have valid evidence?

[`inspect_record` 27–57](../crates/agentcarousel/src/runtime/project/evidence.rs#L27-L57) checks the optional external digest and distinguishes the verification exit from the evaluation exit. [`verify_run` 343–480](../crates/agentcarousel/src/runtime/project/evidence.rs#L343-L480) verifies the mode, identity and order of each attempt and recalculates the checks. [`verify_exchanges` 204–341](../crates/agentcarousel/src/runtime/project/evidence.rs#L204-L341) compares model requests with the trace. [`verify_policy` 110–202](../crates/agentcarousel/src/runtime/project/evidence.rs#L110-L202) checks returned data against the permission mapping. The [offline CLI test](../scripts/test-runtime-evidence.py) checks command discovery, verifies a deliberately failed evaluation and rejects changes to its evidence.

[`check_resident` 315–329](../crates/agentcarousel/src/providers/ollama/mod.rs#L315-L329) can reject an unexpected resident model before a chat request. [`exclusive_client_refuses_foreign_residency` 336–359](../crates/agentcarousel/src/providers/ollama/chat.rs#L336-L359) covers missing and conflicting residents. The check cannot reserve a host.

[`legacy_directory_and_replay_keep_their_parser` 602–624](../crates/agentcarousel/src/runtime/project/command.rs#L602-L624) checks routing for an older skill, an initialized project and replay. Explicit directory options select the runtime workflow.

[`a_catalog_exchange_does_not_reveal_an_app_model` 231–294](../crates/agentcarousel/src/runtime/project/report.rs#L231-L294) keeps the selector's model exchange separate when an HTTP app supplies only its final response.
