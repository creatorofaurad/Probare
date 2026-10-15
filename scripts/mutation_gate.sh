#!/usr/bin/env bash
# scripts/mutation_gate.sh [Tn] — run every registered mutant against the canary
# corpus (build-once) and fail on any survivor (unless reviewed equivalent).
set -uo pipefail
cd "$(git rev-parse --show-toplevel)" || exit 1
Tn="${1:-T3}"
R="reports/${Tn}"
mkdir -p "$R"
table="$R/mutation_kill_table.txt"
: > "$table"

# 1. Build ONCE (mutation feature): canary suite + call_substitution tests.
build() {
  cargo test -p probare-cli --features mutation --test "$1" --no-run \
    --message-format=json 2>/dev/null \
    | grep -oE '"executable":"[^"]*'"$1"'[^"]*"' | head -1 \
    | sed -E 's/"executable":"([^"]*)"/\1/'
}
canary_bin=$(build canary_suite)
call_bin=$(build call_substitution_tests)
[ -n "$canary_bin" ] || { echo "FAIL: canary_suite mutation build"; exit 1; }
[ -n "$call_bin" ] || { echo "FAIL: call_substitution mutation build"; exit 1; }

tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT

# 2. Baseline: PROBARE_MUTANT unset must be green for both binaries.
PROBARE_CANARY_JSON="$tmp/base.json" "$canary_bin" test_canary_suite_all_cases --nocapture >/dev/null 2>&1
[ $? -eq 0 ] || { echo "FAIL: canary baseline broken"; exit 1; }
"$call_bin" --nocapture >/dev/null 2>&1
[ $? -eq 0 ] || { echo "FAIL: call_substitution baseline broken"; exit 1; }

# Sensitivity (spec 4): M01+M02+M03 enabled together must flip the colliding-name
# family, so call_substitution_tests must FAIL under the combined mutant set.
PROBARE_MUTANT="M01,M02,M03" "$call_bin" --nocapture >/dev/null 2>&1
[ $? -ne 0 ] || { echo "FAIL: M01+M02+M03 combined did not flip the colliding-name family"; exit 1; }

# 3. Equivalents (reviewed in docs/mutation_equivalents.md).
eq_ids=$(grep -oE '"[A-Z][0-9]+"' tests/mutation/equivalents.toml 2>/dev/null | tr -d '"' | sort)
# Call-class mutants (killer conformance 004/005/006) also run call_substitution.
call_ids=$(awk '/id: "M/{gsub(/[",]/,"",$2); id=$2} /conformance:00[456]/{print id}' \
  crates/probare-core/src/mutation.rs | sort -u)

mutants=$(grep -oE 'id: "M[0-9]+"' crates/probare-core/src/mutation.rs | grep -oE 'M[0-9]+')

killed=0; survived=0; fp=0
for m in $mutants; do
  if echo "$eq_ids" | grep -qx "$m"; then
    echo "$m | equivalent | EXEMPT" >> "$table"; continue
  fi
  out="$tmp/$m.json"
  PROBARE_MUTANT="$m" PROBARE_CANARY_JSON="$out" "$canary_bin" test_canary_suite_all_cases --nocapture >/dev/null 2>&1
  rc=$?
  call_rc=0
  if echo "$call_ids" | grep -qx "$m"; then
    PROBARE_MUTANT="$m" "$call_bin" --nocapture >/dev/null 2>&1
    call_rc=$?
  fi
  if [ $rc -ne 0 ] || [ $call_rc -ne 0 ]; then
    if grep -qE '"expected": "[^"]*refuted[^"]*", "actual": "[^"]*proved' "$out"; then
      cls="FALSE_PROVED"; fp=$((fp+1))
    else
      cls="MISMATCH"
    fi
    echo "$m | $cls" >> "$table"; killed=$((killed+1))
  else
    echo "$m | SURVIVED" >> "$table"; survived=$((survived+1))
  fi
done

echo "killed=$killed (FALSE_PROVED=$fp) survived=$survived exempt=$(echo "$eq_ids" | grep -c .)"
cat "$table"
[ "$survived" -eq 0 ]
