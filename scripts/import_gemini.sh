#!/usr/bin/env bash
# scripts/import_gemini.sh — pull Gemini's independent tests; commit only if changed.
set -uo pipefail
cd "$(git rev-parse --show-toplevel)" || exit 1
git checkout gemini/work -- conformance/cases/8* conformance-c/cases/8* docs/specs/rows 'crates/*/tests/ind_*.rs' 2>/dev/null
if ! git diff --quiet -- conformance/cases/8* conformance-c/cases/8* docs/specs/rows 'crates/*/tests/ind_*.rs' 2>/dev/null; then
  git add conformance/cases/8* conformance-c/cases/8* docs/specs/rows 'crates/*/tests/ind_*.rs' 2>/dev/null
  git commit -m "chore: import independent tests from gemini/work" -q 2>/dev/null
  echo "import: changed (committed)"
else
  echo "import: no change"
fi
