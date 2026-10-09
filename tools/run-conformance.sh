#!/usr/bin/env sh
# Runs every conformance case through `probare check` and compares outcomes.
# Soundness first: a case expecting `refuted` that comes back `proved` is fatal.
set -u
cd "$(dirname "$0")/.."
BIN="${PROBARE_BIN:-target/debug/probare}"
fail=0; fatal=0
for d in conformance/cases/*/; do
  expected=$(cat "$d/expected")
  out=$("$BIN" check "$d/program.prb" 2>/dev/null)
  code=$?
  case $code in 0) got=proved;; 10) got=refuted;; 11) got=unknown;; *) got=error;; esac
  if [ "$got" != "$expected" ]; then
    echo "MISMATCH $d expected=$expected got=$got"
    fail=1
    if [ "$got" = proved ]; then fatal=1; fi
  fi
done
[ "$fatal" -eq 1 ] && echo "FATAL: unsound result (proved where not expected)" >&2
exit $fail
