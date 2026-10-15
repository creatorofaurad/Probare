#!/usr/bin/env bash
# scripts/mutation_gate.sh [Tn] — run every registered mutant against its
# designated killer suite (canary filter or crate tests), fail on any survivor
# (unless reviewed equivalent). Build-once; a killed mutant is recorded by ID.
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

# 2. Baseline: PROBARE_MUTANT unset must be green.
PROBARE_CANARY_JSON="$tmp/base.json" "$canary_bin" test_canary_suite_all_cases --nocapture >/dev/null 2>&1
[ $? -eq 0 ] || { echo "FAIL: canary baseline broken"; exit 1; }
"$call_bin" --nocapture >/dev/null 2>&1
[ $? -eq 0 ] || { echo "FAIL: call_substitution baseline broken"; exit 1; }
PROBARE_MUTANT="M01,M02,M03" "$call_bin" --nocapture >/dev/null 2>&1
[ $? -ne 0 ] || { echo "FAIL: M01+M02+M03 combined did not flip the colliding-name family"; exit 1; }

# 3. Equivalents.
eq_ids=$(grep -oE '"[A-Z][0-9]+"' tests/mutation/equivalents.toml 2>/dev/null | tr -d '"' | sort)
# Call-class mutants (killer conformance 004/005/006) also run call_substitution.
call_ids=$(awk '/id: "M/{gsub(/[",]/,"",$2); id=$2} /conformance:00[456]/{print id}' \
  crates/probare-core/src/mutation.rs | sort -u)

run_canary() { # $1=id $2=filter(optional)
  local id="$1" f="${2:-}" out="$tmp/${id}.json"
  if [ -n "$f" ]; then
    PROBARE_MUTANT="$id" PROBARE_CANARY_FILTER="$f" PROBARE_CANARY_JSON="$out" \
      "$canary_bin" test_canary_suite_all_cases --nocapture >/dev/null 2>&1
  else
    PROBARE_MUTANT="$id" PROBARE_CANARY_JSON="$out" \
      "$canary_bin" test_canary_suite_all_cases --nocapture >/dev/null 2>&1
  fi
}

run_crate_tests() { # $1=id $2=crate
  PROBARE_MUTANT="$1" cargo test -p "$2" --features mutation --lib >/dev/null 2>&1
}

killed=0; survived=0; fp=0
while read -r id suite; do
  [ -n "$id" ] || continue
  if echo "$eq_ids" | grep -qx "$id"; then
    echo "$id | equivalent | EXEMPT" >> "$table"; continue
  fi
  rc=1
  case "$suite" in
    conformance:[0-9]*)
      run_canary "$id" "${suite#conformance:}"; rc=$?
      [ $rc -eq 0 ] && { run_canary "$id"; rc=$?; }
      ;;
    tests:*)
      run_crate_tests "$id" "${suite#tests:}"; rc=$?
      [ $rc -eq 0 ] && { run_canary "$id"; rc=$?; }
      ;;
    *) run_canary "$id"; rc=$? ;;
  esac
  call_rc=0
  if echo "$call_ids" | grep -qx "$id"; then
    PROBARE_MUTANT="$id" "$call_bin" --nocapture >/dev/null 2>&1; call_rc=$?
  fi
  if [ $rc -ne 0 ] || [ $call_rc -ne 0 ]; then
    if [ -f "$tmp/${id}.json" ] && grep -qE '"expected": "[^"]*refuted[^"]*", "actual": "[^"]*proved' "$tmp/${id}.json"; then
      echo "$id | FALSE_PROVED" >> "$table"; fp=$((fp+1))
    else
      echo "$id | MISMATCH" >> "$table"
    fi
    killed=$((killed+1))
  else
    echo "$id | SURVIVED" >> "$table"; survived=$((survived+1))
  fi
done < <(awk '/^        id: "/{gsub(/[",]/,"",$2); id=$2} /^        killer_suite: "/{gsub(/[",]/,"",$2); print id, $2}' \
  crates/probare-core/src/mutation.rs)

echo "killed=$killed (FALSE_PROVED=$fp) survived=$survived exempt=$(echo "$eq_ids" | grep -c .)"
cat "$table"
[ "$survived" -eq 0 ]
