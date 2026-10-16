#!/usr/bin/env bash
# scripts/guard.sh <base-branch>   (default: main)
set -uo pipefail
base=${1:-main}
pbase="$base"
if git rev-parse -q --verify refs/tags/protected-approved >/dev/null 2>&1; then pbase=protected-approved; fi
bad=0
for p in crates/probare-driver/src/manifest.rs docs/SOLVERS.md; do
  if ! git diff --quiet "$pbase"...HEAD -- "$p"; then echo "PROTECTED FILE CHANGED: $p"; bad=1; fi
done
if git diff --name-status "$base"...HEAD -- 'conformance/cases/00*' 'conformance/cases/01[01]*' | grep -E '^(M|D|R)'; then
  echo "ORIGINAL CONFORMANCE CASES MODIFIED"; bad=1
fi
removed=$(git diff "$base"...HEAD -- '*.rs' | grep -E '^-[[:space:]]*(#\[test\]|fn test_)' || true)
if [ -n "$removed" ] && [ -f docs/progress/TEST_RENAMES.txt ]; then
  while IFS='|' read -r old _new _reason; do
    [ -n "$old" ] || continue
    case "$old" in \#*) continue ;; esac
    removed=$(printf '%s\n' "$removed" | grep -v "fn ${old}(")
  done < docs/progress/TEST_RENAMES.txt
fi
if [ -n "$removed" ]; then
  echo "TEST LINES REMOVED"; bad=1
fi
if git diff "$base"...HEAD -- '*.rs' | grep -E '^\+.*(#\[ignore\]|#\[allow\(|todo!\(|unimplemented!\()'; then
  echo "FORBIDDEN CONSTRUCT ADDED"; bad=1
fi
if ! git diff --quiet || ! git diff --cached --quiet; then
  echo "WARNING: uncommitted changes in the working tree (guard checks committed history only)"
fi
if [ "$bad" -eq 0 ]; then echo "guard: OK"; fi
exit $bad
