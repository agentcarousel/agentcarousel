# Try AgentCarousel without a model

Replay a saved answer offline to see how AGC catches a mistake.

## Install AgentCarousel

[Build this checkout](../README.md#installation) or install a release with `cargo install agentcarousel` or `brew install agentcarousel/agentcarousel/agentcarousel`.

To install 0.18.0 on macOS or Linux, run these commands.

```sh
curl -fsSL https://install.agentcarousel.com | AGENTCAROUSEL_VERSION=0.18.0 sh
export PATH="$HOME/.local/bin:$PATH"
agc --version
```

## Replay a skill

From the repository root, run the interactive example.

```sh
python3 scripts/getting-started.py
```

A parcel is 48 hours late. The policy requires `TRACE`. The saved reply says `WAIT 1`, so the same case fails five times.

<details>
<summary>Try a second example with a fictional medical note</summary>

The doctor said **trazodone**. The note says **tramadol**. Create the rule and the saved answer in a temporary directory.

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
agc test --offline true
```

Expect `FAIL  medication-name` and exit 1. Correct the saved answer and rerun the same test.

```sh
sed -i.bak 's/tramadol/trazodone/' mocks/clinical-scribe.json
agc test --offline true
```

Expect `1 / 1 passed`. This test checks only the quoted line.

</details>

## Test your own agent

The following commands use a [local agent](local-agents.md) with `.agc/project.toml`. Choose a model with `agc config` and check the destination before sending prompts or code.

### Inspect and validate

Preview the request, review the proposed tests and check the files.

```sh
agc discover --preview
agc discover
agc review
agc validate
```

### Compare versions

Review the launcher and credentials first. A local adapter runs with your permissions and can make paid network calls.

```sh
agc trust --target local
agc eval --target local --runs 5 --run-id original
```

Change one instruction and keep the tests fixed.

```sh
agc eval --target local --runs 5 --run-id candidate
agc compare candidate --baseline original
```

Exit 1 from `compare` means a result got worse.

### Export and verify evidence

```sh
agc export candidate --out candidate.tar.gz
agc verify candidate.tar.gz
```

Verification checks the files. An unsigned archive cannot identify its author.

### Try the calendar example

[Compare two prompts](../agents/calendar/) with a local model and simulated calendar actions.
