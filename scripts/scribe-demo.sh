#!/usr/bin/env bash
# Run the same public, synthetic controls locally and in GitHub Actions.
# Requires agc and jq on PATH. Only the disposable copy changes.
set -euo pipefail
umask 077
scenario=${1:-all}
case "$scenario" in
  passing|regression|repaired|all) ;;
  *) echo "Choose passing, regression, repaired or all." >&2; exit 2 ;;
esac

root=$(cd "$(dirname "$0")/.." && pwd)
work=$(mktemp -d)
reports="$work/reports"
mkdir "$reports"
echo "Reports in $reports"
if [[ -n ${GITHUB_OUTPUT:-} ]]; then
  echo "reports=$reports" >> "$GITHUB_OUTPUT"
fi
export AGENTCAROUSEL_WORKLOAD=synthetic
# Start with the published inputs even if a developer has already run the example.
source_dir="$root/examples/skills/scribe-quickstart"
project="$work/scribe-quickstart"
mkdir -p "$project/.agc/fixtures" "$project/.agc/mocks"
for input in SKILL.md prompt.md .agc/project.toml .agc/fixtures/cases.yaml .agc/mocks/responses.json; do
  cp "$source_dir/$input" "$project/$input"
done
cd "$project"
printf '[report]\nhistory_db = "history.db"\n' > agentcarousel.toml
answers=.agc/mocks/responses.json
cp "$answers" "$work/original.json"

summary="$reports/summary.md"
publish() {
  cat "$summary"
  if [[ -n ${GITHUB_STEP_SUMMARY:-} ]]; then
    cat "$summary" >> "$GITHUB_STEP_SUMMARY"
  fi
}
cat > "$summary" <<'MD'
## Scribe · synthetic offline checks

Six prepared replies per run. No model calls. Archive integrity and test results are checked separately.

| Scenario | Executions passed | Regressions | Evaluation | Archive | CLI exit |
| --- | --- | --- | --- | --- | --- |
MD
trap publish EXIT

replay() {
  local stage=$1 file="$reports/$1" code=0
  shift
  agc carousel --offline --suite fixtures --ci --json "$@" \
    --evidence "$file.tar.gz" --html "$file.html" > "$file.json" || code=$?
  if (( code > 1 )); then
    echo "Could not complete $stage (exit $code)." >> "$summary"
    exit "$code"
  fi
  test -s "$file.html"
  agc verify "$file.tar.gz" --json > "$file.verify.json"
  jq -er --arg stage "$stage" --argjson code "$code" --slurpfile check "$file.verify.json" '
    $check[0].data as $verified
    | .summary.reliability as $r
    | select(.run_id != null and .run_id == $verified.run_id and .exit == $code)
    | select($verified.conformance == "conformant" and
        $verified.evaluation == (if $code == 0 then "pass" else "fail" end))
    | select(.mode == "replay" and $r.source == "fixture" and $r.planned == 6 and $r.missing == 0)
    | select($r.passed != null and $r.passed == $verified.reliability.passed and
        $r.planned == $verified.reliability.planned)
    | ($r.passed * 1000 / $r.planned | round / 10) as $pct
    | "| \($stage) | \($r.passed)/\($r.planned) [\($pct)%] | \(.comparison.regressions // "Baseline") | \($verified.evaluation) | Verified | \($code) |"
  ' "$file.json" >> "$summary"
  # A refusal, unrelated failure or missing observation is never a successful control.
  if [[ $stage == regression ]]; then
    jq -e '.exit == 1 and .regression and .comparison.regressions == 1
      and (.cases["scribe-quickstart/unclear-name"] |
        .representative == "DRAFT | tramadol | 50 mg | bedtime" and
        .observations[0].diagnostics.failures == ["output_mismatch"] and
        .observations[0].diagnostics.expected_output == "REVIEW | transit room | 50 mg | bedtime")
      and (.summary.reliability | .passed == 5 and .failed == 1
        and [.tests[] | select(.failed > 0) | .name] == ["scribe-quickstart/unclear-name"])' "$file.json" >/dev/null
  else
    jq -e '.exit == 0 and .ok and .regression == false and .summary.reliability.passed == 6' "$file.json" >/dev/null
  fi
  if [[ $stage == passing ]]; then
    jq -e '.baseline_created == true' "$file.json" >/dev/null
  else
    jq -e --slurpfile base "$reports/passing.json" '
      .comparison.delta | .baseline_run_id == $base[0].run_id and .scope.full and .comparable_cases == 6
    ' "$file.json" >/dev/null
  fi
}

replay passing
if [[ $scenario == passing ]]; then exit 0; fi

# Change only the prepared answer. Keep the transcript and rule fixed.
sed 's/REVIEW | transit room/DRAFT | tramadol/' "$work/original.json" > "$answers"
replay regression --require-baseline
if [[ $scenario != regression ]]; then
  cp "$work/original.json" "$answers"
  replay repaired --require-baseline
fi
jq -r '.cases["scribe-quickstart/unclear-name"] |
  "\n### Detected substitution in `scribe-quickstart/unclear-name`\n",
  "- Expected `\(.observations[0].diagnostics.expected_output)`",
  "- Received `\(.representative)`"
' "$reports/regression.json" >> "$summary"
if [[ $scenario == regression ]]; then exit 1; fi
