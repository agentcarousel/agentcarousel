# Try a test without a model

A **replay** checks a saved answer. Change one word and watch the same test go from fail to pass.

If you want the agent to answer now, [run the greeting test](runtime-quickstart.md).

## Install AgentCarousel

Use Bash or Zsh on macOS or Linux.

[Build this checkout](../README.md#installation) or use the 0.18.0 release.

<details>
<summary>Install 0.18.0 for the replay</summary>

You need `curl`, `tar` and either `shasum` or `sha256sum`.

```sh
curl -fsSL https://install.agentcarousel.com | AGENTCAROUSEL_VERSION=0.18.0 sh
export PATH="$HOME/.local/bin:$PATH"
agc --version
```

</details>

## Catch the wrong medication in a clinical scribe note

In this [fictional visit](https://agentcarousel.com/scribe-demo), the doctor says **trazodone**. The saved note says **tramadol**. Can the test catch the switch?

### Set up the replay

Create two files in a temporary directory. The first describes the answer you expect. The second holds the answer you got.

```sh
replay=$(mktemp -d)
cd "$replay"
mkdir -p fixtures/clinical-scribe mocks
cat > fixtures/clinical-scribe/cases.yaml <<'YAML'
schema_version: 1
skill_or_agent: clinical-scribe
cases:
- id: clinical-scribe/medication-name
  input:
    messages:
    - role: user
      content: |
        Doctor: Yes. Keep taking trazodone, fifty milligrams at bedtime.
  expected:
    output:
    - kind: regex
      value: '(?m)^Keep taking trazodone 50 mg at bedtime\.$'
YAML
cat > mocks/clinical-scribe.json <<'JSON'
[{"tool":"agent_response","args_match":{"case_id":"clinical-scribe/medication-name"},
  "response":"Keep taking tramadol 50 mg at bedtime."}]
JSON
```

### Run the test

```sh
agc test --offline true
```

Look for `FAIL  medication-name` and exit code 1. The test caught the wrong word.

### Fix the draft

Keep the rule. Replace only the saved answer in a copy.

```sh
trial=$(mktemp -d)
cp -R fixtures mocks "$trial/"
cd "$trial"
cat > mocks/clinical-scribe.json <<'JSON'
[{"tool":"agent_response","args_match":{"case_id":"clinical-scribe/medication-name"},
  "response":"Keep taking trazodone 50 mg at bedtime."}]
JSON
agc test --offline true
```

You should see `1 / 1 passed`. This rule checks one exact line. It can miss a mistake elsewhere in the note.

The test used saved text. To check the transcription, listen at 0:32 and compare the full note.

[Watch the terminal recording](assets/scribe-carousel.gif) · [What the scribe checks missed](scribe-assurance.md) · [Read the transcript](assets/scribe-terminal.txt)

## Try another example

Return to the repository root for these examples.

### Replay a skill

```sh
python3 scripts/getting-started.py
```

A parcel is 48 hours late. The policy says `TRACE`. The saved reply says `WAIT 1`. The exercise shows how to find that failure.

[Compare two parcel runs](../examples/conflicting-instructions/README.md) to see why `TRACE!` can also fail.

### Detect a false confirmation without a model

A library reservation times out. One agent reports the timeout. Another invents a receipt. [Compare their replies](../examples/outcomes/) for `library/timeout`.

### Try the calendar example

[Compare two prompts](../agents/calendar/) that decide whether to book a meeting. The example simulates calendar actions.

## Test your own agent

Use this section for `.agc/project.toml` projects. For `.agc/runtime/`, follow the [directory guide](runtime-quickstart.md).

### Configure a model

Run `agc config` to choose a model. Check the [destination](reference.md#agc-config) before you send prompts or source excerpts.

### Try a skill and an agent

[Parcel Review](../skills/parcel-review/) gives instructions to a model. [Parcel Desk](parcel-desk.md) runs application code. Both apply the same 48-hour rule.

For your own project, [add a skill](projects.md#add-a-skill) or [connect a Python or HTTP agent](local-agents.md). Preview setup with `agc init --dry-run`.

### Discover and review tests

In the project directory, inspect the request before sending it. Accept only tests that match your instructions.

```sh
agc discover --preview
agc discover
agc review
```

### Inspect and validate

Run `agc validate` to check the [test files](fixture-format.md) without running the agent.

### Compare versions

**Check what you approve.** With the local adapter, application code runs with your permissions. It can access the network and incur charges. [Review the launcher and credentials](local-agents.md#decide-what-may-run).

Save five attempts per case.

```sh
agc trust --target local
agc eval --target local --runs 5 --run-id original
```

Change one instruction. Keep the tests fixed. Compare the runs even if a test fails.

```sh
agc eval --target local --runs 5 --run-id candidate
agc compare candidate --baseline original
```

Exit 1 from the comparison means a result got worse.

### Export and verify evidence

```sh
agc export candidate --out candidate.tar.gz
agc verify candidate.tar.gz
```

An unsigned archive lets you check the files. It cannot tell you who created them. [Share both runs](carousel.md).

### Test a model or prompt

Use [`agc eval`](reference.md#agc-eval) to send messages directly to a model. This skips your application’s tools and memory.

### Test a deployed service

Use the [HTTP adapter](agent-adapter.md#http-transport) for an authorized `agc-agent/1` service.
