#!/usr/bin/env bash
# scripts/make_report.sh Tn — write reports/Tn/REPORT_AUTO.md from raw artifacts.
set -uo pipefail
Tn="${1:?usage: make_report.sh Tn}"
cd "$(git rev-parse --show-toplevel)" || exit 1
mkdir -p "reports/${Tn}"
R="reports/${Tn}/REPORT_AUTO.md"
{
  echo "# REPORT_AUTO $Tn (generated, no prose added)"
  echo
  echo "## git log (branch)"
  git log --oneline main..HEAD | head -n 40
  echo
  echo "## diff --stat vs main"
  git diff --stat main...HEAD | tail -n 60
  echo
  echo "## test counts"
  bash scripts/test_census.sh 2>/dev/null | tail -n 20
  echo
  echo "## rows_check"
  bash scripts/rows_check.sh "$Tn" 2>&1
  echo
  echo "## gates_full tail"
  [ -f "reports/${Tn}/gates_full.txt" ] && tail -n 15 "reports/${Tn}/gates_full.txt"
  echo
  echo "## dependency changes (Cargo.toml diffs)"
  git diff main...HEAD -- '**/Cargo.toml' Cargo.toml | head -n 80
  echo
  echo "## forbidden constructs"
  git diff main...HEAD -- '*.rs' | grep -E '^\+.*(todo!\(|unimplemented!\(|#\[ignore\]|#\[allow\(|unwrap\(\)|expect\()' | head -n 40
  echo
  echo "## NOTES.md"
  cat "reports/${Tn}/NOTES.md" 2>/dev/null || echo "(no NOTES.md)"
} > "$R"
echo "report: $R"
