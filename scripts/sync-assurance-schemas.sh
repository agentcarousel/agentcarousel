#!/usr/bin/env bash
# Sync the vendored assurance-spec schemas from a local checkout of the spec repo.
#
#   scripts/sync-assurance-schemas.sh            # copy schemas and refresh SHA256SUMS
#   scripts/sync-assurance-schemas.sh --check    # exit 1 if the vendored copy differs
#
# SPEC_REPO defaults to an `assurance-spec` checkout beside this repo (or beside its
# worktrees directory). Local-only: CI checks the vendored files against the committed
# SHA256SUMS instead (cargo test).
set -euo pipefail
# Every spec version agc implements; each is vendored in its own directory.
VERSIONS=("0.1" "0.2")
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
if [[ -z "${SPEC_REPO:-}" ]]; then
  for candidate in "$ROOT/../assurance-spec" "$ROOT/../../assurance-spec"; do
    if [[ -d "$candidate/schemas/${VERSIONS[-1]}" ]]; then
      SPEC_REPO="$candidate"
      break
    fi
  done
fi
status=0
for VERSION in "${VERSIONS[@]}"; do
  SRC="${SPEC_REPO:-}/schemas/$VERSION"
  DST="$ROOT/crates/agentcarousel/schemas/assurance/$VERSION"

  if [[ ! -d "$SRC" ]]; then
    echo "error: spec schemas $VERSION not found (set SPEC_REPO to an assurance-spec checkout)" >&2
    exit 2
  fi

  if [[ "${1:-}" == "--check" ]]; then
    if diff -r --exclude=SHA256SUMS "$SRC" "$DST" >/dev/null 2>&1; then
      echo "vendored assurance schemas $VERSION match $SRC"
    else
      diff -r --exclude=SHA256SUMS "$SRC" "$DST" || true
      echo "error: vendored assurance schemas $VERSION differ from $SRC; run without --check" >&2
      status=1
    fi
    continue
  fi

  mkdir -p "$DST"
  cp "$SRC"/*.schema.json "$DST"/
  (cd "$DST" && shasum -a 256 -- *.schema.json > SHA256SUMS)
  echo "synced $(find "$DST" -name '*.schema.json' | wc -l | tr -d ' ') schemas into $DST"
done
exit $status
