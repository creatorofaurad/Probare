#!/usr/bin/env bash
# scripts/make_morning.sh — build reports/MORNING.md from STATE_<LANE>.md + report headlines.
# Lane-aware: LANE defaults to H.
set -uo pipefail
LANE="${LANE:-H}"
cd "$(git rev-parse --show-toplevel)" || exit 1
sf="docs/progress/STATE_${LANE}.md"
{
  echo "# MORNING $(date -Iseconds) (lane $LANE)"
  echo
  echo "## Task state"
  cat "$sf" 2>/dev/null
  echo
  echo "## BLOCKED / CUT / spec rows without tests"
  grep -nE 'BLOCKED|CUT' "$sf" 2>/dev/null || echo "(none)"
  echo
  echo "## Per-task report headlines"
  for R in reports/T*/REPORT_AUTO.md; do
    [ -f "$R" ] || continue
    echo "### ${R}"
    grep -m1 -E '^# REPORT_AUTO' "$R"
  done
} > reports/MORNING.md
echo "morning: reports/MORNING.md (lane $LANE)"
