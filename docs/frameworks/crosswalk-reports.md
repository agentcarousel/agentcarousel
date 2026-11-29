# Versioned crosswalk reports

Generate Markdown, CSV and OSCAL from the signed clinical scribe sample. Set the two input
paths to the original W3RT8KQ6ZD archive and AgentCarousel's published minisign public key.

```sh
agc compliance report --baseline docs/frameworks/clinical-scribe-crosswalk.json \
  --evidence "$sample" --minisign-pubkey "$publisher_key" --out ./clinical-scribe-reports
```

For a signed replacement, run the same selection through `agc export`. Unlock the
publisher's signing key through minisign's interactive prompt.

```sh
replacement=./clinical-scribe-crosswalk-replacement.tar.gz
agc export --baseline docs/frameworks/clinical-scribe-crosswalk.json \
  --evidence "$sample" --minisign-pubkey "$publisher_key" --sign-key "$signing_key" --out "$replacement"
agc verify "$replacement" --minisign-pubkey "$publisher_key"
```

The replacement is a derived report bundle with its own identity. Keep the original
signed source archive accessible to reviewers. The export records its manifest and run
hashes, the mapping version and digest, and the five superseded ISO and EU findings.
The source run remains the evidence anchor. The replacement's signature authenticates
the new reports and their scope.

Each framework has a Markdown report, CSV matrix and linked OSCAL Assessment Results,
Assessment Plan, fixture assessment boundary and catalog. `case-evidence.json` is the
shared case index. The OSCAL findings target the local evidence-collection statements.
Clause determinations remain open. For a clause scoped to an attempt success rate,
an optional `attempt_success_threshold` carries the minimum rate from 0 to 1, the
declaration time `recorded_at`, and the evidence reference `source`. Reports compare
outcomes per run and model when the declaration predates the run. The reviewer
checks the referenced declaration and the metric's suitability.
The clinical scribe reports capture the recorded
outcomes and document the missing threshold evidence for EU Article 9(8).

To define a baseline, record the version, applicability basis, publisher edition,
citation, mapping reviewer, supported portion of each clause, and evidence still
needed. An exclusion requires a rationale. An applicable clause with no mapping or
no records remains visible. Set fixture tags to `objective:<id>` for new suites.
The clinical scribe baseline matches legacy evidence by the signed suite digest and,
where needed, reviewed case IDs. It flags ambiguous historical tags for review.
Repeat `--evidence` for an explicit multi-run assessment. Each archive must verify
against the supplied key. For local history, omit the evidence flags and use
`--run-id` on the report command or the positional run ID on export. With no ID,
the baseline uses the latest local run.

Run the acceptance test against the original sample:

```sh
python3 scripts/check-clinical-scribe-crosswalk.py target/debug/agc "$sample" "$publisher_key"
```

Pass `--oscal-schemas` with the [NIST OSCAL 1.1.2 release schemas](https://github.com/usnistgov/OSCAL/releases/tag/v1.1.2)
and install `check-jsonschema` to validate every OSCAL artifact in the same acceptance test.

## Signed mock worked examples

Use the mock runner when the fixture includes scripted replies. A mock archive
records the fixture checks AgentCarousel performed against those replies. Its
manifest signature authenticates the archive and its signer key. Read the
execution mode and limitations in `evidence.json` to interpret the results.

From a workspace with a suite and matching files under `mocks/`, use an
isolated history database. Set `suite` to the fixture YAML, `run_id` to a new
run identifier, `out` to the output archive, and `signing_key` and
`publisher_key` to the signing key and its corresponding public key.

```sh
run_dir=$(mktemp -d)
export AGENTCAROUSEL_HISTORY_DB="$run_dir/history.db"
agc --json eval "$suite" --execution-mode mock --evaluator rules --run-id "$run_id"
agc export "$run_id" --include-prompt --sign-key "$signing_key" --out "$out"
agc verify "$out" --minisign-pubkey "$publisher_key"
```

Review the run before exporting. A rules-only run can record cases as failed
when their rubrics require a judge or manual review. Review the recorded
assertions and rationales for each case. For a newer fixture edition, give the
export its own run ID and retain the earlier signed archive alongside the
findings it originally supported. When using a dedicated sample key, identify
its scope and distribute the verification key through a trusted channel.
