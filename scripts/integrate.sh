#!/usr/bin/env bash
# scripts/integrate.sh <your-tip> <gemini-tip>
#
# Builds a throwaway branch `integ/auto` from the `lane-base` tag, merges both
# lane tips, and reports the result (conflicts or a clean fast-gate run) to
# docs/progress/INTEGRATION.md. This script NEVER resolves conflicts — it only
# reports them for a human or a later session to act on.
set -uo pipefail
cd "$(git rev-parse --show-toplevel)" || exit 1

your_tip="${1:?usage: integrate.sh <your-tip> <gemini-tip>}"
gemini_tip="${2:?}"

out="docs/progress/INTEGRATION.md"
mkdir -p docs/progress

git branch -D integ/auto 2>/dev/null || true
git checkout -q -b integ/auto lane-base 2>/dev/null || {
    echo "integrate: FAIL (cannot branch from lane-base)" | tee -a "$out"
    exit 1
}

{
    echo "# Integration report ($(date -Iseconds))"
    echo
    echo "your tip:   $your_tip"
    echo "gemini tip: $gemini_tip"
    echo
} > "$out"

if ! git merge -q --no-edit "$your_tip" >> "$out" 2>&1; then
    echo "CONFLICT merging your tip $your_tip (not resolved)" | tee -a "$out"
    git merge --abort 2>/dev/null || true
    git checkout -q lane/base 2>/dev/null || git checkout -q - 2>/dev/null
    git branch -D integ/auto 2>/dev/null || true
    exit 1
fi

if ! git merge -q --no-edit "$gemini_tip" >> "$out" 2>&1; then
    echo "CONFLICT merging gemini tip $gemini_tip (not resolved)" | tee -a "$out"
    git merge --abort 2>/dev/null || true
    git checkout -q lane/base 2>/dev/null || git checkout -q - 2>/dev/null
    git branch -D integ/auto 2>/dev/null || true
    exit 1
fi

# Clean merge: run the fast gate on the combined tree.
echo "CLEAN merge; running fast gate" | tee -a "$out"
if bash scripts/gate_fast.sh T5 >> "$out" 2>&1; then
    echo "integrate: CLEAN + fast gate OK" | tee -a "$out"
    status=0
else
    echo "integrate: CLEAN merge but fast gate FAILED" | tee -a "$out"
    status=1
fi

git checkout -q lane/base 2>/dev/null || git checkout -q - 2>/dev/null
git branch -D integ/auto 2>/dev/null || true
exit "$status"
