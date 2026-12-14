# Share evidence from multiple runs

When you finish carouseling an agent, collect two or more exported 0.2 run archives. The 0.15.0 CLI implements proposed [RFC 0004](https://github.com/agentcarousel/assurance-spec/pull/10). The collection has its own version, 0.1.0. Each original archive stays byte-for-byte intact.

```bash
agc export --collection --evidence a.tar.gz --evidence b.tar.gz --out study.tar.gz
agc verify study.tar.gz
agc verify study.tar.gz --json
```

For a directory of archives, keep the output outside the input directory. The CLI includes every direct child ending in `.tar.gz`, rejects duplicate run IDs and nested collections, and refuses to overwrite an existing output.

```bash
agc export --collection --evidence-dir ./runs --plan plan.json \
  --reviews reviews.json --attach protocol.md --sign-key agc.key --out reviewed.tar.gz
agc verify reviewed.tar.gz --minisign-pubkey agc.pub
```

The last four inputs are optional. Check the original evidence, attachments and free text for sensitive data before sharing. The CLI copies the bytes as supplied. Each archive is limited to 10,000 entries and 512 MiB of expanded file data.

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

Start with `report.md`. Use `summary.json` for overall and per-group counts and `results.csv` for per-case comparisons. Executed counts archives. Completed excludes runs with a case error or timeout. Pass counts measure cases, so one run can contribute several passes. Different fixtures can have different scoring criteria.

Check `collection.json` for scope, limitations, run identifiers and digests, `reviews.json` for changes and `runs/` for originals. The run-set ID stays the same when only reviews change. Use the SHA-256 of `MANIFEST.json` to distinguish revisions.

Offline verification checks every member and regenerates the index and derived results. Require `data.conformance` to be `conformant` and inspect `data.collection` in JSON output. The outer public key checks only the collection manifest. Verify individual runs separately with their own keys. A matching minisign signature gives `valid_untrusted` and `integrity_only`. Verification cannot establish who performed a review, whether a judgment was correct or whether the supplied plan was complete.
