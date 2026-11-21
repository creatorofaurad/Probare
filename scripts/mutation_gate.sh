#!/usr/bin/env bash
# scripts/mutation_gate.sh [Tn] — run every registered mutant against its
# designated killer suite (canary filter, targeted integration test, or crate tests),
# fail on any survivor (unless reviewed equivalent). Build-once; lane-aware.
set -uo pipefail
LANE="${LANE:-H}"
cd "$(git rev-parse --show-toplevel)" || exit 1
Tn="${1:-T3}"
R="reports/${Tn}"
mkdir -p "$R"
table="$R/mutation_kill_table.txt"
: > "$table"

REG_FILES="crates/probare-core/src/mutation.rs crates/probare-core/src/mutation_g.rs"

build() {
  cargo test -p probare-cli --features mutation --test "$1" --no-run \
    --message-format=json 2>/dev/null \
    | grep -oE '"executable":"[^"]*'"$1"'[^"]*"' | head -1 \
    | sed -E 's/"executable":"([^"]*)"/\1/'
}
canary_bin=$(build canary_suite)
call_bin=$(build call_substitution_tests)
ev_bin=$(build ind_t13_evidence_oracle)
as_bin=$(build g_t10_assumptions)
[ -n "$canary_bin" ] || { echo "FAIL: canary_suite mutation build"; exit 1; }
[ -n "$call_bin" ] || { echo "FAIL: call_substitution mutation build"; exit 1; }

tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT

# Baseline checks
PROBARE_CANARY_FILTER="001" PROBARE_CANARY_JSON="$tmp/base.json" "$canary_bin" test_canary_suite_all_cases --nocapture >/dev/null 2>&1
[ $? -eq 0 ] || { echo "FAIL: canary baseline broken"; exit 1; }
"$call_bin" --nocapture >/dev/null 2>&1
[ $? -eq 0 ] || { echo "FAIL: call_substitution baseline broken"; exit 1; }
PROBARE_MUTANT="M01,M02,M03" "$call_bin" --nocapture >/dev/null 2>&1
[ $? -ne 0 ] || { echo "FAIL: M01+M02+M03 combined did not flip the colliding-name family"; exit 1; }

eq_file="tests/mutation/equivalents_${LANE}.toml"
ratchet_file="tests/mutation/killed_baseline_${LANE}.toml"
[ -f "$eq_file" ] || { echo "FAIL: missing $eq_file"; exit 1; }
[ -f "$ratchet_file" ] || { echo "FAIL: missing $ratchet_file"; exit 1; }
eq_ids=$(grep -oE '"[A-Z][0-9]+"' "$eq_file" 2>/dev/null | tr -d '"' | sort)
call_ids=$(awk '/id: "M/{gsub(/[",]/,"",$2); id=$2} /conformance:00[456]/{print id}' \
  $REG_FILES | sort -u)

run_canary() {
  local id="$1" f="${2:-}" out="$tmp/${id}.json"
  if [ -n "$f" ]; then
    PROBARE_MUTANT="$id" PROBARE_CANARY_FILTER="$f" PROBARE_CANARY_JSON="$out" \
      "$canary_bin" test_canary_suite_all_cases --nocapture >/dev/null 2>&1
  else
    PROBARE_MUTANT="$id" PROBARE_CANARY_JSON="$out" \
      "$canary_bin" test_canary_suite_all_cases --nocapture >/dev/null 2>&1
  fi
}

run_crate_tests() {
  local id="$1" pkg="$2"
  case "$pkg" in
    probare-*) ;;
    *) pkg="probare-$pkg" ;;
  esac
  if [ "$pkg" = "probare-cli" ]; then
    if [ -n "$ev_bin" ]; then
      PROBARE_MUTANT="$id" "$ev_bin" --nocapture >/dev/null 2>&1 || return 1
    fi
    if [ -n "$as_bin" ]; then
      PROBARE_MUTANT="$id" "$as_bin" --nocapture >/dev/null 2>&1 || return 1
    fi
  fi
  PROBARE_MUTANT="$id" cargo test -p "$pkg" --features mutation >/dev/null 2>&1
}

killed=0; survived=0; fp=0
while read -r id suite; do
  [ -n "$id" ] || continue
  if echo "$eq_ids" | grep -qx "$id"; then
    echo "$id | equivalent | EXEMPT" >> "$table"; continue
  fi
  call_rc=0
  if echo "$call_ids" | grep -qx "$id"; then
    PROBARE_MUTANT="$id" "$call_bin" --nocapture >/dev/null 2>&1; call_rc=$?
  fi
  rc=1
  if [ $call_rc -ne 0 ]; then
    rc=1
  else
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
  $REG_FILES)

killed_ids=$(grep -E '^[A-Z][0-9]+ \| (MISMATCH|FALSE_PROVED)' "$table" | awk '{print $1}')
ratchet_ids=$(grep -oE '"[A-Z][0-9]+"' "$ratchet_file" 2>/dev/null | tr -d '"' | sort)
ratchet_bad=0
for id in $ratchet_ids; do
  if ! echo "$killed_ids" | grep -qx "$id"; then
    echo "RATCHET VIOLATION: $id previously killed but not killed now" >> "$table"
    ratchet_bad=1
  fi
done

echo "killed=$killed (FALSE_PROVED=$fp) survived=$survived exempt=$(echo "$eq_ids" | grep -c .) lane=$LANE"
cat "$table"
[ "$survived" -eq 0 ] && [ "$ratchet_bad" -eq 0 ]
