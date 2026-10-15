#!/usr/bin/env bash
# scripts/gate_full.sh [Tn]  — full gate for a task.
set -uo pipefail
Tn="${1:?usage: gate_full.sh Tn}"
cd "$(git rev-parse --show-toplevel)" || exit 1
mkdir -p "reports/${Tn}"
out="reports/${Tn}/gates_full.txt"
: > "$out"
bad=0
step() { name=$1; shift; if "$@" >> "$out" 2>&1; then echo "OK   $name"; else echo "FAIL $name"; bad=1; fi; }

step "gate_fast" bash scripts/gate_fast.sh "$Tn"
step "test(10)"  env PROBARE_TEST_SCALE=10 cargo test --workspace

# determinism: run `probare check` twice on conformance 001-003 and diff
det="reports/${Tn}/determinism.txt"
: > "$det"
detbad=0
for c in 001_add_guarded 002_add_unguarded 003_abs_i8_min; do
  cargo run -q -p probare-cli -- check "conformance/cases/${c}/program.prb" > "${det}.a" 2>&1
  cargo run -q -p probare-cli -- check "conformance/cases/${c}/program.prb" > "${det}.b" 2>&1
  if diff -q "${det}.a" "${det}.b" >/dev/null 2>&1; then
    echo "determinism $c: identical" >> "$det"
  else
    echo "determinism $c: DIFFERS" >> "$det"; detbad=1
  fi
done
rm -f "${det}.a" "${det}.b"
if [ "$detbad" -eq 0 ]; then echo "OK   determinism"; else echo "FAIL determinism"; bad=1; fi

step "census"     bash scripts/test_census.sh --check

if [ -f scripts/mutation_gate.sh ]; then
  step "mutation" bash scripts/mutation_gate.sh "$Tn"
else
  echo "SKIP mutation_gate (no scripts/mutation_gate.sh)"
fi
exit $bad
