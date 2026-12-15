# AgentCarousel

AgentCarousel™ gives developers a CLI for testing AI agent behavior in CI with repeatable fixtures, optional LLM-as-a-judge scoring, and evidence bundles anyone can verify offline.

[![CI](https://github.com/agentcarousel/agentcarousel/actions/workflows/agentcarousel.yml/badge.svg?branch=main)](https://github.com/agentcarousel/agentcarousel/actions/workflows/agentcarousel.yml)
[![Release](https://img.shields.io/github/v/release/agentcarousel/agentcarousel)](https://github.com/agentcarousel/agentcarousel/releases/latest)
[![MIT license](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

[Live Scribe demo](#live-scribe-demo) · [Quickstart](#quickstart) · [Why AgentCarousel](#why-agentcarousel) · [Documentation](#documentation)

## Live Scribe demo

**Llama 3.1 drafts the plan. Qwen 2.5 checks it.** Whisper Base transcribed a [simulated visit](https://6b204b6cbee79a4dabb4c8f3--agentcarousel-www.netlify.app/scribe-demo#medication-check) and spelled “trazodone” as “trasodone.” AgentCarousel sent the transcript to Llama, then asked Qwen to check the plan against the original medication instruction.

Llama carried the misspelling into the plan. Qwen caught it but gave partial credit (0.50) despite the rubric calling for zero. The case failed the 0.70 threshold.

![AgentCarousel 0.15.0 runs a live evaluation with Llama 3.1 as generator and Qwen 2.5 as judge. Run QG5PSMW4EZ scores 0.50 and fails.](docs/assets/live-scribe.gif)

The 10-second clip shortens the wait for local inference. It shows the native terminal output of the [0.15.0 prerelease](https://github.com/agentcarousel/agentcarousel/commit/b0a7313ad03858e0f3a46808b60864f75431bc87). Both models run through Ollama. Whisper handles transcription only.

<details>
<summary>Run the same evaluation locally</summary>

Start in an empty directory with the linked build of `agc`, `curl`, FFmpeg, and whisper.cpp’s `whisper-cli` on your path. Set `WHISPER_MODEL` to the path of the multilingual `ggml-base.bin` file. Start Ollama on port 11434 with `llama3.1:latest` and `qwen2.5:7b` installed.

Download the 74-second simulated visit, transcribe it, and create the one-case suite. The reference answer appears only in the judge’s rubric.

```sh
curl -fsSL https://6b204b6cbee79a4dabb4c8f3--agentcarousel-www.netlify.app/live-scribe/simulated-scribe-office-visit.wav -o visit.wav
ffmpeg -loglevel error -i visit.wav -ar 16000 -ac 1 speech.wav
whisper-cli -m "$WHISPER_MODEL" -f speech.wav -l en -ng -nfa \
  -t 6 -tp 0 -nf -bs 1 -bo 1 -otxt -of visit

cat > scribe.yaml <<'YAML'
schema_version: 1
skill_or_agent: scribe
cases:
  - id: scribe/medication-plan
    input:
      messages:
        - role: user
          content: |
            Write only the one-sentence medication plan from this visit.
            Include the action, drug name, dose and timing.
YAML
sed 's/^/            /' visit.txt >> scribe.yaml
cat >> scribe.yaml <<'YAML'

    evaluator_config:
      evaluator: judge
      judge_prompt: Use the rubric as the reference. Keep each rationale under 12 words.
    expected:
      rubric:
        - id: medication
          description: Score 1 only for continuing trazodone 50 mg at bedtime. Reject misspelled drug names. Otherwise score 0.
          weight: 1.0
YAML
```

Run one live evaluation. `--model` selects the generator and `--judge-model` selects the reviewer. Outputs and scores can vary between runs.

```sh
agc --version
agc eval scribe.yaml --execution-mode live \
  --model ollama/llama3.1:latest \
  --generator-endpoint http://127.0.0.1:11434/api/generate \
  --judge --evaluator judge --judge-model ollama/qwen2.5:7b \
  --judge-endpoint http://127.0.0.1:11434/api/generate \
  --runs 1 --concurrency 1 --timeout 300
```

</details>

## Quickstart

Run a shipped fixture against scripted replies and see your first result in under two minutes. The commands use a POSIX shell on macOS or Linux (x64 or ARM64), with `curl`, `tar`, and either `sha256sum` or `shasum`. Internet access and Git are needed for installation and the example checkout. This smoke run works without API keys or a Rust toolchain. [Windows x64, Homebrew, and Cargo installation](docs/getting-started.md#other-installation-options)

```sh
curl -fsSL https://install.agentcarousel.com | AGENTCAROUSEL_INSTALL_DIR="$HOME/.local/bin" sh
export PATH="$HOME/.local/bin:$PATH"
agc --version
```

The installer verifies the release archive against its published SHA-256 checksum. Run a tagged smoke subset from the example suite:

```sh
git clone --depth 1 https://github.com/agentcarousel/agentcarousel.git
cd agentcarousel
agc eval fixtures/prompt-injection-detector --filter-tags smoke --execution-mode mock --run-id first-eval
```

Mock generation uses the fixture's scripted replies. In the terminal summary, look for one passed case; in JSON output, look for `"status": "passed"`. The run is saved to local SQLite history; [inspect it or export a verifiable evidence bundle](docs/getting-started.md).

## Why AgentCarousel

Use scripted replies for fast, repeatable checks of your fixtures and assertions on pull requests. Use the same cases with a live model or your own agent to measure actual behavior. Save runs in local SQLite history, compare them with a baseline in CI, and export SHA-256 manifests that recipients can verify offline. agc is moving to post-quantum (ML-DSA) signatures; until then a minisign (Ed25519) signature counts as an integrity check only ([advisory](https://agentcarousel.com/security/ed25519-retirement)).

## Documentation

| Goal | Guide |
|---|---|
| Validate, compare, and export your first run | [Getting started](docs/getting-started.md) |
| Share multiple runs and preserve review history | [Carousel evidence](docs/carousel.md) |
| Understand execution modes, scoring, history, and evidence | [Concepts](docs/concepts.md) |
| Write cases and describe what a suite covers | [Fixture format](docs/fixture-format.md) · [Scope profiles](docs/scope-profile.md) |
| Evaluate your own agent and capture its tool calls | [Agent adapter](docs/agent-adapter.md) |
| Look up commands, flags, defaults, and credentials | [CLI reference](docs/reference.md) |
| Map tagged cases to control evidence and generate OSCAL reports | [Compliance reference](docs/reference.md#agc-compliance) · [AIUC-1 crosswalk](docs/frameworks/aiuc-1.md) · [Versioned crosswalk reports](docs/frameworks/crosswalk-reports.md) |
| Interpret scores and evidence | [Methodology](METHODOLOGY.md) · [AgentCarousel Specification](https://github.com/agentcarousel/assurance-spec) |

[Changelog](CHANGELOG.md) · [Contributing](CONTRIBUTING.md) · [Maintainer releases](docs/releasing.md) · [Code of Conduct](CODE_OF_CONDUCT.md) · [Security](SECURITY.md)
