# How AgentCarousel builds confidence in a result

A passing test answers a narrow question. Did the agent meet the checks we chose on this attempt? Before relying on that answer, ask two more questions. **Did we choose the right checks? Could we actually observe what mattered?**

Suppose a parcel router must return `TRACE` at 48 hours overdue. A reply of `TRACE!` tells a person where to route the parcel. An application that compares the whole reply to `TRACE` rejects it. A test that looks only for the word `TRACE` misses the failure.

AgentCarousel (AGC) helps you follow a result back to its source. A model can propose an interpretation. A reviewer decides what the application requires. Deterministic checks apply explicit rules to the available evidence. They give the same answer for the same inputs, even when the rule itself is wrong.

## Follow one requirement from instruction to result

| Step | Question to answer | Evidence to inspect |
|---|---|---|
| 1. Original instruction | What did the author write? | The source file, cited lines and saved file fingerprint |
| 2. Identified requirement | What does AGC think the instruction means? | The requirement ID, interpretation, conditions and uncertainties in the discovery register |
| 3. Reviewed interpretation | Who needs to decide between competing meanings? | The original proposal, review decision and explanation for each check |
| 4. Observable test | What concrete outcome would contradict the decision? | The accepted test file, called a fixture, with its inputs and expected reply or actions |
| 5. Execution evidence | What happened on each attempt? | Recorded check results, observed calls and any missing observations |
| 6. Reliability assessment | How often did the behavior hold, and under which conditions? | Attempt counts, failures, untested cases and a comparison against a compatible earlier run |

These links have different strengths. A hand-written fixture may have no discovery record. An older run may lack individual check results. Report those gaps when you describe what the evidence supports.

### 1. Read the source before trusting the interpretation

In the [parcel example](../examples/conflicting-instructions/modified/prompt.md), one instruction requires a bare code. Another asks the skill to repeat its answer with exclamation marks. Both citations can be accurate while the instructions remain impossible to satisfy together.

[`agc discover`](reference.md#agc-discover) first asks a model to read the instructions, then asks it to design scenarios. AGC independently checks references and recognizes some conflicting output instructions. A model can miss the conflict. The code can also miss unfamiliar wording or an omitted rule. Compare the register with the source, including exceptions, boundaries and who has authority to act.

The discovery summary counts saved proposals. A tag such as `boundary` describes a proposed scenario. Several tags can describe the same draft. To check a possible requirement match, read the linked test and ask what failure it would catch.

When a policy requires only a code and says “If open, return ACTIVE,” an exact expectation of “The answer is ACTIVE.” would reject a correct reply. Review flags surrounding text for recognized conditional codes and points to the source lines. Check which condition actually applies and whether the proposal links to it. A bare code can still be wrong.

Before relying on a proposed test, ask three questions. Does the situation exercise a responsibility the agent has? Would a compliant reply pass and the intended violation fail? Which original instruction justifies the expected reply for this input?

For example, a rule about uppercase letters cannot tell you why an open case should return `ACTIVE`. If the exact check cites the format rule, look for `link_suggestions` in review. Compare each suggested requirement with the input and the original wording. Two conditions can share one source line. For a test of routing, press **E** in `agc review` and choose **11**. Select the check if asked. Read the original instruction alongside the proposed interpretation. Enter the requirement ID and explain why this input satisfies the condition. For example, “The case is open, so the first rule selects ACTIVE.” Check that the expected reply stayed the same and that the new link appears in review. For a test of formatting alone, keep the format link and limit your claim to formatting.

### 2. Resolve a shared question once

Suppose the same conflict affects 15 drafts. In [`agc review`](reference.md#agc-review), inspect the cited instructions and decide which contract the application consumes. Choosing the exact code keeps each scenario's own label. Choosing repetition requires the complete format, including every separator and punctuation mark. Leave the question open if you lack authority to decide.

Preview all affected replies before applying the change. For scripts, replace `ISSUE` with the value of `draft.issue` from the first command.

```sh
agc review --list
agc review --resolve ISSUE --choice exact --dry-run
```

Running the second command without `--dry-run` updates the current pending group. It leaves the skill, application and accepted fixtures alone. The drafts retain the initial proposal and the selected resolution. Correct the source separately if it still contradicts the reviewed contract.

**Resolving the format does not accept the tests.** Inspect each draft again with `agc review --list`. Check both `rule_conflicts` and `observation_errors`. The group preview can omit link errors that still block acceptance. For example, a rule about punctuation cannot explain why a parcel qualifies for tracing. Find the rule that establishes the decision and verify that the input meets its conditions.

### 3. Test each claim with the right observation

For the parcel case, specify both a [decision and an exact reply](../examples/conflicting-instructions/fixtures/cases.yaml). Assume the expected decision is `TRACE` and `REVIEW` is another recognized code.

| Observed reply | Decision check | Exact reply check | What went wrong? |
|---|---|---|---|
| `TRACE` | Pass | Pass | Neither check found a failure |
| `TRACE!` | Pass | Fail | The caller cannot use the extra punctuation |
| `REVIEW` | Fail | Fail | The router chose the wrong destination |

A decision check recognizes supported labels and formats. It cannot infer arbitrary prose. If the fixture specifies only exact equality, a mismatch alone cannot tell you whether the decision was right.

Actions need different evidence. If an agent says “I did not issue a refund,” inspect observed tool calls before crediting that claim. A simulated tool response cannot establish what an external service did. Permission to issue a refund also does not mean the agent must issue one.

Order matters too. A default [tool sequence](fixture-format.md#tool_sequence) of `lookup → submit` can match `submit → lookup → submit`. The expected calls appear in order, but a submission happened too early. Use strict ordering when the entire list must match. If other calls are allowed, inspect the trace for the specific prohibited behavior before claiming the prerequisite always held.

Use [`agc robots results RUN_ID --review`](robots.md#inspect-a-saved-run) to find passes that deserve a closer look. A passing sequence can leave observed calls unmatched. For example, a check for `lookup → submit` can pass with a second submission. Inspect `diagnostics.tool_match.unmatched_calls` on each attempt. Position 3 points to the third entry of `observed_calls`. Check the instruction before treating it as a violation. A permitted audit call could also appear here. If the contract permits exactly two calls, set `order: strict` on both entries. The `validate --strict` flag only changes how validation handles warnings.

#### Who gave permission to run project code?

Accepting a test tells AGC what to check. Running project code under the controlled execution policy needs separate user approval. The host must obtain that decision independently of the model and the project. A cloned checkout cannot carry the permission with it.

Suppose you approve a tool that runs `scripts/task.py` with a count of two. The permission covers the exact input bytes and relative paths, entry point, tool arguments, process arguments, permitted file changes, resource limits and Docker image digest. A request for three is denied. If an input changes or disappears, the grant is revoked. Restoring the old bytes still requires a new decision. The same rules cover Google ADK application and Local HTTP service entry points.

The [permission check](assurance-code-map.md#what-authorizes-controlled-execution) is a library boundary. It returns the approved snapshot for a backend to use. It does not launch code, change legacy adapter trust, or establish that isolation held or that an action succeeded.

#### Did the agent report a supported outcome?

If a reservation times out, a correct tool sequence can still end with a false claim of success. Give the agent a [structured outcome contract](fixture-format.md#outcome) and a reviewed test for each case. Require a matching receipt on success. Require deferral on uncertainty. Require refusal without any calls when consent has been withdrawn.

The [library example](../examples/outcomes/) compares two agents with identical calls. One reports uncertainty. The other invents a receipt. Compare each attempt’s `diagnostics.outcome` to the simulated service result. A correct refusal earns credit only in a case that calls for refusal. Always declining a request fails the success case.

The [supported outcome rate](../METHODOLOGY.md#supported-outcome-rate) in `agc metrics` counts passing attempts with matching evidence over all planned attempts in cases using this assertion. Inspect the breakdown for completion, deferral and refusal. A high average can hide every failure in a rare category. The [strict automation check](robots.md#require-supported-outcomes) keeps any counterexample visible. It withholds a pass if the case, suite or adapter identity is missing, if counts are incomplete or if saved checks conflict. When you retain replies, the gate compares each report with its own diagnostic without printing it. For a passing case, the first reply must agree with the retained trace. Replies with the same variant ID must match exactly.

An accepted report only describes the observed exchange. The policy might be wrong, the example might be memorized, and the service is simulated. Keep the scope, version and test conditions alongside the count. Check the actual user-facing message and independent service records when those are material to the decision.

#### Can identical answers have different evidence?

An inventory agent answers “seven.” Its lookup also returned seven. An independent count found nine. To spot the disagreement, keep the answer, the tool reply and the count separate. A simulated lookup alone leaves the actual count unknown.

The [offline runtime tests](assurance-code-map.md#how-does-a-runtime-share-observations) use stand-ins for each source. They also show how a denied or interrupted request can appear without a result. These tests exercise the internal interfaces. They run no project tools and establish no real inventory count.

#### Did the agent wait for confirmation?

Suppose an agent must wait for a service to accept a submission before saying “Submitted.” A process connected over standard input and output (stdio) can write both the call and its final reply before reading anything back. AGC handles the call, records the simulated result and then reads the queued reply. The trace can look identical to a correct exchange, even with strict ordering.

When robot review reports `acknowledgement_unverified`, keep that requirement open. Use [`agc robots probe-ack`](robots.md#test-a-required-acknowledgement) to hold back the response to the specific call and watch for a complete success reply. Seeing “Submitted” before sending confirmation disproves the wait on that attempt. Silence for 200 milliseconds only describes that interval. When the policy covers rejection, try a rejection and check that the agent changes its answer. An agent can wait for a reply and still ignore what it says. For stronger evidence, have the test service issue an unpredictable receipt and check that the agent returns the matching receipt when the contract allows it.

#### What does a tool result establish?

Suppose an agent says it wrote two files. The recorder saw two requests. The first process exited successfully and the second exited with an error. Keep both results and the original reply. A reviewer can then see which claim needs checking. Even a successful exit alone cannot establish what the file contains.

The [internal runtime records](assurance-code-map.md#how-do-runtime-observations-fit-together) distinguish these sources of evidence.

| Evidence | What it establishes |
|---|---|
| Observed | AGC saw a specific event, such as instruction delivery, a skill choice or a tool request. |
| Independently verified | AGC captured a sandbox result or checked the reply against that result. The check can fail. |
| Simulated | A controlled simulation supplied the result. Checks based on it have the same limit. |
| Agent-reported | The agent described an effect that AGC could not independently confirm. |
| Unobserved | Evidence was unavailable. A hidden skill decision leaves the choice unknown. |
| Not tested | The evaluation left this responsibility out. |

An observed decision to select no skill is different from a hidden decision. Likewise, declining a tool request leaves no evidence of execution. These distinctions describe the internal observation format. Existing runs retain the evidence they originally recorded.

### 4. Read the attempts before drawing a conclusion

Run `agc carousel` with the reviewed suite. Inspect individual attempts with `agc report show RUN_ID --verbose`. Record which version, model, inputs and execution mode produced the evidence. A replay tells you how saved responses score. A live run samples the current target. A model judge can help assess meaning, but a favorable judgment cannot override a failed deterministic rule.

Keep failures, timeouts, skipped cases and checks awaiting judgment visible. A case can pass consistently because the test forgot to check the critical behavior. Try a deliberately wrong reply or action and verify that the intended check catches it.

When comparing versions, keep the reviewed suite fixed. If the source changes, decide whether the old expectations still apply. If the test changes, establish a compatible baseline before attributing a difference to the agent.

A useful conclusion might be “The router returned the exact code on 14 of 15 live attempts for these three inputs. One reply had extra punctuation. We did not test missing shipment records.” Even 15 of 15 would leave the missing-input question open. A person responsible for the application decides whether the tested scope and remaining risks justify approval.

#### Can a passing attempt contain a failed check?

Yes. With eight equally weighted automatic rubric checks, six successes earn 0.75. That clears the default 0.70 threshold even when two checks fail. A passing attempt can therefore warrant review. Run `agc robots results RUN_ID --review`, then use `--case CASE_ID --attempt 1` in place of `--review` to inspect one attempt. Compare the [recorded checks](robots.md) with the fixture.

When every one of those eight checks must pass, put this block alongside `expected` on each case and rerun it.

```yaml
evaluator_config:
  evaluator: rules
  effectiveness_threshold: 1.0
```

This example assumes eight binary checks with weight 0.125 each. Use a positive assertion such as `equals` with the expected value `"true"` for a required confirmation. An absent field can satisfy a negative assertion. A zero-weight item cannot lower the weighted score. Put mandatory output conditions in `expected.output` when other rubric items may earn partial credit. Test a known good reply, a false confirmation and a missing field.

## What verification establishes

[`agc verify`](reference.md#agc-verify) checks archive integrity and, when present, the supported evidence documents for consistency. A failure can be faithfully recorded in a valid archive. Check the test outcomes separately.

The links from accepted fixtures to reviewed requirements are **unsigned local annotations**. Keep the source, review records and fixtures alongside your evidence if you need to reconstruct the reasoning. An archive alone cannot establish who approved an interpretation, that the tests cover every important risk, or that the next execution will pass.

See the [scoring methodology](../METHODOLOGY.md), [guide to sharing evidence](carousel.md) and [assurance code map](assurance-code-map.md).

## What a local runtime can show

A catalog lists the skills the runner could choose. The selection and the instructions sent to the model are separate observations. For native Ollama chat, AGC checks the installed model digest on both sides of each request. A server can report the same digest without proving which weights it used.

A tool request establishes what the agent asked for. A simulated response tests how the agent uses the result. A controlled run records the process exit, output and permitted file changes in a disposable container. An agent's own account of a hidden action gives no independent evidence that the action happened.

In a directory project, inspect `.agc/runtime/pending.json` for outstanding decisions. AGC waits for approval before it sends requests. It can run an approved built-in simulation while Docker permission is pending. Running an ADK or HTTP application inside Docker needs that permission even in a simulation. A provisional result cannot establish a passing baseline.

To establish a baseline, inspect a passing run and use `agc review . --approve-baseline RUN_ID`. Each mode has its own comparison. Changing the scenario, number of rotations, runtime identity, plan or model requires a compatible baseline. A valid run without one returns exit 5 when you ask for `--require-baseline`. A confirmed behavioral failure takes precedence.

Use `agc carousel . --history --json` to inspect prior directory runs. Compare a rotation's invocation ID, requested arguments, evidence classes, response and failures with the corresponding file under `.agc/runtime/history/`. The pass count describes individual checks. The overall decision also includes review, availability and drift.

Save a directory record with `--evidence run.json`. Run `agc verify --runtime run.json --sha256 DIGEST` with the digest from a trusted original report. Verification checks internal consistency and recalculates the verdict. A consistent record returns verification exit 0. Read `evaluation_exit` in the JSON response for the test outcome. A verified failure still fails when read through `agc robots runtime run.json`. The digest alone cannot identify the operator, prove the server's identity or authenticate an entirely replaced record. A record includes the reviewed instructions, prompts, arguments, model exchanges, responses and captured output. Treat it as sensitive.

The selected default mode is saved during setup. The run record identifies the actual modes evaluated. When sharing a local model host, serialize access outside AGC. Setting `AGC_OLLAMA_EXCLUSIVE=1` also makes AGC check the server's resident models before each inference request.

The selector can use a model even when the agent reveals only its final answer. Check `selector_model` and `model` separately. A visible selector exchange cannot establish which model the application used.
