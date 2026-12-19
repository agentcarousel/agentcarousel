# Share evidence from multiple runs

A run has one ID and can include many attempts. For example, `agc eval --runs 5` tries each case five times in one run. A carousel archive combines separate runs, preserves their original evidence and includes an offline HTML report.

To share two specific runs, use the [original and candidate IDs](getting-started.md#compare-versions) from your comparison. Run these commands from the project root.

```sh
agc export original --out original.tar.gz
agc export candidate --out candidate.tar.gz
agc export --evidence original.tar.gz --evidence candidate.tar.gz --out comparison.tar.gz
agc verify comparison.tar.gz
```

To include the five most recent runs in history, check the IDs with `agc report list --limit 5` first.

```bash
agc export --last 5 --out evidence.tar.gz
agc verify evidence.tar.gz
```

Without `--out`, `--last N` still writes separate files. With one selected run (`--last 1`), the output is a single-run bundle. For a carousel, supply at least two runs. To combine existing archives instead, use a directory or repeat `--evidence FILE`. Each 0.2 archive stays byte-for-byte intact under [proposed RFC 0004](https://github.com/agentcarousel/assurance-spec/pull/10).

```bash
agc export --evidence-dir ./runs --out evidence.tar.gz
agc verify evidence.tar.gz
```

For a directory of archives, keep the output outside the input directory. The CLI includes every direct child ending in `.tar.gz`, rejects duplicate run IDs and nested carousels, and refuses to overwrite an existing output.

```bash
agc export --evidence-dir ./runs --plan plan.json \
  --reviews reviews.json --attach protocol.md --sign-key agc.key --out reviewed.tar.gz
agc verify reviewed.tar.gz --minisign-pubkey agc.pub
```

Plans, decisions, supplementary files and signing are optional. Signing applies to the outer manifest. Check the original evidence, attachments and free text for sensitive data before sharing. The CLI copies the bytes as supplied. Each archive is limited to 10,000 entries and 512 MiB of expanded file data.

## Describe the plan

Use the execution IDs from each run's `evidence.json`. When groups are present, assign every run exactly once. A group can have no executions. Omitting the plan leaves the planned and unexecuted counts unknown. Group names describe intended settings. Consult the indexed subject for the observed configuration.

```json
{
  "scope": "Three attempts on one fixture",
  "limitations": [{"code": "single_fixture", "detail": "No other fixtures were evaluated."}],
  "groups": [{"id": "baseline", "planned": 3, "run_ids": ["run-a", "run-b"]}]
}
```

## Preserve review history

Use the case ID from the corresponding run. Decisions apply in order. Each original status must match the current outcome before that decision. Only passed, failed, flaky and needs_human_review can change. Errors, timeouts and untested cases remain visible.

```json
{
  "decisions": [{
    "run_id": "run-b", "case_id": "demo/tone",
    "original": "needs_human_review", "revised": "passed",
    "method": "manual", "rationale": "The reply uses the required greeting.",
    "provenance": ["protocol.md section 2"]
  }]
}
```

## Read the evidence

Start with `report.html`. Use `evidence/carousel.json` for overall and per-group counts and `evidence/results.csv` for per-case comparisons. Executed counts archives. Completed excludes runs with a case error or timeout. Pass counts measure cases, so one run can contribute several passes. Different fixtures can have different scoring criteria.

The index also contains scope, limitations, run identifiers, digests and review history. Find the originals in `evidence/runs/`. The run-set ID stays the same when only reviews change. Use the SHA-256 of `MANIFEST.json` to distinguish revisions.

Offline verification checks every member and regenerates the index and derived results. Require `data.conformance` to be `conformant` and inspect `data.carousel` in JSON output. The outer public key checks only the carousel manifest. Verify individual runs separately with their own keys. A matching minisign signature gives `valid_untrusted` and `integrity_only`. Verification cannot establish who performed a review, whether a judgment was correct or whether the supplied plan was complete.

## Automatic archives

Run `agc carousel` in the initialized project to evaluate the reviewed cases and verify the resulting archive. Each completed run has a `.agc/evidence/<run-id>/run.tar.gz`. A compatible baseline also produces `comparison.tar.gz` with an offline report. Verify either with `agc verify PATH`. Automatic archives are unsigned. Integrity checks alone do not establish the author's identity. Use the explicit signing procedure above when distributing evidence. Inspect contents for sensitive information first.
