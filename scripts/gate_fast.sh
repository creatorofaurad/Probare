#!/usr/bin/env bash
# scripts/gate_fast.sh [Tn]  — fast gate for a task.
set -uo pipefail
Tn="${1:?usage: gate_fast.sh Tn}"
cd "$(git rev-parse --show-toplevel)" || exit 1
mkdir -p "reports/${Tn}"
out="reports/${Tn}/gates_fast.txt"
num=${Tn#T}
if [ "$num" = "3" ]; then prev=main; else prev="task/T$((num - 1))"; fi
: > "$out"
bad=0
step() {
  name=$1; shift
  if "$@" >> "$out" 2>&1; then echo "OK   $name"; else echo "FAIL $name"; bad=1; fi
}
step "fmt"      cargo fmt --check
step "clippy"   cargo clippy --workspace --all-targets -- -D warnings
step "test(1)"  env PROBARE_TEST_SCALE=1 cargo test --workspace
step "guard"    bash scripts/guard.sh "$prev"
step "rows"     bash scripts/rows_check.sh "$Tn"
exit $bad
