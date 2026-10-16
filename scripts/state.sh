#!/usr/bin/env bash
# scripts/state.sh Tn STATUS "note" — update the row in docs/progress/STATE_<LANE>.md.
# Lane-aware: LANE defaults to H.
set -uo pipefail
LANE="${LANE:-H}"
Tn="${1:?usage: state.sh Tn STATUS note}"; st="${2:?}"; note="${3:-}"
f="docs/progress/STATE_${LANE}.md"
[ -f "$f" ] || { echo "$f missing"; exit 1; }
if grep -q "| $Tn " "$f"; then
  sed -i -E "s#^\| $Tn +\| [^|]+ \| ([^|]*) \|#| $Tn | $st | \1 |#" "$f"
else
  echo "| $Tn | $st | - | $note |" >> "$f"
fi
echo "state: $Tn -> $st"
