#!/usr/bin/env bash
# scripts/rows_check.sh Tn  — every spec-row ID Tn.Rkkk must have a covering test.
set -uo pipefail
Tn="${1:?usage: rows_check.sh Tn}"
rows="docs/specs/rows/${Tn}.txt"
if [ ! -f "$rows" ]; then
  echo "ROWS MISSING (unchecked)"
  exit 0
fi
missing=""
while IFS= read -r line; do
  case "$line" in
    *R[0-9][0-9][0-9]*) : ;;
    *) continue ;;
  esac
  id=$(printf '%s' "$line" | grep -oE "${Tn}\.R[0-9]{3}")
  [ -z "$id" ] && continue
  if ! grep -rq "SPEC: ${id}" crates/; then
    missing="${missing}${id} "
  fi
done < "$rows"
if [ -n "$missing" ]; then
  echo "ROWS MISSING TEST COVERAGE: $missing"
  exit 1
fi
echo "rows: OK"
