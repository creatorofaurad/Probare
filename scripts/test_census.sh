#!/usr/bin/env bash
# scripts/test_census.sh [--check]  — per-crate + total test counts.
# Lane-aware: uses reports/test_census_baseline_${LANE}.txt (LANE defaults to H).
set -uo pipefail
LANE="${LANE:-H}"
cd "$(git rev-parse --show-toplevel)" || exit 1
total=0
census() {
  for d in crates/*/; do
    c=$(basename "$d")
    n=$(cargo test -p "$c" -- --list 2>/dev/null | grep -c ': test$')
    printf '%-20s %s\n' "$c" "$n"
    total=$((total + n))
  done
  echo "TOTAL $total"
}
if [ "${1:-}" = "--check" ]; then
  base="reports/test_census_baseline_${LANE}.txt"
  [ -f "$base" ] || { echo "census: NO BASELINE ($base)"; exit 1; }
  base_total=$(awk '/TOTAL/{print $2}' "$base")
  cur_total=$(cargo test --workspace -- --list 2>/dev/null | grep -c ': test$')
  if [ "$cur_total" -lt "$base_total" ]; then
    echo "census: RATCHET VIOLATION (was $base_total, now $cur_total)"; exit 1
  fi
  echo "census: OK ($cur_total >= $base_total, lane=$LANE)"
else
  census
fi
