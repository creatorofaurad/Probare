#!/usr/bin/env bash
# scripts/state.sh Tn STATUS "note" — update the row in docs/progress/STATE.md.
set -uo pipefail
Tn="${1:?usage: state.sh Tn STATUS note}"; st="${2:?}"; note="${3:-}"
f=docs/progress/STATE.md
[ -f "$f" ] || { echo "STATE.md missing"; exit 1; }
if grep -q "| $Tn " "$f"; then
  sed -i -E "s#^\| $Tn +\| [^|]+ \| ([^|]*) \|#| $Tn | $st | \1 |#" "$f"
else
  echo "| $Tn | $st | - | $note |" >> "$f"
fi
echo "state: $Tn -> $st"
