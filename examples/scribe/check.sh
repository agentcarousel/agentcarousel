#!/bin/sh
# Run from the repository root with agc and python3 on PATH.
set -eu
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
export AGENTCAROUSEL_HISTORY_DB="$work/history.db"

agc validate examples/scribe/cases.yaml
agc eval examples/scribe --execution-mode live \
  --agent-cmd "python3 examples/scribe/adapter.py passing" --run-id scribe-pass
agc compare tag scribe-pass --name scribe-good

result=0
agc eval examples/scribe --execution-mode live \
  --agent-cmd "python3 examples/scribe/adapter.py ${1:-passing}" --run-id scribe-change || result=$?
case "$result" in
  0|1) ;; # Compare even if a case failed.
  *) exit "$result" ;;
esac
agc export scribe-change --out "$work/change.tar.gz"
agc verify "$work/change.tar.gz"
agc compare scribe-change --baseline scribe-good --threshold 0
exit "$result"
