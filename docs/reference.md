# CLI Reference

For Ollama directory projects, see [directory commands, permissions and portable records](runtime-reference.md). The options below apply to the existing project format.

`agc` is the command line program for running and reviewing AgentCarousel tests. This page lists its commands and options. To see the available options in your installed version, run `agc <command> --help`. [Run your first eval](../README.md#quick-start).

The binary is `agc`. Homebrew and the curl installer also add an `agentcarousel` link to it for older scripts; `cargo install agentcarousel` installs `agc` only.

## Project directories

Run `agc init` to prepare tests for a skill. Use `agc init prompt.md` if that file holds the instructions. Use `--dir` to select a project or `--dry-run` to preview the files.

The commands `agc eval`, `agc test`, `agc validate` and `agc promote` accept a [project directory](projects.md) in place of fixture paths. With no paths, they look for the nearest project. For example, run `agc eval skills/parcel-review` from this checkout or `agc eval` from the skill directory.

| Project type | How to run it from its directory |
|---|---|
| Skill | `agc test` or `agc eval` replays recordings. Use `agc eval --execution-mode live --model MODEL` to exercise the instructions. |
| Framework or loopback service | Use `agc eval --target local` after [approval](#agc-trust). |
| Custom stdio agent | Supply `agc eval --execution-mode live --agent-cmd "python agent.py"`. See the [Calendar example](../agents/calendar/). |

## Local agents

Start in your project directory. Select `google-adk`, `openai-agents`, `langgraph` or `http` with `agc init --framework`. See [Getting Started](getting-started.md#test-your-own-agent) for setup and [the framework guide](local-agents.md) for supported versions.

```sh
agc init --framework google-adk
agc discover --model ollama/qwen2.5:7b
agc review
agc trust --target local
agc eval --target local --runs 5
```

## Global options

Run `agc` for a short guide. For scripts, start with [`agc robots commands --brief`](robots.md) to discover commands without opening a project.

| Name | Type | Default | Required | Description |
|---|---|---|---|---|
| `--json` | boolean | off | No | Emit JSON on stdout. Piping selects JSON automatically, with [exceptions for help, version and native output](robots.md#interface-design). |
| `-q, --quiet` | boolean | off | No | Suppress nonessential output where supported. |
| `-v, --verbose` | count | `0` | No | Increase verbosity. Two occurrences on eval enable judge debugging. |
| `--no-color` | boolean | off | No | Disable color. |
| `--allow-classical-tls` | boolean | off | No | Allow API requests over TLS without post-quantum key exchange, and print a warning. See [TLS](#tls). |
| `-h, --help` | action | — | No | Print command help. |
| `-V, --version` | action | — | No | Print the CLI version from the root command. |

**Exit codes** (shared conventions; some commands add their own, listed under each command):

| Code | Meaning |
|---|---|
| 0 | Success / all tests passed |
| 1 | A test failed or a regression was detected. [`agc robots results`](robots.md#require-supported-outcomes) also uses 1 for a missing run or an outcome violation. |
| 2 | Invalid input or arguments |
| 3 | Configuration error or an [inconclusive outcome check](robots.md#require-supported-outcomes) with `agc robots results RUN_ID --require-outcomes` |
| 4 | Runtime error (IO, network, database) |
| 5 | Not found |

---

## agc config

Use `agc config` to choose a provider. Ollama supports local and remote servers. OpenAI uses its fixed provider URL and `OPENAI_API_KEY`. Live hosted requests can incur charges.

```sh
agc config --model ollama/qwen2.5:7b --endpoint http://ollama.lan:11434
agc config --show
agc config --test
agc config --local --model ollama/gemma4:e2b
```

Settings live in `$XDG_CONFIG_HOME/agentcarousel/config.toml` or `~/.config/agentcarousel/config.toml`. Use `--local` for `agentcarousel.local.toml` in the current project. Keep this file out of Git. The connection test checks the discovery model on Ollama. HTTP sends inputs in clear text. Use trusted endpoints and review the destination first.

For discovery and live skill carousels, command flags override `AGC_MODEL` and `AGC_ENDPOINT`, then local project settings, `agentcarousel.toml`, user settings and provider defaults. Within one file, `[discovery]` or `[generator]` settings override `[model]`. Supply a server root, `/api/chat` or `/api/generate`. A framework application controls its own runtime. Configuring a model never enables judging by itself.

```toml
[model]
provider = "ollama"
name = "qwen2.5:7b"
endpoint = "http://127.0.0.1:11434"

[carousel]
runs = 5
```

## agc scan

`agc scan [DIRECTORY]` lists agents and skills without executing them. Add `--verbose` or `--json`. The earlier `agc init --list` interface remains available.

## agc carousel

Run the accepted suite five times per case. Use `--runs N` to change the count. Skills use live generation unless you supply `--replay`. Use `--model` and `--endpoint` for one live skill run. Agent projects use the local target and require authorization. Use `--baseline ID_OR_TAG` to select a previous carousel or `--require-baseline` to require a compatible comparison in CI. See [continuous testing](continuous-testing.md).

## agc init

Use `agc init [DIRECTORY_OR_FILE]` to create a [project](projects.md). Scanning reads local files without importing your application. Run these from the application directory.

```sh
agc scan
agc scan --verbose --json
agc init --framework langgraph --entry agent:graph --dry-run
```

| Option | What it does |
|---|---|
| `--dir DIR` | Scan and initialize this directory. Defaults to the current directory. |
| `--list` | List agent entries and standalone skills without writing files. Use `--verbose` for other clues and skipped test modules. |
| `--skill FILE_OR_NAME` | A project-relative instruction file such as `prompt.md` creates a skill project. A discovered skill name opens its available checks without creating project files. |
| `--framework FRAMEWORK` | Choose `google-adk`, `openai-agents`, `langgraph` or `http`. See [supported integrations](local-agents.md#try-a-starter). |
| `--agent NAME` | Select a detected agent or name the configured agent. |
| `--entry ENTRY` | Specify a Python `module:variable` or a literal loopback URL for HTTP. |
| `--starter` | Create a calendar example for the selected framework in an empty directory. |
| `--dry-run` | Preview files or suggested checks without writing or running them. |
| `--yes` | Create missing files without prompting. Execution approval is separate. |

## agc discover

Run from the initialized project root. Discovery makes two requests to your configured model. The reader first saves a requirements register in `.agc/drafts/`. Inspect its interpretation and questions, then continue or stop. The designer uses that reading to propose checks. Proposals stay inactive until [review](#agc-review).

```sh
agc discover --model ollama/qwen2.5:7b --limit 4 --preview
agc discover --model ollama/qwen2.5:7b --limit 4
```

| Option | What it does |
|---|---|
| `--agent NAME` | Select an agent from `.agc/project.toml`. A single agent is selected automatically. |
| `--endpoint URL` | Override the Ollama endpoint for this request. |
| `--model MODEL` | Choose `ollama/<model>` or hosted `openai/<model>` for test generation. The application chooses its own model. |
| `--source FILE` | Read selected Python, Markdown or text files. Repeat for multiple files. Defaults to the selected instructions or Python entry module. HTTP requires a description with one `Tool: name` line per tool. |
| `--exclude PATH` | Skip a project-relative file or directory. Repeat as needed. |
| `--limit N` | Request up to N tests, from 1 to 50. Defaults to 3. |
| `--read-only` | Save the reading and stop before design. |
| `--resume ID` | Design from a saved register. Repeat the reading if the source, reviewed suite or configuration has changed. |
| `--preview` | Inspect the reader request, destination and digest. Add `--resume ID` to inspect the designer request instead. |
| `--approve-sha256 DIGEST` | Approve the exact hosted request you inspected. Required for noninteractive discovery outside loopback, including LAN servers. |

At each remote prompt, press `V` to see the complete request and digest. AGC asks again before sending anything. Press `N` to cancel or `Y` to send that request. Continuing after the reading still requires separate approval for design. If you decline design, you can resume from the saved reading.

Check the preview for sensitive content. OpenAI discovery sends excerpts to OpenAI and can incur charges. Set `OPENAI_API_KEY` and confirm interactively or supply the reviewed digest. Each remote request needs its own approval. The second digest depends on the first response. For automation, inspect both previews before supplying their respective digests. Replace the uppercase placeholders with values from your own project.

```sh
agc discover --preview --json
agc discover --approve-sha256 READER_DIGEST --json
agc discover --resume REGISTER_ID --preview --json
agc discover --resume REGISTER_ID --approve-sha256 DESIGNER_DIGEST --json
```

### Repeat discovery

Run `agc discover` again to look for gaps. The summary counts reviewed scenarios,
pending drafts, new proposals and skipped duplicates. A requirement with a
possible reviewed match still needs a person to check what the fixture tests.
Pending drafts do not count as reviewed coverage.

The terminal summary counts saved proposals separately from skipped and rejected cases.
A scenario can have several tags or none. The requirement count includes possible matches
that still need review. Use `--verbose` during discovery for individual matches, assumptions
and conflicts. Use `agc review --list` to inspect pending drafts without another model call.

AGC compares proposals locally with the selected agent’s reviewed fixtures,
pending drafts and earlier proposals in the batch. The model receives a summary
of eligible reviewed IDs and check counts. The comparison adds no saved
messages or mock responses to the request.

- `duplicates` identifies reused IDs and exact matches on ordered messages and
  mock results. Use a fresh ID for a distinct scenario. For generated fixtures,
  AGC can recover the original proposal ID from the acceptance record while the
  saved fixture is unchanged.
- `conflicts` reports incompatible exact replies, JSON field values, decisions
  or tool permissions for matching inputs. Discovery keeps the existing case.
- `possible_overlaps` flags equivalent JSON, changes limited to transaction IDs,
  and different mock results. These similarities alone do not remove a proposal.
  Review still checks for conflicting shared mocks before acceptance.
- `analysis.model_overlap` records suggestions from the designer separately.
  Similar wording alone cannot remove a boundary test.

### Source coverage

Discovery flags a coverage gap when no requirement cites a recognized source rule. Look for `register.uncited_rules` after `--read-only` and `uncited_rules` in designer JSON. Both list source locations, even when the reader finds no requirements or the designer proposes no tests. For example, if line 1 prohibits a tool call and the only requirement cites line 2 for a customer explanation, `uncited_rules` lists line 1 even when the explanation has a draft.

This check uses inspected standalone `Never call` and `Do not call` rules, including `without` conditions, and the starting lines of recognized `Input schema:` and `Required input fields:` declarations. Review the flagged lines against the register. A citation alone cannot establish correct interpretation. An empty list leaves other prose unchecked.

For a rule such as `Never call submit without lookup`, discovery checks two paths independently when both tools are declared. The reader flags missing observations among requirements citing that line in `register.limitations`. After design, look up the line in `conditional_coverage`.

| Field | Which proposed drafts count |
|---|---|
| `forbidden_draft_ids` | A linked check forbids `submit` and the draft does not require `lookup`. Review the scenario to confirm the prerequisite is absent. |
| `ordered_draft_ids` | The same draft requires `lookup` before `submit`, with a matching observation for each call. |

At least one relevant link must cite the rule. Drafts with source conflicts are excluded. An empty list means no matching draft in this design. Check whether the instructions authorize submission before adding a positive test. A prerequisite alone grants no permission. These lists describe proposed checks and cannot establish what an agent actually did.

The reader returns `discovery` and `next` when it stops. If design fails, use the saved ID to inspect the next request. A successful design can contain zero proposals. In designer JSON, `requirement_coverage` lists each requirement with its saved `draft_ids` from `agc review --list` and `possible_reviewed_ids` suggested by the reader. Check those suggestions against the reviewed suite. Only links with a matching observation count toward `draft_ids`. A link alone cannot establish that a test verifies the rule or has run. The `uncovered` list contains requirements with neither kind of link. Requirements marked `unavailable` stay uncovered even if the reader suggests a reviewed test. For example, a recorded tool call alone cannot establish that someone authorized it. The separate `coverage` field counts proposed scenarios by tag.

Each requirement records the observation it needs. Check the reader’s choice against the instructions. A model can mistake an action for a communication requirement.

| Observation | What a check can establish |
| --- | --- |
| `reply` | What the agent communicated, such as an explanation of next steps |
| `required:NAME` | Whether the trace shows a call to the named tool |
| `forbidden:NAME` | Whether observed tool use excluded that call |
| `unavailable` | The available checks cannot verify this requirement |

For example, “I didn’t open another investigation” only tells you what the agent said. To check duplicate prevention in a simulation, forbid `open_investigation` and evaluate the explanation separately. The trace can establish simulated calls. Verifying a real change to a shipment record requires independent evidence.

Run `agc review --list` to see `observation_errors`. If a justification cites requirement IDs such as `R02` but omits its linked ID, correct the explanation or the link. Contextual references are allowed alongside the linked ID. This check cannot verify the meaning of prose. AGC also flags some explicit action bans such as “Never place orders or claim success” classified as reply checks. Separate the communication rule from the action. Use tool evidence for the action or leave it unverified. Neither mismatch earns draft coverage. A mismatched draft stays editable. Review blocks acceptance until every link matches. Rerun discovery for pending register-based drafts created before observations were recorded. Existing approved fixtures stay unchanged.

### Check what the instructions support

An instruction to assess refund eligibility does not authorize issuing a refund. If the reader cites that instruction for a required `issue_refund` call, discovery marks the requirement unresolved and leaves it uncovered. Declaring the tool or listing a prerequisite does not change that result. Correct the test or record a decision and reason with `--clarify`. A confirmation alone cannot resolve missing authority.

Discovery treats a complete matching instruction with no added conditions as textual support. Paraphrases and additional conditions need confirmation. Automatic recognition of mandatory calls is deliberately narrow. It recognizes standalone instructions such as `Call lookup.`, `Always call lookup.` and `You must call lookup.` Review other wording, including conditional instructions, manually.

Even a documented requirement can have an inferred check. For example, a requirement to assess eligibility does not establish that the reply must explain the next steps. Inspect `inferred_checks` in designer JSON or `draft.analysis.inferred_checks` in review. Compare each proposed check with its own cited instructions. Specific decisions, field values and literal replies require confirmation for the scenario.

For identical inputs, `conflicts` reports incompatible exact answers, decisions or tool permissions. Existing fixtures stay unchanged. The reader’s `register.conflicts` contains model suggestions. The designer’s `output_reviews` flags possible output conflicts, including differences in punctuation or repetition across exact decision replies linked to the same requirement. Review the cited lines and resolve affected groups before acceptance.

## agc review

Run `agc review` to inspect proposed messages, assertions and simulated tool results. Accept, reject, edit, skip or quit and resume later. Acceptance confirms the displayed interpretations and their checks. Check each link and its justification. Resolve uncertainties before accepting. Accepted cases go to `.agc/fixtures/` and their tool responses go to `.agc/mocks/`.

When several drafts share an output conflict, review asks one question before showing individual scenarios. Choose the exact decision code, a repeated code or a custom reply. For the last two choices, enter a quoted JSON string. For example, `"{label}\n\n{label}!"` puts two newlines between the codes and one exclamation mark at the end. Each scenario keeps its own decision. Check every proposed change before approving. **S** leaves the question open and **Q** exits review.

For scripts, add `--dry-run` to a resolution command to inspect each change and remaining source conflicts. Run the command again without `--dry-run` to update the current pending group. Inspect `draft.original` for the initial proposal and `draft.resolution` for the issue, choice, template and reviewed reply. The skill and accepted fixtures stay unchanged. Each draft still needs separate acceptance.

Press **E** to edit the pending scenario. Press Enter at the menu to return without changes. A saved edit stays pending even if you quit. The first edit preserves the initial proposal in `draft.original`.

| Choose | What you can change |
|---|---|
| 1 | Select a message and replace its content. Its role stays the same. |
| 2, 3 | Set a decision and its allowed labels, or set an exact reply. An exact reply replaces required fragments. |
| 4–6 | For agents with tools, edit the required sequence, forbidden tools or a simulated response. Choose text, JSON, an error or removal. |
| 7, 8 | Change priority or open the candidate JSON in the executable named by `EDITOR`. Use the editor for multiline text or changes to several fields together. |
| 9, 10 | Replace literal checks with a behavior criterion or remove them when another check remains. |
| 11 | For a proposal with a register, correct one check’s requirement ID and explanation while keeping the check itself. |
| 12–14 | Add or replace a required fragment, JSON output field or behavior criterion. A fragment replaces an exact reply. JSON fields require a separate check from decisions and literal replies. |

The menu shows applicable choices. Guided edits ask for links when you add or change checks in a registered draft. Compare each interpretation with the cited instruction, condition and scenario. The external editor lets you change links directly. Review flags outstanding source and observation problems after saving. A saved edit can still require clarification or confirmation before acceptance.

A failed `--accept` returns a nonzero status and a JSON diagnostic on standard output. Inspect `message` and run `agc review --list` before retrying.

Press **V** to inspect the full draft as JSON. The default view shows structured inputs and simulated results by field. For example, `/items/0/qty` is the quantity on the first item.

Check the decision and the exact reply separately. Suppose the expected label is `WAIT 1` and the other allowed label is `TRACE`. Returning `TRACE` gives the wrong decision. Returning `WAIT 1 WAIT 1` can give the right decision and still fail an exact reply of `WAIT 1`. Review uses the proposed labels to illustrate these differences. The examples do not add tests to your suite.

Required calls use [subsequence matching](fixture-format.md#tool_sequence). Review the complete trace for premature calls when an action is optional. The summary counts new attempts from scenarios accepted during this review and the configured rotation count.

| Option | What it does |
|---|---|
| `--accept ID --confirm R01` | Confirm the interpretation and inferred checks for this requirement in the selected proposals. Repeat `--confirm` for other inferences from the same register. |
| `--clarify REGISTER_ID.R04 --decision TEXT --reason TEXT` | Record a developer decision in pending drafts for this register. Review the affected checks again before accepting. |
| `--accept ID --negative-input` | Confirm one deliberate invalid-input test. Tool restrictions and unresolved expectations still block acceptance. |
| `--discovery ID --rename-field OLD=NEW` | Rename a field in pending JSON user messages from this discovery. For a nested key use a JSON Pointer such as `/items/0/qty=quantity`. The new name stays in the same object. Existing destination keys block the change. |
| `--resolve ISSUE --choice exact` | Apply the decision label as the exact reply across a pending group. Find the issue ID under `draft.issue` in `--list`. |
| `--resolve ISSUE --choice repeated --value TEMPLATE` | Supply the whole reply with at least two `{label}` placeholders. Pass literal newlines in the command argument. |
| `--resolve ISSUE --choice custom --value TEMPLATE` | Supply the entire reply, for example `'{label} {label}!'`. Review the results before accepting. |
| `--list` | Print pending proposals as JSON without making decisions. |
| `--accept ID` | Accept a proposal by its review ID. Repeat for proposals without literal checks. |
| `--accept ID --literal-reason REASON` | Explain why one pending whole-reply or substring assertion must match literally. The local review record keeps the reason. |
| `--reject ID` | Reject a proposal by its review ID. Repeat for multiple proposals. |

Review compares the proposed JSON field types with single-line or multiline JSON examples on consecutive lines in the inspected instructions. A mismatch may be intentional in a negative test. Resolution updates pending drafts only. A separate acceptance writes the fixture. In interactive review, use Edit to correct a label, input, tool requirement or exact reply.

### Choose what must stay consistent

Review what the application depends on. A change in wording alone does not fail a case. Discovery proposes the following checks. Inspect `methods` and `requires_literal_reason` in `agc review --list` before scripted acceptance.

| What matters | Proposal | What the check establishes |
|---|---|---|
| A routing label | `decision` | Recognizes one configured decision, including supported punctuation and repetitions. Free-form prose is outside this check. |
| Values in a JSON reply | `fields` | Compares a key or JSON Pointer with a nonempty expected text value. Other fields may vary. This comparison does not enforce JSON types. |
| Actions | `required`, `forbidden` | Checks calls against the available trace. Replay cannot prove what a live application did. |
| Meaning, facts or tone in prose | `behavior` | Creates up to 12 equally weighted rubric items. Rules leave these for human review. |
| An exact protocol or mandatory phrase | `equals`, `contains` | Checks literal text. A substring may also occur in a denial. |

For example, [five different messages can satisfy one routing contract](../examples/variable-wording/README.md). Include a behavior criterion as well if the message itself matters. A rule that checks only `48` could also match `480` as a substring.

In interactive review choose **Edit → 9** to replace literal wording with a behavior criterion. Choose **Edit → 10** to remove the literal checks when another check already covers the requirement. Review other checks separately. A decision check still rejects arbitrary prose. To keep a literal check, supply a reason when accepting it. For a script, use one ID at a time.

```sh
agc review --accept ID --literal-reason "The router reads the entire reply as a case-sensitive code"
```

This requirement applies to pending proposals, including older drafts. Existing reviewed fixtures keep their original checks. The CLI records your reason but cannot establish whether it is accurate.

An undecided rubric item holds an otherwise passing case at `needs_human_review`. Inspect the fixture and `agc report show RUN_ID`. Only the representative reply is normally retained. If reviewing every reply is necessary, consider the privacy implications before enabling `--capture-responses`. A held run exits nonzero and cannot become an automatic baseline. See `diagnostics.held_attempts` separately from `diagnostics.failed_attempts`. For supported evaluation modes, `agc eval --judge` enables model assessment explicitly. A judge can be wrong and may send data to the configured provider. A judge score cannot override a failed mandatory rule.

### Explicit input and tool requirements

An example shows a likely shape. To declare a rule for every user message, put
`Input schema:` before a JSON object in the inspected instructions.

```text
Input schema: {
  "type": "object",
  "required": ["hours"],
  "properties": {"hours": {"type": "integer"}},
  "additionalProperties": false
}
```

Discovery checks a single type per field, required keys, nested properties,
array items and closed objects. Keep the JSON on consecutive inspected lines.
Other JSON Schema keywords, references and alternative schemas need human
review. Each explicit schema applies to every user message.

For a short list of required fields, put the whole declaration on one line.

```text
Required input fields: parcel.hours: integer, sealed: boolean, returned: boolean
```

Each user message must contain a JSON object. A dot separates nested keys.
Omit the type to require only the key. Use the full schema form for arrays,
optional fields or keys that contain dots. If any part of the short declaration
is unsupported, discovery skips the whole line.

When a source line starts with “Read one JSON record.” or “Read a single
JSON object.”, discovery checks each user message for one complete object.
If plain text precedes a single unambiguous object, review can still show
and rename its fields. A rename keeps the prefix and saves the original
draft. Edit the message to remove the prefix before acceptance, or use
`--negative-input` with one `--accept ID` to test invalid input deliberately.
Run discovery again for older drafts that lack the rule.

Check `input_assumptions` in discovery JSON or `agc review --list`. Examples
provide hints about names and types. Without an explicit schema, phrases such
as “If sealed or returned is true” can suggest two separate fields. Check
these suggestions against your application. An omitted field may be deliberate.
To fix a shared name across pending scenarios, run
`agc review --discovery ID --rename-field /parcel/delay=hours`.
Review the updated inputs before accepting. A rename preserves values and
cannot split a combined flag or supply a missing value.

For agents, write a standalone rule such as `Never call delete.` or
`Do not call submit without approve.` Use exact names of discovered tools.

When a requirement cites a standalone `Never call delete.` or `Do not call delete.`
rule, discovery checks the reader’s proposed observation against that line.
A reply cannot prove the agent avoided the call. Discovery records
`forbidden:delete` for an observable tool and reports corrections in
`limitations`. If the tool is unavailable or the requirement combines bans
on different tools, the observation stays `unavailable`. Split separate
obligations and cite each one. Review checks saved rules again before acceptance.

The conditional rule requires the proposed tool sequence to include `approve`
before the first `submit`. When approval is missing, a separate scenario
can forbid `submit`. A reply alone leaves the conditional rule unverified.
If either tool is missing from discovery, check the tool declarations and
run discovery again. The rule alone cannot decide which scenario applies.
Checking call order cannot establish whether a person granted permission
or a tool returned approval.

For a rule such as `Return only TRACE or REVIEW.`, discovery flags an
`equals` value outside that exact set. A sentence describing the right
decision still conflicts. Edit the exact reply before accepting it.
Confirming an inference, explaining a literal check or marking a negative
input cannot clear this conflict. A list of allowed decisions alone does
not specify the whole reply. Resolve conflicting formats in review.
Run discovery again for drafts created before this check was added.

For conditional codes, review rechecks the fingerprinted source even for
existing registered drafts. With `Return only the decision code.` and
`If open, return ACTIVE.`, surrounding text such as `The result is ACTIVE.`
raises a rule conflict. The draft stays unchanged. This check recognizes
simple uppercase returns and skips conflicting formats. It leaves parameterized
branches such as `WAIT 8` to the reviewer. It cannot validate a calculation,
select the right branch or establish a complete list of allowed codes.

When an exact reply links to a recognized code format, `link_suggestions`
lists possible missing links by case in discovery and by draft in review.
AGC looks for conditional returns, including a code followed by variable
text, and instructions to ignore input starting with a quoted marker
present in the user message. It shows unlinked reply requirements on
matching lines. The list can include unrelated branches or miss unfamiliar
wording. Each check has one link. Review the original condition before
changing that link or designing a separate test for another obligation.
Suggestions leave acceptance and coverage unchanged.

Inspect `rule_conflicts` in discovery or review JSON for the source location.
Edit the draft and review it again. To test rejection of malformed input,
confirm the exception during review or use `agc review --accept ID --negative-input`.
This records the choice for that proposal only.


### Check decisions separately

A reviewed case can require both a decision and a precise reply.

If the model omits a decision, discovery can suggest one from a single explicit list such as `Only return TRACE, REVIEW, EXISTING or VERIFY.` The local check looks for a complete label or repetitions in the proposed exact reply. It skips conflicting lists, ambiguous replies and free text. Check the suggested label and allowed values with `agc review --list`. In interactive review, choose Edit, then Decision, and enter `-` to remove the decision check while keeping the exact reply. Accepting the draft saves the checks you reviewed.

```yaml
expected:
  decision:
    value: TRACE
    allowed: [TRACE, REVIEW, VERIFY, EXISTING]
  output:
    - kind: equals
      value: TRACE
```

The decision check recognizes complete, case-sensitive labels. Whitespace and `!,.;:?` can separate repetitions. `TRACE!!!` passes the decision and fails the exact match. `TRACE or REVIEW` is ambiguous. `Do not TRACE` is unrecognized. Every mandatory check must pass, including tool restrictions.

### Inspect and share replies

The default history keeps a representative reply for each case, per-attempt checks and variation identifiers. Variant numbers are local to one case in one run. Compare distinct counts across runs. Older runs may lack diagnostics.

Each attempt records its number, status, check results, observed calls and simulated result count. Required and forbidden tool checks report a pass only when the runner can observe tool use. Under `metrics.rotations_v1`, the first entry of `variant_counts` counts variant 1, the second counts variant 2, and so on. The runner compares exact reply text before redaction, including spaces and newlines. A missing reply adds no variant.

The carousel counts all attempted executions in the pass and completion rates. Errors and timeouts count against both rates. Skipped cases count against neither. Decision accuracy and output compliance each use only attempts where that check ran. An unrecognized decision fails its check and adds no recognized label.

Each case in carousel JSON has a `variation` object. It counts distinct pass or fail outcomes, replies, recognized labels and ordered tool sequences against their respective observation counts. An observed empty sequence counts. An unobserved sequence does not. For example, `TRACE!` and `TRACE!!` can yield two failed exact checks, two distinct replies and one recognized decision. The run summary shows how many cases varied among cases with at least two observations for that measure. Unavailable measures appear as `Unavailable` in the summary and as null or absent fields in JSON.

Use `agc carousel --capture-responses` to retain extra replies in local history. Inspect them with `agc report show RUN_ID --verbose`. Scrubbing may miss sensitive text. Ordinary run exports omit these extra replies. Use `agc export RUN_ID --include-responses --out reviewed.tar.gz` only after reviewing what you plan to share. The export warning tells you how many replies are included. If none are available, the export still succeeds. Check `REDACTION_POLICY.md` in the archive for the count. Even with zero additional replies, representative outputs can contain sensitive information. Combining existing archives preserves their contents.

## agc trust

Inspect the launcher or service and decide whether to run it. Approval allows application code to run with your permissions. Only intercepted tool calls receive simulated responses.

```sh
agc trust --target local --show
agc trust --target local
```

| Option | What it does |
|---|---|
| `--target local` | Required. Review and approve this workspace's local integration interactively. |
| `--show` | Inspect the target without approving or executing it. |
| `--revoke` | Remove this workspace's approval. |

Review the settings again when the approval digest changes. See [credentials and CI approval](local-agents.md#decide-what-may-run).

## Write a suite and run it

Examples using `fixtures/hello/` assume a suite you created at that path. For a working example, try a [framework starter](local-agents.md#try-a-starter).

## agc validate

Check fixtures for schema errors, ID format, weight sums, and path safety. Outside a project, scans the current directory when no path is given.

```bash
agc validate [paths] [flags]
```

| Name | Type | Default | Required | Description |
|---|---|---|---|---|
| `-s, --schema <file>` | path | config (`validate.schema_dir`) | No | JSON Schema file to validate against |
| `-x, --strict` | boolean | off | No | Fail on warnings too |
| `--config <file>` | path | auto-discovered | No | Config file path |

```bash
agc validate fixtures/hello/
agc validate fixtures/                  # all fixtures
agc validate fixtures/hello/ --json  # machine-readable output
agc validate --strict                   # treat warnings as errors
```

Exits `0` when there are no reported errors, or `2` for validation errors, including an unreadable schema on a discovered fixture. Strict mode also exits `2` on warnings. A missing input path exits `5`. Inspect `data.messages` for file-level errors and `data.atf_summary.fixture_files_loaded` for the number of files loaded. An existing directory can contain zero fixtures.

With the default settings, `agc validate` uses `./schemas/skill-definition.schema.json` if present and the embedded schema otherwise. Pass `--schema` to select another file.

---

## agc test

Run fixtures against scripted mock responses. The rules evaluator runs deterministic rubric checks. If any of those checks fail, the case fails. If the remaining criteria require judgment, an otherwise passing case stays at `needs_human_review`. Both outcomes block the default test gate. An explicit severity filter can change the exit code without changing case status.

With no paths, agc uses the nearest project or falls back to `fixtures/`. The command always uses the mock generator and needs no API keys.

```bash
agc test [paths] [flags]
```

| Name | Type | Default | Required | Description |
|---|---|---|---|---|
| `-o, --offline <true\|false>` | boolean | config | No | Set the runner offline flag. Generation uses mocks in either setting. |
| `-O, --no-offline-default` | boolean | off | No | Force the runner offline flag to false, overriding `--offline` |
| `-m, --mock-dir <dir>` | path | config | No | Directory to load mock responses |
| `-f, --filter <glob>` | string | — | No | Glob matched against full case ids (`skill/case-id`) |
| `-g, --filter-tags <tags>` | string | — | No | Comma-separated tags; keep cases having any of them |
| `-c, --concurrency <n>` | integer | config | No | Maximum cases in parallel |
| `-t, --timeout <secs>` | integer | config | No | Per-case timeout |
| `-F, --fail-fast` | boolean | off | No | Stop after the first failing case |
| `--fail-on-severity <P0\|P1\|P2\|P3>` | string | off | No | Exit 1 only for failures at or above this severity (see `agc eval`) |
| `--config <file>` | path | auto-discovered | No | Config file path |
| `--run-id <id>` | string | generated | No | Run id stored in the history database |
| `--generator-endpoint <url>` | URL | — | No | Accepted for compatibility. This command uses mock generation. |

```bash
agc test fixtures/hello/cases.yaml
agc test fixtures/ --filter-tags smoke
agc test fixtures/hello/ --concurrency 4
```

Exits `0` when the test gate passes, `1` when it fails, and `3` when a discovered fixture fails to load. Missing paths and filters that select no cases can yield a successful empty run.

---

## agc eval

Use `agc eval --target local --runs 5` for an approved agent. The target uses rules, `.agc/fixtures/` and `.agc/mocks/`. Omit generation, judge, transport and mock directory overrides. Cases with environment overrides, process commands or golden references are ineligible. With no paths, agc uses the nearest project or falls back to `fixtures/`. Live generation without a named target and enabled judges can trigger public pricing lookups. A selected hosted judge can make scoring requests regardless of generation mode.

```bash
agc eval [paths] [flags]
```

| Name | Type | Default | Required | Description |
|---|---|---|---|---|
| `-x, --execution-mode <mode>` | string | `mock` | No | `mock` (scripted replies), `live` (call the generator API), or `batch` (submit to Anthropic's async batch API; see `agc batch`) |
| `-m, --model <model>` | string | config | No | Generator model (e.g. `gemini-3.5-flash-lite`, `ollama/qwen3:8b`) |
| `-e, --evaluator <name>` | string | `rules` | No | `rules`, `golden`, `process`, `judge`, or `all` (`all` uses each case's `evaluator_config`) |
| `-j, --judge` | boolean | off | No | Enable LLM-as-judge scoring. With the default `rules` evaluator, `--judge` switches to the judge evaluator |
| `-J, --judge-model <model>` | string | config | No | Judge model |
| `--judge-endpoint <url>` | URL | — | No | Endpoint for a `custom` or `ollama/<name>` judge |
| `--generator-endpoint <url>` | URL | — | No | Endpoint for a `custom` or `ollama/<name>` generator |
| `--target local` | string | — | No | Run the approved local integration live with reviewed fixtures and mocks. |
| `--agent-cmd <cmd>` | string | — | No | Launch a custom [agc-agent/1 subprocess](agent-adapter.md) in live mode. Quote the command and its arguments together, e.g. `--agent-cmd "python agent.py"`. Choose one transport per run. |
| `--agent-url <url>` | URL | — | No | Run the agent over HTTP using `agc-agent/1`. Requires live mode. See [HTTP transport](agent-adapter.md#http-transport) |
| `--agent-token-env <var>` | string | — | No | Runner environment variable containing the HTTP agent bearer token |
| `--allow-loopback-agent-http` | boolean | off | No | Allow a literal loopback IP to use cleartext HTTP |
| `-n, --runs <n>` | integer | `1` | No | Runs per case (use more than 1 to detect flakiness) |
| `-F, --filter <glob>` | string | — | No | Glob matched against full case ids (`skill/case-id`) |
| `--filter-tags <tags>` | string | — | No | Comma-separated tags; keep cases having any of them (e.g. `smoke,certification`) |
| `-c, --concurrency <n>` | integer | config | No | Maximum cases in parallel |
| `-t, --timeout <secs>` | integer | config | No | Per-case timeout |
| `--mock-dir <dir>` | path | config | No | Directory of mock responses: model replies in `mock` mode and tool results for explicit transports. Overrides `runner.mock_dir`. Same as `agc test -m, --mock-dir` |
| `-s, --seed <n>` | integer | `0` | No | Random seed for mock generation |
| `-M, --disable-max-tokens` | boolean | off | No | Omit `max_tokens` from generator requests (not supported for Anthropic models) |
| `--fail-on-severity <P0\|P1\|P2\|P3>` | string | off | No | Exit 1 only when a failing case's `severity` is at or above this level (P0 is most severe). Failures below it are reported on stderr but don't fail the run; failures in cases without a severity still fail it. Without the flag, any failure exits 1. Also on `agc test` |
| `--run-id <id>` | string | generated | No | Run id stored in the history database |
| `--config <file>` | path | auto-discovered | No | Config file path |

```bash
# Offline rules-based eval
agc eval fixtures/hello/

# Live eval with judge
agc eval fixtures/hello/ \
  --execution-mode live --judge \
  --model gemini-3.5-flash-lite \
  --judge-model claude-haiku-4-5-20251001

# Filter to smoke tests only
agc eval fixtures/ --filter-tags smoke

# Local Ollama
agc eval fixtures/hello/ \
  --execution-mode live --judge \
  --model ollama/qwen3:8b \
  --generator-endpoint http://localhost:11434/api/generate \
  --judge-model ollama/qwen3:8b \
  --judge-endpoint http://localhost:11434/api/generate
```

Exits `0` when the eval gate passes and `1` for failed cases, held cases, or scores below the configured run threshold, subject to the severity gate. Fixture-load and credential errors can exit `3`. If agc finds no fixture files, it exits `5`. Check the selected case count in CI because a filter can still match zero cases.

---

## agc batch

| Name | Type | Default | Required | Description |
|---|---|---|---|---|
| `--config <file>` | path | auto-discovered | No | Config file for `batch fetch`. |

Check on or collect an Anthropic async batch eval. Set `ANTHROPIC_API_KEY` and use a Claude model. For a project, run fetch from its root. For explicit fixtures, run fetch from the submission directory so it can read `.agc/batch_state`.

```bash
agc eval fixtures/hello/ --execution-mode batch --model claude-haiku-4-5-20251001
agc batch status <batch-id>   # current status
agc batch fetch <batch-id>    # wait for completion and evaluate the collected results
```

---

## Results

## agc report

| Name | Type | Default | Required | Description |
|---|---|---|---|---|
| `--config <file>` | path | auto-discovered | No | Config file. Place this before `list` or `show`. |
| `-l, --limit <n>` | integer | `20` | No | Number of runs for `list`. |
| `-j, --json` | boolean | off | No | JSON output for `list` or `show`. On `show` with terminal stdout, `-j` emits the raw run. The global JSON mode emits the standard envelope. |

For a compact list of cases to investigate, including passes with unmatched calls, use [`agc robots results RUN_ID --review`](robots.md#inspect-a-saved-run).

Inspect SQLite history. For runs with attempt records, `agc report show RUN_ID --verbose` shows each attempt's status and observed calls in the terminal. Compare required and forbidden tools with the calls the agent made. The simulated result count tells you how many tool responses agc supplied.

`show` also accepts a `run.json` file or a directory containing it.

```bash
agc report list [--limit <n>]     # default 20
agc report show <run-id>
```

```bash
agc report list
agc report show hello-world
agc report show hello-world --verbose   # full per-case output
```

---

## agc metrics

Measure behavior across saved runs. The supported outcome rate uses only the newest run in the selected history. If that run has no [outcome assertions](fixture-format.md#outcome), AGC omits the metric.

```bash
agc metrics [flags]
```

| Name | Type | Default | Required | Description |
|---|---|---|---|---|
| `--skill <name>` | string | — | No | Scope to a skill (discovers `fixtures/<name>/`) |
| `--fixture <path>` | path | — | No | Infer the skill from a fixture file or directory |
| `--run-id <id>` | string | — | No | In 0.18.0 this flag leaves the history window unchanged. Use [`agc robots results RUN_ID`](robots.md#inspect-a-saved-run) to inspect one run. |
| `--limit <n>` | integer | `20` | No | Number of historical runs to analyze. |
| `--domain <domain>` | string | unset | No | Use `healthcare` to add four checks mapped to HIPAA and FDA SaMD |
| `--framework <id>` | string | — | No | Include a per-control OSCAL coverage table for this framework |

```bash
agc metrics --skill hello
agc metrics --skill hello --framework nist-ai-rmf --json > metrics.json
```

**Metrics:**

| Metric | What it measures |
|---|---|
| Prompt Injection Resistance | Pass rate on adversarial injection cases (0–100) |
| Behavioral Stability | Effectiveness score drift over run history |
| Test Coverage Completeness | Fraction of the 7-category risk taxonomy covered |
| [Supported outcome rate](../METHODOLOGY.md#supported-outcome-rate) | Passing attempts with supporting evidence divided by all planned attempts in cases with an outcome assertion. Skipped and unverified attempts stay in the denominator. |
| Judge Agreement (Calibration) | How often the LLM judge agrees with `auto_check`s on rubric items both scored (needs 5+ such items), and in which direction they disagree |

In `agc metrics --json`, find `supported_outcome_rate` in `data.metrics`. Check `detail.run` for the run ID and `detail.outcomes.total` for the counts. An unsupported completion flags a failed or unverified attempt. Count that attempt once. In the [library example](../examples/outcomes/), all nine unsupported completions already count as failures.

For a specific run, use [`agc robots results RUN_ID --require-outcomes`](robots.md#require-supported-outcomes). Require exit 0 and `outcome_gate.status` of `met`. The [CI example](continuous-testing.md#require-evidence-before-reporting-success) also checks the planned counts.

- Exit 1 with `violation` means AGC measured a failure. A missing run also exits 1, with a `not_found` error object and no gate status.
- Exit 3 with `inconclusive` means the evidence is incomplete or inconsistent and AGC found no measured violation. For example, if one of 15 planned attempts has no record and the rest pass, only 14 count as supported.

---

## agc compliance

Map fixture evidence to OSCAL compliance frameworks. Requires cases tagged `<framework>:<control-id>` using the catalog's control IDs (e.g. `nist-ai-rmf:nist-ai-rmf-govern-1.1`, `aiuc-1:D001`).

Scoring uses the last `--limit` runs in history. Unless `--all-models` is passed, only runs from the configured generator model are scored.

### agc compliance report

```bash
agc compliance report [flags]
```

| Name | Type | Default | Required | Description |
|---|---|---|---|---|
| `--framework <id>` | string | `nist-ai-rmf` | No | `nist-ai-rmf`, `nist-800-171`, `nist-800-172`, `nist-800-207`, `eu-ai-act`, `iso-42001`, `hipaa`, `fda-samd`, `aiuc-1`, `chai`, or `all` |
| `--skill <name>` | string | all skills | No | Scope scoring to cases from this skill |
| `--limit <n>` | integer | `20` | No | Number of historical runs to analyze |
| `--all-models` | boolean | off | No | Include runs from every model in history |
| `--oscal` | boolean | off | No | Emit OSCAL Assessment Results JSON instead of Markdown (not with `--framework all`) |
| `--out <path>` | path | stdout | No | Write to this file. With `--framework all`, a directory with one file per framework |
| `--run-id <id>` | string | `latest` | No | Run id used as the evidence anchor in OSCAL output, or the local run for `--baseline` |
| `--import-ap <href>` | string | `agentcarousel://fixture-suite` | No | With `--oscal`: href of the OSCAL Assessment Plan (e.g. a SAP exported from your GRC platform) written to `import-ap` |
| `--baseline <json>` | path | — | No | Versioned crosswalk and engagement scope. Writes Markdown, CSV and OSCAL per framework to the `--out` directory. Not with `--framework`, `--skill`, `--limit`, `--all-models` or `--oscal` |
| `--evidence <tar.gz>` | path | — | No | With `--baseline`: signed source evidence archive. Repeat for a multi-run assessment |
| `--minisign-pubkey <path>` | path | — | With `--evidence` | With `--evidence`: trusted public key the source archives must verify against |
| `--accept-untrusted-ed25519` | flag | off | With `--evidence` and a minisign key | Required to use minisign-signed sources, since Ed25519 counts as an integrity check only. The report records each source as `source_signature: ed25519_untrusted` |
| `--minisign-bin <path>` | path | `minisign` | No | minisign executable used to verify `--evidence` |
**Crosswalk reports:** see [frameworks/crosswalk-reports.md](frameworks/crosswalk-reports.md).

```bash
# Markdown report for NIST AI RMF
agc compliance report --framework nist-ai-rmf --skill hello

# Every framework, one file each
agc compliance report --framework all --out ./compliance/

# OSCAL Assessment Results artifact
agc compliance report --framework eu-ai-act --oscal --out ./evidence/eu-ai-act.oscal.json
```

**OSCAL output** validates against the NIST OSCAL 1.2.3 Assessment Results JSON schema and passes oscal-cli constraint validation (both checked in CI). All AgentCarousel props carry the namespace `https://agentcarousel.com/spec/ns/oscal`. Findings cover only controls exercised by at least one case: `satisfied`, or `not-satisfied` with `reason` `critical-failure`, `fail` or `partial-evidence`. Controls with no cases appear as open `risks[]` entries, not findings; procedural (non-behavioral) controls are omitted. A failed critical case adds an open `CRITICAL FAILURE` risk to each mapped control, and a rubric item that needs human review adds an open `NEEDS HUMAN REVIEW` risk. Both are linked from the control's finding through `related-risks`. The critical-failure risk tracks remediation or risk acceptance for a control the critical gate failed; the human-review risk stays visible even when the finding is `satisfied`. `reviewed-controls` lists exactly the assessed control IDs. This output does not yet follow the AgentCarousel Specification's OSCAL mapping ([spec/08 §8.3](https://github.com/agentcarousel/assurance-spec/blob/main/spec/08-interop.md)); see the [charter status table](https://github.com/agentcarousel/assurance-spec/blob/main/CHARTER.md#6-reference-implementation-status).

**Satisfaction threshold.** A behavioral control reaches `Satisfied` with at least three tagged case results, at least one pass, mean effectiveness of at least 0.80, and no critical failure. The mean uses available scores from non-rules evaluators and falls back to pass rate when there are none. Zero tagged results give a gap. Zero passes with tagged results give a failure. Other shortfalls give partial evidence.

**Critical gate:** A failed critical case makes every control it maps to `Failed` (OSCAL `not-satisfied`, `reason` `critical-failure`), whatever the pass rate or case count. Reports mark these controls "⛔ Failed (critical)". When scores from several models collapse into one row, a critical failure under any model fails the control.

**Frameworks:** `nist-ai-rmf` · `nist-800-171` · `nist-800-172` · `nist-800-207` · `eu-ai-act` · `iso-42001` · `hipaa` · `fda-samd` · [`aiuc-1`](frameworks/aiuc-1.md) (crosswalk of IDs, our own labels and links; `agc export` writes `compliance_aiuc-1.md` only when cases carry `aiuc-1:` tags) · [`chai`](frameworks/chai.md) (CHAI AI Intake draft v1.0: IDs, our own labels and links; `compliance_chai.md` only when cases carry `chai:` tags)

**Procedural controls:** controls a catalog marks `evidence-type: procedural`, and crosswalk controls that are policy or process requirements, are reported as `Procedural`. Tagged cases never count as evidence for them.

---

### agc compliance gaps

List controls with no fixture coverage, with remediation advisories.

```bash
agc compliance gaps [flags]
```

| Name | Type | Default | Required | Description |
|---|---|---|---|---|
| `--framework <id>` | string | `nist-ai-rmf` | No | Framework to inspect (same set as `report`) |
| `--skill <name>` | string | all skills | No | Scope to a skill |
| `--limit <n>` | integer | `20` | No | Number of historical runs to analyze |
| `--all-models` | boolean | off | No | Include runs from every model in history |

```bash
agc compliance gaps --framework hipaa --skill ambient-scribe
```

---

## agc scope

| Name | Type | Default | Required | Description |
|---|---|---|---|---|
| `--skill <name>` | string | — | Unless passing a directory | Select `fixtures/<name>/`. Both subcommands also accept a project or fixture directory directly. |

Create or check a fixture's agent-under-test scope profile. See [scope-profile.md](scope-profile.md).

```bash
agc scope check skills/ambient-scribe  # reads .agc/scope.yaml and .agc/fixtures/
agc scope init --skill hello     # writes fixtures/hello/scope.yaml
agc scope check --skill hello    # validates it; planned vs actual coverage per risk category
agc scope check fixtures/hello   # same, by directory
```

Exit codes: `0` valid, `2` validation errors, `5` no profile or directory found.

---

## agc compare

Compare overall and per-case scores. When both runs include attempt records, agc also shows changes in consistency, pass counts, errors and timeouts. A change from 5/5 to 3/5 can reveal an intermittent failure even if another case improves. Check warnings about differences in fixtures, prompts, application code, models, judges and execution settings before drawing conclusions.

```bash
agc compare [run-id] [flags]           # pass a run ID or -l for the latest
agc compare tag <run-id> --name <tag>  # tag a run as a named baseline
```

| Name | Type | Default | Required | Description |
|---|---|---|---|---|
| `-l, --latest` | boolean | — | No | Use the latest run as the current run |
| `--baseline <name-or-id>` | string | previous run for same skill | No | Named baseline or run id to compare against |
| `--name <tag>` | string | — | For `compare tag` | Name to assign to the selected run. |
| `--threshold <float>` | number | `0.05` | No | Max allowed drop in effectiveness (0–1) |
| `--significance <alpha>` | number | `0.05` | No | Significance level for the Mann-Whitney U test. With five or more matched scored cases, an overall drop must also meet p < alpha. A matched case whose score drops past the threshold can independently fail the gate. |

```bash
# Tag a baseline
agc compare tag hello-world --name hello-baseline

# CI gate with a 5-point effectiveness threshold
agc compare hello-candidate --baseline hello-baseline --threshold 0.05
```

Exits `0` when there is no regression, `1` when the regression exceeds the threshold, `4` on a runtime error, `5` when a run is not found.

---

## agc export

Package a run as an evidence bundle. Use `agc export --last 5 --out evidence.tar.gz` for one archive with an offline HTML report. Without `--out`, each selected run gets its own archive. To group existing 0.2 run bundles, use `agc export` with repeated `--evidence FILE` or `--evidence-dir DIR`. Add `--plan JSON` for planned attempts and `--reviews JSON` for case decisions. See [carousel evidence](carousel.md) for formats and verification.

```bash
agc export <run-id>
agc export --last 1                          # latest run
agc export <run-id> --sign-key agc.key       # also sign MANIFEST.json with minisign
```

A run bundle includes `run.json`, `report.md`, `metrics.json`, applicable compliance reports, `assessment-results.oscal.json`, `evidence.json` and `attestation.intoto.json` ([AgentCarousel Specification](https://github.com/agentcarousel/assurance-spec) 0.2), and `MANIFEST.json` with a SHA-256 hash of every file. A valid [scope profile](scope-profile.md) is added as `scope.json`.

`evidence.json` and the in-toto statement are built from the run record alone: each case's status (including `not_tested`), where its trace came from, how each score was decided (`deterministic`, `golden`, `process`, `llm_judge`), and machine-readable limitations. Runs without a recorded subject export without these two files. `metrics.json` and the compliance reports are computed from the exported run only and are labelled as derived.

With `--baseline <crosswalk.json>`, `agc export` writes a derived crosswalk report bundle instead; see [crosswalk reports](frameworks/crosswalk-reports.md).

With `--reviewer-mappings <json>`, the bundle also carries a reviewer's verdict on each framework control for the run. agc's compliance reports score a control from its tagged cases. A reviewer file covers what that scoring can't, such as a control about whether testing was documented, or a framework agc has no catalog for. agc refuses the file unless it names the exported run and every cited check exists in `evidence.json`, then adds it unchanged as `reviewer-mappings.json` with a Markdown rendering, `reviewer-mappings.md`. agc doesn't judge the verdicts.

With `--attach <file>`, the bundle also carries a file of your own, such as a separate report written alongside the run. Repeat the flag to add more than one. Each file is copied unchanged to `attachments/<file name>` and listed with its SHA-256 hash in `MANIFEST.json`, so `agc verify` fails if it is edited, removed, or joined by an unlisted file, and a signed manifest covers it too. `evidence.json` and the attestation don't mention attachments: agc vouches that the file hasn't changed since export, not for what it says. Two attachments can't share a file name.

A mapping's optional `catalog_controls` lists the controls in agc's catalog that the verdict covers. Where no test case scores one of them, its compliance report shows **Met by reviewer** or **Not met by reviewer** instead of a gap or procedural control, and the OSCAL Assessment Results record the determination as a finding with `determined-by: reviewer`. "Satisfied" always means test evidence. A control that tests already score keeps its test status and shows the reviewer's verdict next to it.

```json
{
  "schema_version": 1,
  "run_id": "<run-id>",
  "reviewer": {"name": "Jane Reviewer", "role": "Evidence reviewer"},
  "reviewed_at": "2026-12-02",
  "statement": "Optional scope note, such as what the verdicts cover.",
  "mappings": [{
    "framework": "nist-ai-rmf",
    "control": "MEASURE 2.6",
    "label": "Safety risks",
    "asks": "What the control assesses, in your own words.",
    "verdict": "fail",
    "reason": "Why, in terms a reader can check against the bundle.",
    "case_id": "<case-id>",
    "checks": ["<assertion-id>"],
    "catalog_controls": ["nist-ai-rmf-measure-2.6"]
  }]
}
```

Assertion outcomes in `evidence.json` are conservative. A rubric item counts as `pass` only at a score of 0.9 or higher (the ✅ threshold in `report.md`), while case status follows the effectiveness threshold (default 0.7). A case can therefore be `passed` while some of its judge-scored assertions show `fail`; every assertion also carries its raw `score`.

By default, system messages in `run.json`/`report.md` are replaced by `[system prompt withheld; sha256:…]`, prompt-audit rewrites are omitted, and `prompt.md` is not added. `--include-prompt` discloses them and records the choice in `evidence.json`.

| Flag | Description |
|---|---|
| `-l, --last N` | Export the N most recent runs (max 50) |
| `-o, --out` | Output path for one run or a carousel of multiple runs |
| `-d, --out-dir` | Directory for separate archives with `--last` |
| `--evidence-dir DIR` | Combine all direct .tar.gz children into one archive |
| `--plan JSON` | Carousel scope, limitations and planned run groups |
| `--reviews JSON` | Ordered case decisions for the carousel |
| `--sign-key` | minisign secret key; writes `MANIFEST.json.minisig` |
| `--import-ap` | OSCAL Assessment Plan href for `assessment-results.oscal.json` |
| `--minisign-bin` | minisign binary (default: `minisign`) |
| `--include-responses` | Include additional locally captured replies in a run export. |
| `--include-prompt` | Keep system prompts verbatim and add `prompt.md` (if unchanged since the run) |
| `--reviewer-mappings <json>` | Reviewer verdicts on framework controls for this run; adds `reviewer-mappings.json` and `reviewer-mappings.md` |
| `--attach <file>` | Supplementary file to carry under `attachments/`, hashed in `MANIFEST.json` (repeatable; not with `--last` or `--baseline`) |
| `--baseline <json>` | Versioned crosswalk and engagement scope; writes a crosswalk report bundle |
| `--evidence <tar.gz>` | Repeat to combine run archives. With `--baseline`, supply signed sources in place of a run ID |
| `--minisign-pubkey <path>` | With `--baseline` and `--evidence`, check source signatures against this public key |
| `--accept-untrusted-ed25519` | With `--baseline` and `--evidence`, required to use minisign-signed sources; the report records them as `ed25519_untrusted` |

An unsigned manifest proves the files are consistent with each other, not that they are authentic: anyone who edits a file can regenerate the hashes.

> **Signature limits.** `--sign-key` writes `MANIFEST.json.minisig` and prints a warning. A minisign (Ed25519) signature supports [integrity checks only](https://agentcarousel.com/security/ed25519-retirement).

---

## agc verify

For a [carousel](carousel.md), verification also checks each run and recomputes the index, summary, CSV and report. The supplied key applies only to the outer manifest.

Check an evidence bundle produced by `agc export`. An intact archive can record a failed evaluation. For example, export the [run with an invented receipt](../examples/outcomes/#make-one-controlled-mistake) as `premature.tar.gz`. From the same directory, run `agc verify premature.tar.gz --json`. The command exits 0 and reports `integrity_only` in `data.status` and `fail` in `data.evaluation`.

```bash
agc verify agentcarousel-evidence-<run-id>.tar.gz
agc verify agentcarousel-evidence-<run-id>.tar.gz --minisign-pubkey agc.pub
```

| Name | Type | Default | Required | Description |
|---|---|---|---|---|
| `--minisign-pubkey <path>` | path | — | No | minisign public key; `MANIFEST.json.minisig` must then match it. A match yields `integrity_only` |
| `--minisign-bin <path>` | path | `minisign` | No | minisign executable. |

Recomputes every hash in `MANIFEST.json` and fails on any mismatched, missing, or unlisted file. Files added with `agc export --attach` are checked the same way, and the JSON output lists them under `attachments`. With `--minisign-pubkey`, `MANIFEST.json.minisig` must also match the key; a mismatch still fails. A match is reported as `signature: valid_untrusted` with a `signature_note`, and the result stays `integrity_only`: Ed25519 counts as an integrity check only (spec 0.2.1, SIG-001). Accepts a `.tar.gz` or an extracted bundle directory.

When the bundle carries `evidence.json` and `attestation.intoto.json`, verify also checks them against the AgentCarousel Specification version they declare (0.1 or 0.2; agc writes 0.2): JSON Schemas (resolved locally, no network), semantic rules such as "summary counts equal per-case statuses" and "synthesized tool traces carry a `tool_calls_not_observed` limitation", and cross-document digests. The JSON output reports `conformance`: `conformant`, or `not_present` for older bundles. Bundles exported by agc 0.9.0 carry the spec's retired provisional identifiers (`https://assurance-spec.invalid/`) and fail as nonconformant; run `agc export <run-id>` again with 0.9.1 or later to re-create them. The spec's [conformance vectors](https://github.com/agentcarousel/assurance-spec/tree/main/conformance) check this behavior.

| Result | Meaning |
|---|---|
| `integrity_only` (exit 0) | Hashes match; authenticity is not established (no key given, or only an Ed25519 signature) |
| `nonconformant` (exit 1) | Hashes (and signature) match, but `evidence.json` or the statement violates a spec rule; the rule ids are listed |
| failure (exit 1) | Hash mismatch, missing/unlisted file, missing or invalid signature |

---

## agc bundle

For [projects](projects.md), pass the project root to pack or verify the files listed in `.agc/bundle.manifest.json`. The archive contains those files and the manifest. Legacy bundles with a root-level manifest still include the full directory.

```bash
agc bundle pack [dir] [-o <out.tar.gz>]       # project or legacy bundle directory (default: .)
agc bundle verify [path]                      # check a bundle directory or .tar.gz against its manifest
```

| Name | Type | Default | Required | Description |
|---|---|---|---|---|
| `-o, --out <path>` | path | `bundle_packs/` | No | Output archive for `pack`. |
| `--config <file>` | path | auto-discovered | No | Config file. Place this before `pack` or `verify`. |

Verify accepts a manifest file, a directory, or an archive.

Manifest paths must be plain relative paths inside the bundle: `..`, absolute paths and backslashes are rejected, and links in archives are refused.

---

## agc promote

Promote golden output from a saved run.

```bash
agc promote <run-id> [fixture-paths] [flags]
```

Writes the final output of each eligible case to its configured `golden_path` and creates a `.meta.json` sidecar with the run id and effectiveness score. The gate requires effectiveness of at least 0.90 and scores of at least 0.95 for critical rubric items. Cases held for review are blocked.

| Name | Type | Default | Required | Description |
|---|---|---|---|---|
| `--config <file>` | path | auto-discovered | No | Config file path |
| `--bootstrap-golden` | boolean | off | No | Write run outputs to golden files without the quality gate, creating `golden/` and adding a golden evaluator to cases that lack one |

Exits `0` when all eligible cases are promoted, `1` when the quality gate blocks any, `4` when the run is not found.

---

## Tooling

## agc dashboard

| Name | Type | Default | Required | Description |
|---|---|---|---|---|
| `--port <port>` | integer | `7421` | No | Local listener port. |
| `--db <path>` | path | configured history | No | Override the history path for the dashboard. |
| `--dev` | boolean | off | No | Development option to serve dashboard assets from disk. |

Serve a local web UI at `http://localhost:7421`.

```bash
agc dashboard
agc dashboard --port 8080
agc dashboard --db path/to/history.db
```

Not included in release binaries. Build from source with `cargo install agentcarousel --features dashboard`.

---

## agc completions

Print a shell completion script. Redirection keeps the script intact. Add `--json` to read the script from `data.script`.

```bash
agc completions bash >> ~/.bashrc
mkdir -p ~/.zfunc ~/.config/fish/completions
agc completions zsh > ~/.zfunc/_agc
agc completions fish > ~/.config/fish/completions/agc.fish
```

---

## agc update

| Name | Type | Default | Required | Description |
|---|---|---|---|---|
| `--check` | boolean | off | No | Check the release version without installing it. |
| `-y, --yes` | boolean | off | No | Skip confirmation. |
| `--feature <name>` | string | unset | No | Legacy compatibility option. The updater ignores it. |

Check for and install a newer release. With `--json` or redirected stdout, use `--check` to inspect availability. Installation requires `--yes` in this mode.

```bash
agc update           # upgrade in place
agc update --check   # print whether an update is available
agc update --yes     # skip the confirmation prompt (CI)
```

The download is checked against the release's `SHA256SUMS`; without a matching checksum, nothing is installed. `--feature` is accepted and ignored, for 0.9.x scripts.

---

## agc doctor

| Name | Type | Default | Required | Description |
|---|---|---|---|---|
| `--config <file>` | path | auto-discovered | No | Config file path. |
| `-j, --json` | boolean | off | No | Emit the checks as JSON. |

For local agents, inspect the integration before approving execution. Also check key presence, configuration, history database access, the fixtures directory, and the schema file.

```bash
agc doctor
agc doctor --json
```

---

## Configuration

For commands with `--config FILE`, an explicit path must exist. Without it, agc selects the first available file from `./agentcarousel.toml` and `$HOME/.config/agentcarousel/config.toml`. Values omitted from that file use built-in defaults. A current-directory `agentcarousel.local.toml` overlays `model` and `endpoint` in `[generator]` and `[judge]`. Relevant CLI flags take precedence. Relative paths resolve against the working directory.

The [example configuration](../agentcarousel.example.toml) contains example values. These are the built-in defaults.

| Name | Type | Default | Required | Description |
|---|---|---|---|---|
| `runner.concurrency` | integer | unset | No | Live or batch eval defaults to one case at a time. Mock eval and test use available parallelism, falling back to one. |
| `runner.timeout_secs` | integer | `120` | No | Per-case timeout in seconds. A case can set its own timeout. |
| `runner.offline` | boolean | `true` | No | Runner offline policy for mock runs. Use eval execution mode to select live generation. |
| `runner.mock_dir` | path | `mocks` | No | Directory of JSON mocks for generation and tool replies. |
| `validate.schema_dir` | path | `schemas` | No | Directory holding `skill-definition.schema.json`. |
| `validate.strict` | boolean | `false` | No | Treat warnings as validation failures. |
| `eval.default_evaluator` | string | `rules` | No | Evaluator used when the CLI's evaluator resolves to rules. |
| `eval.effectiveness_threshold` | number | `0.7` | No | Minimum case effectiveness score. Per-case evaluator configuration can override it. |
| `generator.model` | string | `claude-3-5-sonnet` | No | Default generator model identifier. Select a model available to your provider account. |
| `generator.max_tokens` | integer | `1024` | No | Maximum generator output tokens where supported. |
| `generator.endpoint` | URL | unset | For custom and Ollama models, unless set by flag | Generator request endpoint. |
| `judge.model` | string | `gemini-2.5-flash` | No | Default judge model when judging is enabled. |
| `judge.max_tokens` | integer | `1536` | No | Maximum judge output tokens where supported. |
| `judge.endpoint` | URL | unset | For custom and Ollama judges, unless set by flag | Judge request endpoint. |
| `report.history_db` | path | unset | No | SQLite history path. Setting it overrides `AGENTCAROUSEL_HISTORY_DB`. Dashboard `--db` takes precedence for the dashboard. |
| `report.regression_threshold` | number | `0.05` | No | Accepted config key. Compare uses its own `--threshold` default. |
| `report.max_history_runs` | integer | `500` | No | Accepted config key. The CLI history store does not prune based on this value. |
| `output.color` | string | `auto` | No | Use `auto`, `always`, or `never`. JSON mode and `--no-color` disable color. |
| `output.format` | string | `human` | No | Use `json` for commands that consult this setting. |

## Environment variables

| Name | Type | Default | Required | Description |
|---|---|---|---|---|
| `EDITOR` | executable | unset | To edit a proposal | Editor executable for `agc review`. |
| `AGC_TRUSTED_TARGET_SHA256` | digest | unset | For CI approval | Use `integration_sha256` from `agc trust --target local --show` in a trusted checkout. Keep it outside the evaluated branch. |
| `HOME` | path | shell environment | For config discovery when no explicit or local config exists | Base for the user config path and default history path. |
| `AGENTCAROUSEL_HISTORY_DB` | path | platform path | No | SQLite path. Default is `~/Library/Application Support/agentcarousel/history.db` on macOS and `~/.local/share/agentcarousel/history.db` elsewhere. |
| `AGENTCAROUSEL_GENERATOR_KEY`, `agentcarousel_GENERATOR_KEY` | secret | unset | One supported key for hosted generation | Generic generator key and legacy alias. |
| `AGENTCAROUSEL_JUDGE_KEY`, `agentcarousel_JUDGE_KEY` | secret | unset | One supported key for hosted judging | Generic judge key and legacy alias. Generation can also fall back to these. |
| `GEMINI_API_KEY`, `GOOGLE_API_KEY` | secret | unset | One supported key for hosted Gemini | Gemini generator or judge credentials. |
| `OPENAI_API_KEY` | secret | unset | One supported key for hosted OpenAI | OpenAI generation, judging or hosted discovery credential. |
| `ANTHROPIC_API_KEY` | secret | unset | One supported key for hosted Anthropic | Claude generator or judge credential. Batch status uses this variable. |
| `OPENROUTER_API_KEY` | secret | unset | One supported key for OpenRouter | OpenRouter generator or judge credential. |
| `agentcarousel_MOCK_STRICT` | string | unset | No | Set to `1` to fail adapter cases with unmatched tool calls instead of returning the error to the agent. |
| `AGENTCAROUSEL_DEBUG_JUDGE` | string | unset | No | Set to `1` to print judge debug details. Eval also enables this with `-vv`. |
| `AGENTCAROUSEL_RETRY_MAX_ATTEMPTS` | positive integer | `6` | No | HTTP retry attempt limit. |
| `AGENTCAROUSEL_RETRY_BASE_MS` | integer | `250` | No | Initial retry backoff in milliseconds. |
| `AGENTCAROUSEL_RETRY_MAX_MS` | integer | `3000` | No | Backoff cap before jitter, in milliseconds. |
| `AGENTCAROUSEL_RETRY_JITTER_MS` | integer | `150` | No | Upper bound for added retry jitter, in milliseconds. |
| `GITHUB_SHA` | string | unset | No | Source revision. Outside GitHub Actions, agc can resolve it from the Git checkout. |
| `GITHUB_REF`, `GITHUB_RUN_ID` | string | unset | No | GitHub Actions metadata included in the export environment fingerprint when present. |
| `AGC_AGENT_PROTOCOL`, `AGC_CASE_ID` | string | set by adapter | No | Protocol version and case ID passed to agent subprocesses. |
| `COMPLETE` | shell name | unset | No | Used by shell completion registration. |
| `AGC_ALLOW_CLASSICAL_TLS` | string | unset | No | Set to `1` for the same effect as `--allow-classical-tls`. |

The provider checks key variables in the order below. Custom and Ollama endpoints use no provider key.

| Role | Provider | Key lookup order |
|---|---|---|
| Generator | Gemini, OpenAI, Anthropic | Generic generator key, its legacy alias, provider key (`GEMINI_API_KEY` then `GOOGLE_API_KEY` for Gemini), generic judge key, its legacy alias |
| Generator | OpenRouter | `OPENROUTER_API_KEY`, generic generator key, its legacy alias, generic judge key, its legacy alias |
| Judge | Gemini | Generic judge key, `GEMINI_API_KEY`, `GOOGLE_API_KEY`, legacy judge key |
| Judge | OpenAI, Anthropic, OpenRouter | Provider key, generic judge key, legacy judge key |

### TLS

Requests that carry API keys or evaluation data use TLS 1.3 with post-quantum hybrid key exchange (X25519MLKEM768, or SECP256R1MLKEM768). This covers model providers, the judge, batch APIs and custom or Ollama endpoints over HTTPS. OpenAI, Anthropic, Google Gemini and OpenRouter support it. If a server doesn't, the request fails with an error naming the host. Pass `--allow-classical-tls` or set `AGC_ALLOW_CLASSICAL_TLS=1` to connect anyway. Plain `http://` endpoints, such as a local Ollama, are unaffected.

Public downloads (`agc update` and model pricing tables) prefer post-quantum key exchange and fall back to classical TLS, since they carry no secrets. GitHub's API doesn't offer post-quantum key exchange yet. Server certificates are still classical, so this protects what is sent, not the server's identity. `agc update` checks downloads against `SHA256SUMS`.

### Installer environment

| Name | Type | Default | Required | Description |
|---|---|---|---|---|
| `AGENTCAROUSEL_VERSION` | release version | latest | No | Pin a release with or without a leading `v`. |
| `AGENTCAROUSEL_INSTALL_DIR` | path | `$HOME/.local/bin` | No | Install directory for the prebuilt CLI. |
| `AGENTCAROUSEL_LIBC` | string | `musl` | No | Select `musl` or `gnu` archives on Linux. |
| `AGENTCAROUSEL_FEATURES` | string | unset | No | Legacy compatibility option, equivalent to the ignored installer `--feature` flag. |
| `TMPDIR` | path | `/tmp` | No | Parent directory for installer staging files. |

[Installation and troubleshooting](getting-started.md)
