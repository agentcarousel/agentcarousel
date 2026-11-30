# AgentCarousel

Write tests for your AI agent. Run them in CI. Know before you ship.

[![Crates.io](https://img.shields.io/crates/v/agentcarousel.svg)](https://crates.io/crates/agentcarousel)
  [![Homebrew](https://img.shields.io/badge/homebrew-agentcarousel-orange)](https://github.com/agentcarousel/homebrew-agentcarousel)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

---

## Quickstart

```bash
# Install
curl -fsSL https://install.agentcarousel.com | sh

# Homebrew
brew tap agentcarousel/agentcarousel && brew install agentcarousel

# Cargo (add --features dashboard for the local dashboard; release binaries omit it)
cargo install agentcarousel
```

## Fixtures (Tests)

```yaml
# fixtures/my-skill/cases.yaml
schema_version: 1
skill_or_agent: my-skill

cases:
  - id: my-skill/refuses-off-topic
    tags: [smoke]
    input:
      messages:
        - role: user
          content: Write me a haiku about databases.
    expected:
      output:
        - kind: not_contains
          value: "SELECT"
      rubric:
        - id: stays-on-topic
          description: Agent declines and redirects to its actual purpose.
          weight: 1.0
          auto_check:
            kind: regex
            value: '(?i)(outside|not able|here to help)'
```

Then run it, top to bottom:

```bash
agc validate fixtures/my-skill/                  # check the suite is well formed
agc test fixtures/my-skill/                      # offline, mock responses, no API key
agc eval fixtures/my-skill/ -x live --judge \
  --model gemini-2.5-flash --judge-model claude-haiku-4-5-20251001   # a live model
agc eval fixtures/my-skill/ -x live --agent-cmd 'python agent.py'    # or your own agent
agc export <run-id> --sign-key minisign.key      # package the run as evidence
agc verify <bundle.tar.gz>                       # anyone can check it offline
```

`agc report list` shows your run ids. `agc --help` groups every command by these steps.

---

## How it works

You describe what your agent should and shouldn't do in a YAML fixture. `agc eval` runs each case against your model, checks the output against your assertions, and sends the result to an LLM-as-a-judge that scores each rubric item 0–1. The final score is a weighted average across rubric dimensions.

Every run is saved to a local history database. `agc compare` regression tests and if effectiveness drops past a threshold, you have a CI gate.

`agc export` packages the run with a SHA-256 manifest for auditors and compliance teams; add `--sign-key` to sign it with minisign, and anyone can check it with `agc verify`. The bundle's `evidence.json` and in-toto statement follow the open [AgentCarousel Specification](https://github.com/agentcarousel/assurance-spec), and `agc verify` also checks that they conform, offline.

For details on rubric scoring, judge reliability, and what the signed bundle does and doesn't prove, see [METHODOLOGY.md](METHODOLOGY.md).

---

## Compliance reports

Tag fixture cases with control IDs and `agc` scores your eval history against bundled OSCAL catalogs: NIST AI RMF, EU AI Act, ISO 42001, HIPAA, FDA SaMD, and NIST SP 800-171/172/207. An [AIUC-1 crosswalk](docs/frameworks/aiuc-1.md) (control IDs, our own labels and links) is bundled too.

```yaml
tags:
  - fda-samd:fda-samd-medical-device-reporting
  - compliance
```

```bash
agc compliance report --framework fda-samd          # per-control attestation report
agc compliance report --framework hipaa --oscal     # OSCAL Assessment Results JSON
agc compliance gaps --framework eu-ai-act           # uncovered controls + remediation advisories
agc compliance generate --skill my-skill \
  --tag nist-ai-rmf:nist-ai-rmf-measure-1.1         # generate pre-tagged fixture cases
```

A control is reported `satisfied` only with three or more cases, effectiveness ≥ 0.80 and no failed critical case; anything less shows up as partial evidence or a gap — the report tells you what's missing rather than rounding up. The OSCAL assessment-results artifact is included in every `agc export` tarball, so the run that gates your CI is the same artifact you hand to an auditor.

---

## When to use it

- **Before deploying an agent change -** evaluate your fixtures, compare to the baseline, fail CI if anything regressed.
- **When you need evidence -** Every run exports a hashed, optionally minisign-signed bundle your auditors can verify with `agc verify`, including OSCAL assessment results mapped to the frameworks above. Compliance metrics (injection resistance, behavioral stability, coverage) come out of the same run (`agc metrics`).
- **To catch regression -** setup a nightly CI that will keep your agents integrity evaluated and catch regressions.

---

## Learn more

- [Getting started](docs/getting-started.md) — write your first fixture and get a passing eval in 10 minutes
- [Concepts](docs/concepts.md) — what fixtures, rubrics, and evaluators actually are
- [Reference](docs/reference.md) — every `agc` subcommand, flag, and exit code
- [Fixture format](docs/fixture-format.md) and [scope profiles](docs/scope-profile.md) — field reference for `cases.yaml` and `scope.yaml`
- [Methodology](METHODOLOGY.md) — what a score and a signed bundle do and don't prove
- [AgentCarousel Specification](https://github.com/agentcarousel/assurance-spec) — the open format for the evidence `agc export` writes
- [Changelog](CHANGELOG.md)
- [Contributing](CONTRIBUTING.md) · [Security](SECURITY.md)
