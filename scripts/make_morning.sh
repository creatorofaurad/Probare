#!/usr/bin/env bash
# scripts/make_morning.sh — build reports/MORNING.md from STATE.md + report headlines.
set -uo pipefail
cd "$(git rev-parse --show-toplevel)" || exit 1
{
  echo "# MORNING $(date -Iseconds)"
  echo
  echo "## Task state"
  cat docs/progress/STATE.md 2>/dev/null
  echo
  echo "## BLOCKED / CUT / spec rows without tests"
  grep -nE 'BLOCKED|CUT' docs/progress/STATE.md 2>/dev/null || echo "(none)"
  echo
  echo "## Per-task report headlines"
  for R in reports/T*/REPORT_AUTO.md; do
    [ -f "$R" ] || continue
    echo "### ${R}"
    grep -m1 -E '^# REPORT_AUTO' "$R"
  done
} > reports/MORNING.md
echo "morning: reports/MORNING.md"
