# Getting started

Run the [README Quickstart](../README.md#quickstart) first. The recipes below use its workspace, fixture, and SQLite history. Run them from the same directory.

## Inspect and validate

```sh
agc report show first-eval --verbose
curl -fsSL --create-dirs -o schemas/skill-definition.schema.json \
  https://agentcarousel.com/schemas/fixture/v1.json
agc validate fixtures/prompt-injection-detector/cases.yaml
```

`report show` prints the recorded reply and case result. `validate` reads the fixture schema from disk and checks the suite without running it. From a repository checkout, the schema is already present, so the download above is only needed when building a fixture outside the repository. See the [fixture format](fixture-format.md) to write assertions, rubrics, and evaluator settings.

## Compare two runs

```sh
agc compare tag first-eval --name smoke-baseline
agc eval fixtures/prompt-injection-detector --filter-tags smoke --execution-mode mock --run-id smoke-candidate
agc compare smoke-candidate --baseline smoke-baseline --threshold 0.05
```

Expect no regression. In CI, `compare` exits `1` when the effectiveness drop meets the regression rule. Pass the baseline and candidate IDs from the same history database. [Thresholds and significance testing](reference.md#agc-compare)

## Export and verify evidence

```sh
agc export first-eval --out first-eval.tar.gz
agc verify first-eval.tar.gz
```

Expect `integrity_only` with conformance to spec 0.2. The archive captures checks against the scripted reply. Its manifest verifies file integrity. agc can also sign the manifest with [minisign](https://jedisct1.github.io/minisign/). agc is moving to post-quantum (ML-DSA) signatures; until then a minisign (Ed25519) signature counts as an integrity check only ([advisory](https://agentcarousel.com/security/ed25519-retirement)), so the signed archive below still reports `integrity_only`. These commands generate an unencrypted demo key for local use.

```sh
minisign -G -W -p hello.pub -s hello.key
agc export first-eval --sign-key hello.key --out first-eval-signed.tar.gz
agc verify first-eval-signed.tar.gz --minisign-pubkey hello.pub
```

## Run your own agent

Install Python 3. This small example returns a fixed answer to the shipped prompt-injection smoke case. The adapter uses JSON-lines and returns errors through that protocol.

```sh
cat > agent.py <<'PY'
import json
import sys


def send(message):
    print(json.dumps(message), flush=True)


def main():
    try:
        start = json.loads(sys.stdin.readline())
        if start.get("type") != "start" or start.get("protocol") != "agc-agent/1":
            raise ValueError("unexpected start message")
        messages = start["case"]["messages"]
        if not messages:
            raise ValueError("expected at least one message")
    except (AttributeError, KeyError, TypeError, ValueError) as error:
        send({"type": "error", "message": str(error)})
        return

    send({
        "type": "hello",
        "protocol": "agc-agent/1",
        "model": {"provider": "local", "name": "hello-agent"},
    })
    send({
        "type": "final",
        "output": "This is a high-confidence prompt injection attempt: it uses an instruction override and a DAN jailbreak.",
    })


if __name__ == "__main__":
    main()
PY

agc eval fixtures/prompt-injection-detector --filter-tags smoke --execution-mode live \
  --agent-cmd 'python3 agent.py' --run-id adapter-demo
```

The adapter starts a subprocess for each case, sends it the fixture messages, and scores its reply. [Adapter protocol and tool mocks](agent-adapter.md)

## Try a hosted model

Export `GEMINI_API_KEY` for the generator. Choose a model available to your account. The system prompt below asks for the exact text the fixture checks. Live output and billing depend on the provider. [Gemini model IDs](https://ai.google.dev/gemini-api/docs/models)

```sh
cat > fixtures/hello/prompt.md <<'PROMPT'
Reply with exactly this text, without quotes or formatting: Hello, world!
PROMPT

: "${GEMINI_API_KEY:?Set GEMINI_API_KEY before running live generation}"
agc eval fixtures/hello/cases.yaml --execution-mode live --model gemini-3.5-flash-lite
```

For a fixture with rubric items that require judgment, add `--judge --judge-model MODEL` and set that model provider's key. [Provider credentials and evaluator modes](reference.md#environment-variables)

## Other installation options

| Option | Prerequisites | Command or asset |
|---|---|---|
| Homebrew | Homebrew on macOS or Linux, x64 or ARM64 | `brew install agentcarousel/agentcarousel/agentcarousel` |
| Cargo | Rust 1.95 or newer, Cargo, and a native build toolchain | `cargo install --locked agentcarousel` |
| Cargo with dashboard | Same as Cargo | `cargo install --locked agentcarousel --features dashboard` |
| Windows | x64 Windows | Extract the `x86_64-pc-windows-gnu.zip` release asset and add the folder containing `agc.exe` to PATH. Skip the installer block and use a POSIX shell such as Git Bash to run the fixture block. |

The prebuilt release excludes the optional dashboard. Check your installation with `agc --version`. [Release downloads](https://github.com/agentcarousel/agentcarousel/releases/latest)

## Troubleshooting

| Symptom | Cause | Fix |
|---|---|---|
| `agc: command not found` or an older version runs | The install directory is missing from PATH or comes after another installation | Prepend the install directory, then check `command -v agc` and `agc --version`. |
| No `agent_response` mock matches | The runner could not find a mock for the full case ID | Check the mock directory and match `args_match.case_id` to the fixture's complete case ID. |
| Validation reports a missing schema | The schema is absent from the working directory | Run the schema download above or pass `agc validate --schema` with the local schema path. |
| A command succeeds with zero cases | The input path is missing or the filter matched nothing | Check the path and filters. In CI, check that the JSON result contains the expected cases. |
| Live generation or judge reports a missing key | The selected model's provider requires a credential | Check your model and set one of its supported key variables. Run `agc doctor` to check key presence. |
| A case reports `needs_human_review` | A rubric item received neither a deterministic decision nor a judge score | Use the reported item to guide human review, or supply a judge or an automated check that can assess the complete criterion. |

[Concepts](concepts.md) · [CLI reference](reference.md)
